//! 数据面验收（hermetic、离线、进程内）：CONNECT 隧道、absolute-URI、鉴权门、
//! insecure 对照、绑定直检、隧道保活。与设计验收逐项对应：规则命中 200 /
//! 未覆盖 502 / 407 / insecure 对照。
//!
//! 上游是进程内的迷你 echo（明文与自签 TLS 两种）；客户端全部走 envboard-core
//! 自己的 http 原语 —— 不引 reqwest，测试与实现共享分帧代码，分帧坏了这里先红。

use std::net::{IpAddr, Ipv4Addr};
use std::sync::Arc;
use std::time::Duration;

use rustls::pki_types::{CertificateDer, PrivatePkcs8KeyDer, ServerName};
use rustls::{ClientConfig, RootCertStore};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt, BufReader};
use tokio::net::{TcpListener, TcpStream};
use tokio_rustls::{TlsAcceptor, TlsConnector};

use envboard_engine::ca::{CaStore, SharedCa};
use envboard_engine::engine::{EngineInstance, EngineState};
use envboard_engine::http;
use envboard_engine::http::Message;
use envboard_engine::{EngineConfig, LineWriter};

fn localhost_config(port: u16) -> EngineConfig {
    EngineConfig {
        listen: envboard_engine::proxy::Listen::new(IpAddr::V4(Ipv4Addr::LOCALHOST), port),
        ..Default::default()
    }
}

async fn free_port() -> u16 {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    listener.local_addr().unwrap().port()
}

/// 迷你 echo 上游（明文或自签 TLS），一问一答后关闭。
async fn spawn_echo(tls_mode: bool) -> u16 {
    spawn_sized_echo(tls_mode, 0).await
}

/// size=0 走 echo；非零返回固定长度正文，用于大响应回归。
async fn spawn_sized_echo(tls_mode: bool, size: usize) -> u16 {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let acceptor = if tls_mode {
        let cert = rcgen::generate_simple_self_signed(vec!["upstream.test".to_string()]).unwrap();
        let base = rustls::ServerConfig::builder_with_provider(Arc::new(
            rustls::crypto::ring::default_provider(),
        ))
        .with_safe_default_protocol_versions()
        .unwrap()
        .with_no_client_auth();
        let mut config = base
            .with_single_cert(
                vec![CertificateDer::from(cert.cert.der().to_vec())],
                rustls::pki_types::PrivateKeyDer::Pkcs8(PrivatePkcs8KeyDer::from(
                    cert.signing_key.serialize_der(),
                )),
            )
            .expect("self-signed echo cert");
        config.alpn_protocols = vec![b"http/1.1".to_vec()];
        Some(TlsAcceptor::from(Arc::new(config)))
    } else {
        None
    };
    tokio::spawn(async move {
        loop {
            let Ok((tcp, _)) = listener.accept().await else {
                return;
            };
            let acceptor = acceptor.clone();
            tokio::spawn(async move {
                if let Some(acceptor) = &acceptor {
                    if let Ok(tls) = acceptor.accept(tcp).await {
                        if size == 0 {
                            serve_echo(tls).await
                        } else {
                            serve_sized(tls, size).await
                        }
                    }
                } else if size == 0 {
                    serve_echo(tcp).await;
                } else {
                    serve_sized(tcp, size).await;
                }
            });
        }
    });
    port
}

/// Upgrade 上游：应答 101 后把收到的字节（先 reader 已缓冲的预发字节，
/// 再逐块读到的后续字节）逐块送进 mpsc 并原样回显。刻意不像 serve_echo
/// 那样 drop BufReader——那样会吞掉 exchange 冲来的预发帧字节。
async fn spawn_upgrade_echo() -> (u16, tokio::sync::mpsc::Receiver<Vec<u8>>) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let (tx, rx) = tokio::sync::mpsc::channel::<Vec<u8>>(64);
    tokio::spawn(async move {
        let Ok((tcp, _)) = listener.accept().await else {
            return;
        };
        let mut reader = BufReader::new(tcp);
        if http::read_head(&mut reader).await.ok().flatten().is_none() {
            return;
        }
        let _ = reader
            .get_mut()
            .write_all(
                b"HTTP/1.1 101 Switching Protocols\r\nConnection: Upgrade\r\nUpgrade: websocket\r\n\r\n",
            )
            .await;
        // 预发字节可能已进 reader 缓冲（与请求头同一次读入），先把它们报出来。
        let pending = reader.buffer().to_vec();
        if !pending.is_empty() {
            let _ = tx.send(pending).await;
        }
        let mut stream = reader.into_inner();
        let mut buf = vec![0u8; 1024];
        loop {
            match stream.read(&mut buf).await {
                Ok(0) | Err(_) => break,
                Ok(n) => {
                    let chunk = buf[..n].to_vec();
                    if tx.send(chunk.clone()).await.is_err() {
                        break;
                    }
                    if stream.write_all(&chunk).await.is_err() {
                        break;
                    }
                }
            }
        }
    });
    (port, rx)
}

/// 轨迹行捕获替身（事件序基线用）：与 backend 测的 Capture 同形。
#[derive(Debug, Default)]
struct CaptureLines(std::sync::Mutex<Vec<String>>);

impl LineWriter for CaptureLines {
    fn write_line(&self, line: &str) {
        self.0.lock().unwrap().push(line.to_string());
    }
}

/// 把轨迹行映射成标签：具名事件取 type，capture/saved 取 custom.kind；
/// 其余 custom（含 pipeline/step）跳过——本函数只服务具名事件的相对序与
/// 精确序断言，过滤器不取消（取消会连锁改动下方全部精确序断言）。
/// 含 pipeline/step 的顺序关系在 `event_order_baseline_…` 测试内另行
/// 提取断言（B7：管线已接线，关系断言就近补上）。
fn event_labels(lines: &[String]) -> Vec<String> {
    fn field<'a>(line: &'a str, key: &str) -> Option<&'a str> {
        let pat = format!("\"{key}\":\"");
        let start = line.find(&pat)? + pat.len();
        let end = line[start..].find('"')? + start;
        Some(&line[start..end])
    }
    let mut labels = Vec::new();
    for line in lines {
        match field(line, "type") {
            Some("custom") => {
                if field(line, "kind") == Some("capture/saved") {
                    labels.push("capture/saved".to_string());
                }
            }
            Some(other) => labels.push(other.to_string()),
            None => {}
        }
    }
    labels
}

fn is_subsequence(haystack: &[String], needle: &[&str]) -> bool {
    let mut it = needle.iter();
    let mut want = it.next();
    for label in haystack {
        if want.is_some_and(|w| label == w) {
            want = it.next();
        }
    }
    want.is_none()
}

/// 回显请求头的迷你上游：把收到的头逐行写回正文，供公开装配面
/// signer 断言签名头真的到达上游（外部视角，不经 crate 内对象）。
async fn spawn_echo_headers() -> u16 {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    tokio::spawn(async move {
        loop {
            let Ok((mut tcp, _)) = listener.accept().await else {
                return;
            };
            tokio::spawn(async move {
                let mut reader = BufReader::new(&mut tcp);
                let Ok(Some(head)) = http::read_head(&mut reader).await else {
                    return;
                };
                let text = head
                    .headers
                    .iter()
                    .map(|(name, value)| format!("{name}: {value}"))
                    .collect::<Vec<_>>()
                    .join("\n");
                let response = format!(
                    "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{text}",
                    text.len()
                );
                let _ = tcp.write_all(response.as_bytes()).await;
                let _ = tcp.shutdown().await;
            });
        }
    });
    port
}

async fn serve_echo<S: AsyncRead + AsyncWrite + Unpin>(mut io: S) {
    let mut reader = BufReader::new(&mut io);
    let Ok(Some(head)) = http::read_head(&mut reader).await else {
        return;
    };
    let framing = http::request_framing(head.method().unwrap_or("GET"), &head)
        .unwrap_or(http::Framing::Empty);
    let Ok(body) = http::read_body(&mut reader, framing, http::MAX_BODY_BYTES).await else {
        return;
    };
    drop(reader);
    let path = head.uri().unwrap_or("/").to_string();
    let host = head.header("host").unwrap_or("-").to_string();
    let method = head.method().unwrap_or("GET").to_string();
    let payload = format!(
        "host={host} method={method} path={path} body={}\n",
        String::from_utf8_lossy(&body)
    );
    let headers = vec![("content-type".to_string(), "text/plain".to_string())];
    let _ = http::write_message(
        &mut io,
        "HTTP/1.1 200 OK",
        &headers,
        payload.as_bytes(),
        true,
    )
    .await;
    let _ = io.shutdown().await;
}

async fn serve_sized<S: AsyncRead + AsyncWrite + Unpin>(mut io: S, size: usize) {
    let mut reader = BufReader::new(&mut io);
    if http::read_head(&mut reader).await.ok().flatten().is_none() {
        return;
    }
    drop(reader);
    let body = vec![b'x'; size];
    let _ = io
        .write_all(
            format!(
                "HTTP/1.1 200 OK\r\nContent-Length: {size}\r\nContent-Type: text/plain\r\n\r\n"
            )
            .as_bytes(),
        )
        .await;
    let _ = io.write_all(&body).await;
    let _ = io.shutdown().await;
}

async fn start_engine(cfg: EngineConfig, ca: Arc<SharedCa>) -> EngineInstance {
    // free_port 是 TOCTOU：端口释放后可能被并行测试的外连临时端口抢走，
    // 引擎报 PortConflict 属装配竞态而非产品错误——同端口有限重试
    // （抢占方连接消亡后即恢复）；其余状态与耗尽重试仍按原断言响亮失败。
    for attempt in 0..10 {
        let recorder = std::sync::Arc::new(envboard_engine::trajectory::TrajectoryRecorder::start(
            std::sync::Arc::new(envboard_engine::NullLineWriter),
        ));
        let engine = EngineInstance::start(
            cfg.clone(),
            CaStore::new(ca.clone()),
            recorder,
            std::sync::Arc::new(envboard_engine::NullLineWriter),
            1,
        )
        .unwrap();
        let status = engine.wait_until_settled(Duration::from_secs(5));
        if status.state == EngineState::Running {
            return engine;
        }
        let retry = matches!(status.state, EngineState::PortConflict { .. }) && attempt < 9;
        assert!(retry, "engine must reach running: {status:?}");
        let _ = engine.stop();
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    unreachable!("running returns above; exhausting retries asserts")
}

fn client_config(ca: &SharedCa) -> Arc<ClientConfig> {
    let mut roots = RootCertStore::empty();
    roots
        .add(CertificateDer::from(ca.ca_cert_der().to_vec()))
        .unwrap();
    let mut config =
        ClientConfig::builder_with_provider(Arc::new(rustls::crypto::ring::default_provider()))
            .with_safe_default_protocol_versions()
            .unwrap()
            .with_root_certificates(roots)
            .with_no_client_auth();
    config.alpn_protocols = vec![b"http/1.1".to_vec()];
    Arc::new(config)
}

async fn read_head_raw(socket: &mut TcpStream) -> Option<Message> {
    http::read_head_exactly(socket).await.ok().flatten()
}

/// absolute-URI GET；返回（状态码、体、响应头）。
async fn absolute_get(
    proxy: u16,
    url: &str,
    host: &str,
    credentials: Option<&str>,
) -> (u16, String, Message) {
    let mut socket = TcpStream::connect(("127.0.0.1", proxy)).await.unwrap();
    let auth = match credentials {
        Some(value) => format!("Proxy-Authorization: Basic {value}\r\n"),
        None => String::new(),
    };
    let request = format!("GET {url} HTTP/1.1\r\nHost: {host}\r\n{auth}Connection: close\r\n\r\n");
    socket.write_all(request.as_bytes()).await.unwrap();
    let mut reader = BufReader::new(&mut socket);
    let response = http::read_head(&mut reader)
        .await
        .unwrap()
        .expect("a response");
    let status = response.status().unwrap_or(0);
    let framing = http::response_framing("GET", status, &response);
    let body = String::from_utf8_lossy(
        &http::read_body(&mut reader, framing, http::MAX_BODY_BYTES)
            .await
            .unwrap(),
    )
    .into_owned();
    (status, body, response)
}

/// CONNECT + MITM 内的一次 GET；返回（CONNECT 状态、隧道响应状态、体）。
async fn connect_get(
    proxy: u16,
    authority: &str,
    credentials: Option<&str>,
    ca: &SharedCa,
) -> (u16, u16, String) {
    let mut socket = TcpStream::connect(("127.0.0.1", proxy)).await.unwrap();
    let auth = match credentials {
        Some(value) => format!("Proxy-Authorization: Basic {value}\r\n"),
        None => String::new(),
    };
    socket
        .write_all(
            format!("CONNECT {authority} HTTP/1.1\r\nHost: {authority}\r\n{auth}\r\n").as_bytes(),
        )
        .await
        .unwrap();
    let established = read_head_raw(&mut socket).await.expect("CONNECT response");
    let established_status = established.status().unwrap_or(0);
    if established_status != 200 {
        return (established_status, 0, String::new());
    }
    let connector = TlsConnector::from(client_config(ca));
    let (host, _port) = authority.split_once(':').unwrap_or((authority, "443"));
    let name = match host.parse::<IpAddr>() {
        Ok(ip) => ServerName::IpAddress(ip.into()),
        Err(_) => ServerName::try_from(host.to_string()).unwrap(),
    };
    let tls = connector
        .connect(name, socket)
        .await
        .expect("MITM TLS handshake");
    let mut io = BufReader::new(tls);
    io.get_mut()
        .write_all(format!("GET /hello HTTP/1.1\r\nHost: {authority}\r\n\r\n").as_bytes())
        .await
        .unwrap();
    let response = http::read_head(&mut io)
        .await
        .unwrap()
        .expect("inner response");
    let status = response.status().unwrap_or(0);
    let framing = http::response_framing("GET", status, &response);
    let body = String::from_utf8_lossy(
        &http::read_body(&mut io, framing, http::MAX_BODY_BYTES)
            .await
            .unwrap(),
    )
    .into_owned();
    (200, status, body)
}

fn basic(user: &str, pass: &str) -> String {
    // 测试侧手写编码器，与 auth 模块的解码器互验（两条独立实现同一标准）。
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let text = format!("{user}:{pass}");
    let mut out = String::new();
    let (mut chunk, mut bits) = (0u32, 0u32);
    for byte in text.bytes() {
        chunk = (chunk << 8) | u32::from(byte);
        bits += 8;
        while bits >= 6 {
            bits -= 6;
            out.push(TABLE[((chunk >> bits) & 0x3f) as usize] as char);
        }
    }
    if bits > 0 {
        out.push(TABLE[((chunk << (6 - bits)) & 0x3f) as usize] as char);
    }
    while !out.len().is_multiple_of(4) {
        out.push('=');
    }
    out
}

fn temp(tag: &str) -> std::path::PathBuf {
    std::env::temp_dir().join(format!("envboard-m2-{tag}-{}", std::process::id()))
}

#[tokio::test]
async fn rule_hit_200_and_miss_502() {
    let origin = spawn_echo(false).await;
    let dir = temp("rule");
    let (ca, _) = SharedCa::load_or_create(&dir).unwrap();
    let proxy = free_port().await;
    let mut cfg = localhost_config(proxy);
    cfg.rules_text = Some("127.0.0.1 svc.test".to_string());
    let engine = start_engine(cfg, ca.clone()).await;

    let (status, body, _) = absolute_get(
        proxy,
        &format!("http://svc.test:{origin}/x?q=1"),
        &format!("svc.test:{origin}"),
        None,
    )
    .await;
    assert_eq!(status, 200, "rule-covered host must be served: {body}");
    assert!(body.contains("path=/x?q=1"), "echo body: {body}");
    assert!(body.contains("host=svc.test"), "Host 头不被改写: {body}");

    let (status, body, _) = absolute_get(
        proxy,
        "http://nowhere.invalid:65001/y",
        "nowhere.invalid:65001",
        None,
    )
    .await;
    assert_eq!(status, 502, "uncovered + unresolvable must be 502");
    // 502 正文逐字（P0-10 加强）：状态行回声格式不变。
    assert!(
        body.starts_with("502 Bad Gateway: ") && body.trim_end().len() > "502 Bad Gateway: ".len(),
        "502 body must be the verbatim status echo: {body:?}"
    );
    engine.stop().expect("engine stops cleanly");
    std::fs::remove_dir_all(&dir).ok();
}

#[tokio::test]
async fn auth_gate_returns_407_and_admits_with_credentials() {
    let origin = spawn_echo(false).await;
    let dir = temp("auth");
    let (ca, _) = SharedCa::load_or_create(&dir).unwrap();
    let proxy = free_port().await;
    let mut cfg = localhost_config(proxy);
    cfg.rules_text = Some("127.0.0.1 svc.test".to_string());
    cfg.proxy_user = Some("alice".into());
    cfg.proxy_password = Some("s3cret".into());
    let engine = start_engine(cfg, ca.clone()).await;

    let (status, _, response) = absolute_get(
        proxy,
        &format!("http://svc.test:{origin}/"),
        "svc.test",
        None,
    )
    .await;
    assert_eq!(status, 407);
    assert_eq!(
        response.header("proxy-authenticate"),
        Some("Basic realm=\"envboard\"")
    );

    let creds = basic("alice", "s3cret");
    let (status, body, _) = absolute_get(
        proxy,
        &format!("http://svc.test:{origin}/ok"),
        "svc.test",
        Some(&creds),
    )
    .await;
    assert_eq!(status, 200, "with credentials: {body}");

    let wrong = basic("alice", "nope");
    let (status, _, _) = absolute_get(
        proxy,
        &format!("http://svc.test:{origin}/"),
        "svc.test",
        Some(&wrong),
    )
    .await;
    assert_eq!(status, 407, "wrong password still rejected");

    // CONNECT 走同一道门。
    let (established, _, _) = connect_get(proxy, &format!("svc.test:{origin}"), None, &ca).await;
    assert_eq!(established, 407, "CONNECT without credentials must 407");
    engine.stop().expect("engine stops cleanly");
    std::fs::remove_dir_all(&dir).ok();
}

#[tokio::test]
async fn insecure_hosts_control_flips_without_restart() {
    let origin = spawn_echo(true).await;
    let dir = temp("insecure");
    let (ca, _) = SharedCa::load_or_create(&dir).unwrap();
    let proxy = free_port().await;
    let mut cfg = localhost_config(proxy);
    cfg.rules_text = Some("127.0.0.1 upstream.test".to_string());
    let engine = start_engine(cfg.clone(), ca.clone()).await;

    // 名单外：自签上游 → 严格校验失败 → 502（带可行动建议）。
    let (_, status, body) = connect_get(proxy, &format!("upstream.test:{origin}"), None, &ca).await;
    assert_eq!(
        status, 502,
        "unverifiable upstream must fail closed: {body}"
    );
    assert!(
        body.contains("insecure_hosts"),
        "error must point at the fix: {body}"
    );

    // 热改名单：同一实例、epoch+1、首个后续请求即生效。
    cfg.insecure_hosts = vec!["upstream.test".to_string()];
    let before = engine.status();
    let hash = engine.apply_config(cfg).unwrap();
    let after = engine.status();
    assert_eq!(after.config_hash, hash, "status must echo the applied hash");
    assert_eq!(after.epoch, before.epoch + 1);
    assert!(
        matches!(after.state, EngineState::Running),
        "instance untouched: {after:?}"
    );

    let (_, status, body) = connect_get(proxy, &format!("upstream.test:{origin}"), None, &ca).await;
    assert_eq!(status, 200, "after hot add: {body}");
    engine.stop().expect("engine stops cleanly");
    std::fs::remove_dir_all(&dir).ok();
}

#[tokio::test]
async fn port_conflict_is_detected_without_try_bind() {
    let dir = temp("conflict");
    let (ca, _) = SharedCa::load_or_create(&dir).unwrap();
    let proxy = free_port().await;
    let first = start_engine(localhost_config(proxy), ca.clone()).await;
    let recorder = std::sync::Arc::new(envboard_engine::trajectory::TrajectoryRecorder::start(
        std::sync::Arc::new(envboard_engine::NullLineWriter),
    ));
    let second = EngineInstance::start(
        localhost_config(proxy),
        CaStore::new(ca.clone()),
        recorder,
        std::sync::Arc::new(envboard_engine::NullLineWriter),
        1,
    )
    .unwrap();
    let status = second.wait_until_settled(Duration::from_secs(5));
    assert_eq!(
        status.state,
        EngineState::PortConflict { port: proxy },
        "{status:?}"
    );
    first.stop().expect("first engine stops cleanly");
    std::fs::remove_dir_all(&dir).ok();
}

#[tokio::test]
async fn large_responses_stream_for_both_plain_http_and_mitm() {
    // 同一引擎、同一 exchange：两种流量形态都必须越过 1 KiB 缓冲阈值，
    // 且客户端收到完整固定长度正文（不是只转发预览或把前缀重复）。
    let size = 256 * 1024;
    let plain_origin = spawn_sized_echo(false, size).await;
    let tls_origin = spawn_sized_echo(true, size).await;
    let dir = temp("large-response");
    let (ca, _) = SharedCa::load_or_create(&dir).unwrap();
    let proxy = free_port().await;
    let mut cfg = localhost_config(proxy);
    cfg.rules_text = Some("127.0.0.1 plain.test\n127.0.0.1 tls.test".to_string());
    cfg.insecure_hosts = vec!["tls.test".to_string()];
    cfg.max_buffered_body = Some(1024);
    let engine = start_engine(cfg, ca.clone()).await;

    let (status, body, response) = absolute_get(
        proxy,
        &format!("http://plain.test:{plain_origin}/large"),
        "plain.test",
        None,
    )
    .await;
    assert_eq!(status, 200);
    assert_eq!(body.len(), size);
    assert!(body.bytes().all(|byte| byte == b'x'));
    assert_eq!(
        response.header("content-length"),
        Some(size.to_string().as_str())
    );

    let (established, status, body) =
        connect_get(proxy, &format!("tls.test:{tls_origin}"), None, &ca).await;
    assert_eq!(established, 200);
    assert_eq!(status, 200);
    assert_eq!(body.len(), size);
    assert!(body.bytes().all(|byte| byte == b'x'));

    engine.stop().unwrap();
    std::fs::remove_dir_all(&dir).ok();
}

#[tokio::test]
async fn tunnel_keepalive_serves_sequential_requests() {
    // CONNECT 隧道内的上游必然是 TLS；echo 用自签证书，靠名单放行。
    let origin = spawn_echo(true).await;
    let dir = temp("ka");
    let (ca, _) = SharedCa::load_or_create(&dir).unwrap();
    let proxy = free_port().await;
    let mut cfg = localhost_config(proxy);
    cfg.rules_text = Some("127.0.0.1 svc.test".to_string());
    cfg.insecure_hosts = vec!["svc.test".to_string()];
    let engine = start_engine(cfg, ca.clone()).await;

    let mut socket = TcpStream::connect(("127.0.0.1", proxy)).await.unwrap();
    socket
        .write_all(
            format!("CONNECT svc.test:{origin} HTTP/1.1\r\nHost: svc.test\r\n\r\n").as_bytes(),
        )
        .await
        .unwrap();
    let established = read_head_raw(&mut socket).await.unwrap();
    assert_eq!(established.status(), Some(200));
    let connector = TlsConnector::from(client_config(&ca));
    let tls = connector
        .connect(ServerName::try_from("svc.test").unwrap(), socket)
        .await
        .unwrap();
    let mut io = BufReader::new(tls);
    for round in 0..2u8 {
        io.get_mut()
            .write_all(
                format!("GET /ka HTTP/1.1\r\nHost: svc.test:{origin}\r\nX-Round: {round}\r\n\r\n")
                    .as_bytes(),
            )
            .await
            .unwrap();
        let response = http::read_head(&mut io).await.unwrap().unwrap();
        assert_eq!(response.status(), Some(200), "round {round}");
        let body = http::read_body(
            &mut io,
            http::response_framing("GET", 200, &response),
            http::MAX_BODY_BYTES,
        )
        .await
        .unwrap();
        assert!(String::from_utf8_lossy(&body).contains("path=/ka"));
    }
    engine.stop().expect("engine stops cleanly");
    std::fs::remove_dir_all(&dir).ok();
}

/// CONNECT 之后照原样发明文 HTTP（**不做 TLS**）：证明代理没有尝试解密。
/// 返回（CONNECT 状态、隧道内的响应体）。
async fn tunnel_plain_get(proxy: u16, authority: &str, credentials: Option<&str>) -> (u16, String) {
    let mut socket = TcpStream::connect(("127.0.0.1", proxy)).await.unwrap();
    let auth = match credentials {
        Some(value) => format!("Proxy-Authorization: Basic {value}\r\n"),
        None => String::new(),
    };
    socket
        .write_all(
            format!("CONNECT {authority} HTTP/1.1\r\nHost: {authority}\r\n{auth}\r\n").as_bytes(),
        )
        .await
        .unwrap();
    let established = read_head_raw(&mut socket).await.expect("CONNECT response");
    let status = established.status().unwrap_or(0);
    if status != 200 {
        return (status, String::new());
    }
    // 隧道内发明文：只有"字节原样转给上游"才可能被明文 echo 读懂。
    socket
        .write_all(format!("GET /blind HTTP/1.1\r\nHost: {authority}\r\n\r\n").as_bytes())
        .await
        .unwrap();
    let mut reader = BufReader::new(&mut socket);
    let Some(response) = http::read_head(&mut reader).await.ok().flatten() else {
        return (200, String::new());
    };
    let framing = http::response_framing("GET", response.status().unwrap_or(0), &response);
    let body = http::read_body(&mut reader, framing, http::MAX_BODY_BYTES)
        .await
        .unwrap_or_default();
    (200, String::from_utf8_lossy(&body).into_owned())
}

/// MITM 白名单：**名单内解密、名单外直通**，且两侧的语义差异可观测。
#[tokio::test]
async fn mitm_allowlist_decrypts_only_listed_hosts() {
    // 名单内用 TLS echo（要真的走完上游 TLS），名单外用明文 echo（解密了就读不懂）。
    let tls_origin = spawn_echo(true).await;
    let plain_origin = spawn_echo(false).await;
    let dir = temp("mitm-allow");
    let (ca, _) = SharedCa::load_or_create(&dir).unwrap();
    let proxy = free_port().await;
    let mut cfg = localhost_config(proxy);
    cfg.rules_text = Some("127.0.0.1 inside.test\n127.0.0.1 outside.test".to_string());
    cfg.insecure_hosts = vec!["inside.test".to_string()];
    cfg.mitm_hosts = vec!["inside.test".to_string()];
    let engine = start_engine(cfg.clone(), ca.clone()).await;

    // 名单内：客户端拿 CA 校验代理现签的叶子证书，请求被解密改写后到达上游。
    let (established, status, body) =
        connect_get(proxy, &format!("inside.test:{tls_origin}"), None, &ca).await;
    assert_eq!(established, 200, "listed host is decrypted: {body}");
    assert_eq!(status, 200, "listed host served: {body}");
    assert!(body.contains("host=inside.test"), "MITM 内层 host: {body}");

    // 名单外：不解密 —— 明文 HTTP 直接穿到上游（解密路径会卡在 TLS accept）。
    let (established, body) =
        tunnel_plain_get(proxy, &format!("outside.test:{plain_origin}"), None).await;
    assert_eq!(established, 200, "unlisted CONNECT must still establish");
    assert!(
        body.contains("path=/blind"),
        "unlisted host must be tunnelled verbatim: {body}"
    );

    // 名单外也是代理：鉴权在 CONNECT 上判，缺凭据一律 407（隧道里看不到 HTTP）。
    cfg.proxy_user = Some("alice".into());
    cfg.proxy_password = Some("s3cret".into());
    engine.apply_config(cfg.clone()).unwrap();
    let (established, _) =
        tunnel_plain_get(proxy, &format!("outside.test:{plain_origin}"), None).await;
    assert_eq!(established, 407, "tunnel path must not bypass proxy auth");
    let credentials = basic("alice", "s3cret");
    let (established, body) = tunnel_plain_get(
        proxy,
        &format!("outside.test:{plain_origin}"),
        Some(&credentials),
    )
    .await;
    assert_eq!(established, 200, "with CONNECT credentials: {body}");
    assert!(body.contains("path=/blind"), "{body}");

    engine.stop().expect("engine stops cleanly");
    std::fs::remove_dir_all(&dir).ok();
}

#[tokio::test]
async fn listen_is_a_stop_time_field_for_hot_update() {
    let dir = temp("listen");
    let (ca, _) = SharedCa::load_or_create(&dir).unwrap();
    let proxy = free_port().await;
    let engine = start_engine(localhost_config(proxy), ca.clone()).await;
    let moved = localhost_config(proxy + 1);
    let error = engine.apply_config(moved).unwrap_err();
    assert!(error.message.contains("stop-time"), "{}", error.message);
    engine.stop().expect("engine stops cleanly");
    std::fs::remove_dir_all(&dir).ok();
}

// --------------------------------------------------------------------------- //
// 二级代理（chained proxy）
// --------------------------------------------------------------------------- //

use envboard_engine::UpstreamSpec;
use envboard_engine::auth;

/// 进程内迷你二级代理的行为模式。
#[derive(Clone)]
enum ChainedBehavior {
    /// 直通（不要求鉴权）。
    Open,
    /// 要求 Basic 鉴权（缺失或错误一律 407）。
    RequireAuth(String, String),
    /// 一律以指定状态码拒绝。
    Reject(u16),
}

async fn spawn_chained_proxy(behavior: ChainedBehavior) -> u16 {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    tokio::spawn(async move {
        loop {
            let Ok((socket, _)) = listener.accept().await else {
                return;
            };
            let behavior = behavior.clone();
            tokio::spawn(async move {
                serve_chained(socket, behavior).await;
            });
        }
    });
    port
}

fn deny_head(status: u16) -> String {
    if status == 407 {
        "HTTP/1.1 407 Proxy Authentication Required\r\nProxy-Authenticate: Basic realm=\"chained\"\r\nContent-Length: 0\r\n\r\n".to_string()
    } else {
        format!("HTTP/1.1 {status} Forbidden\r\nContent-Length: 0\r\n\r\n")
    }
}

/// 迷你二级代理：CONNECT 隧道裸字节互抄；absolute-URI 转发到真实目标。
async fn serve_chained(mut socket: TcpStream, behavior: ChainedBehavior) {
    let mut reader = BufReader::new(&mut socket);
    let Ok(Some(head)) = http::read_head(&mut reader).await else {
        return;
    };
    let auth_ok = match &behavior {
        ChainedBehavior::RequireAuth(user, password) => head
            .header("proxy-authorization")
            .and_then(auth::parse_basic)
            .is_some_and(|(name, secret)| name == *user && secret == password.as_bytes()),
        _ => true,
    };
    if !auth_ok {
        drop(reader);
        let _ = socket.write_all(deny_head(407).as_bytes()).await;
        return;
    }
    let is_connect = head.method().unwrap_or("").eq_ignore_ascii_case("CONNECT");
    if let ChainedBehavior::Reject(status) = behavior {
        drop(reader);
        let _ = socket.write_all(deny_head(status).as_bytes()).await;
        return;
    }
    if is_connect {
        // CONNECT：解析 authority（测试域名一律映射 127.0.0.1），建隧道后裸互抄。
        let uri = head.uri().unwrap_or_default().to_string();
        drop(reader);
        let (host, port) = split_authority(&uri);
        let Ok(mut origin) = TcpStream::connect((host.as_str(), port)).await else {
            return;
        };
        let _ = socket
            .write_all(b"HTTP/1.1 200 Connection Established\r\n\r\n")
            .await;
        let _ = tokio::io::copy_bidirectional(&mut socket, &mut origin).await;
        return;
    }
    // absolute-URI：解析目标 → 转发（去掉代理鉴权头）→ 回传响应。
    let uri = head.uri().unwrap_or_default().to_string();
    let Some((host, port, path)) = http::parse_absolute_http_uri(&uri) else {
        return;
    };
    let framing = http::request_framing(head.method().unwrap_or("GET"), &head)
        .unwrap_or(http::Framing::Empty);
    let Ok(body) = http::read_body(&mut reader, framing, http::MAX_BODY_BYTES).await else {
        return;
    };
    drop(reader);
    let host_ip = if host.parse::<IpAddr>().is_ok() {
        host.clone()
    } else {
        "127.0.0.1".to_string()
    };
    let Ok(mut origin) = TcpStream::connect((host_ip.as_str(), port)).await else {
        let _ = http::write_message(
            &mut socket,
            "HTTP/1.1 502 Bad Gateway",
            &[],
            b"chained: origin unreachable",
            true,
        )
        .await;
        return;
    };
    let mut headers = http::forward_request_headers(&head);
    headers.retain(|(name, _)| name != "proxy-authorization");
    headers.push(("connection".to_string(), "close".to_string()));
    let first = format!("{} {path} HTTP/1.1", head.method().unwrap_or("GET"));
    if http::write_message(&mut origin, &first, &headers, &body, true)
        .await
        .is_err()
    {
        return;
    }
    let mut origin_reader = BufReader::new(&mut origin);
    let Ok(Some(response)) = http::read_head(&mut origin_reader).await else {
        return;
    };
    let status = response.status().unwrap_or(502);
    let response_framing =
        http::response_framing(head.method().unwrap_or("GET"), status, &response);
    let Ok(response_body) =
        http::read_body(&mut origin_reader, response_framing, http::MAX_BODY_BYTES).await
    else {
        return;
    };
    drop(origin_reader);
    let response_headers = http::forward_response_headers(&response);
    let _ = http::write_message(
        &mut socket,
        &response.first,
        &response_headers,
        &response_body,
        true,
    )
    .await;
}

fn split_authority(uri: &str) -> (String, u16) {
    let (host, port) = uri.rsplit_once(':').unwrap_or((uri, "443"));
    let port = port.parse().unwrap_or(443);
    let host = host.trim_start_matches('[').trim_end_matches(']');
    (host.to_string(), port)
}

fn chained_config(proxy_port: u16, chained_port: u16, behavior_auth: bool) -> EngineConfig {
    EngineConfig {
        listen: envboard_engine::proxy::Listen::new(IpAddr::V4(Ipv4Addr::LOCALHOST), proxy_port),
        upstream: Some(UpstreamSpec {
            host: "127.0.0.1".to_string(),
            port: chained_port,
            user: behavior_auth.then(|| "alice".to_string()),
            password: behavior_auth.then(|| "s3cret".to_string()),
        }),
        ..Default::default()
    }
}

#[tokio::test]
async fn tls_traffic_tunnels_through_the_chained_proxy() {
    let origin = spawn_echo(true).await;
    let chained = spawn_chained_proxy(ChainedBehavior::RequireAuth(
        "alice".to_string(),
        "s3cret".to_string(),
    ))
    .await;
    let dir = temp("chained-tls");
    let (ca, _) = SharedCa::load_or_create(&dir).unwrap();
    let proxy = free_port().await;
    let mut cfg = chained_config(proxy, chained, true);
    cfg.rules_text = Some("127.0.0.1 upstream.test".to_string());
    cfg.insecure_hosts = vec!["upstream.test".to_string()];
    let engine = start_engine(cfg, ca.clone()).await;

    // 规则改写 resolved_addr → CONNECT 走改写后的 127.0.0.1:origin；隧道内
    // rustls 握手 + 请求与直连完全一致（insecure 名单语义不变）。
    let (established, status, body) =
        connect_get(proxy, &format!("upstream.test:{origin}"), None, &ca).await;
    assert_eq!(established, 200, "chained proxy must admit the tunnel");
    assert_eq!(status, 200, "tunneled request must be served: {body}");
    assert!(body.contains("path=/hello"), "{body}");
    engine.stop().expect("engine stops cleanly");
    std::fs::remove_dir_all(&dir).ok();
}

#[tokio::test]
async fn chained_proxy_refusal_becomes_502_with_the_status() {
    let origin = spawn_echo(true).await;
    let chained = spawn_chained_proxy(ChainedBehavior::Reject(403)).await;
    let dir = temp("chained-refuse");
    let (ca, _) = SharedCa::load_or_create(&dir).unwrap();
    let proxy = free_port().await;
    let mut cfg = chained_config(proxy, chained, false);
    cfg.rules_text = Some("127.0.0.1 upstream.test".to_string());
    cfg.insecure_hosts = vec!["upstream.test".to_string()];
    let engine = start_engine(cfg, ca.clone()).await;

    let (_, status, body) = connect_get(proxy, &format!("upstream.test:{origin}"), None, &ca).await;
    assert_eq!(status, 502, "{body}");
    assert!(
        body.contains("refused CONNECT with 403"),
        "error must name the proxy's answer: {body}"
    );
    engine.stop().expect("engine stops cleanly");
    std::fs::remove_dir_all(&dir).ok();
}

#[tokio::test]
async fn missing_upstream_credentials_surface_the_407() {
    let origin = spawn_echo(true).await;
    let chained = spawn_chained_proxy(ChainedBehavior::RequireAuth(
        "alice".to_string(),
        "s3cret".to_string(),
    ))
    .await;
    let dir = temp("chained-407");
    let (ca, _) = SharedCa::load_or_create(&dir).unwrap();
    let proxy = free_port().await;
    let mut cfg = chained_config(proxy, chained, false);
    cfg.rules_text = Some("127.0.0.1 upstream.test".to_string());
    cfg.insecure_hosts = vec!["upstream.test".to_string()];
    let engine = start_engine(cfg, ca.clone()).await;

    let (_, status, body) = connect_get(proxy, &format!("upstream.test:{origin}"), None, &ca).await;
    assert_eq!(status, 502, "{body}");
    assert!(
        body.contains("refused CONNECT with 407"),
        "missing credentials must be actionable: {body}"
    );
    engine.stop().expect("engine stops cleanly");
    std::fs::remove_dir_all(&dir).ok();
}

#[tokio::test]
async fn plain_http_forwards_as_absolute_uri_through_the_chained_proxy() {
    let origin = spawn_echo(false).await;
    let chained = spawn_chained_proxy(ChainedBehavior::Open).await;
    let dir = temp("chained-plain");
    let (ca, _) = SharedCa::load_or_create(&dir).unwrap();
    let proxy = free_port().await;
    let cfg = chained_config(proxy, chained, false);
    let engine = start_engine(cfg, ca.clone()).await;

    // 目标域名不可解析（svc.test）：直连必然 502，经代理由代理侧解析转发。
    let (status, body, _) = absolute_get(
        proxy,
        &format!("http://svc.test:{origin}/x"),
        &format!("svc.test:{origin}"),
        None,
    )
    .await;
    assert_eq!(status, 200, "chained plain http must be served: {body}");
    assert!(body.contains("path=/x"), "{body}");
    assert!(body.contains("host=svc.test"), "Host 头不被改写: {body}");
    engine.stop().expect("engine stops cleanly");
    std::fs::remove_dir_all(&dir).ok();
}

#[tokio::test]
async fn plain_http_through_authed_chained_proxy_carries_the_credentials() {
    let origin = spawn_echo(false).await;
    let chained = spawn_chained_proxy(ChainedBehavior::RequireAuth(
        "alice".to_string(),
        "s3cret".to_string(),
    ))
    .await;
    let dir = temp("chained-plain-auth");
    let (ca, _) = SharedCa::load_or_create(&dir).unwrap();
    let proxy = free_port().await;
    let cfg = chained_config(proxy, chained, true);
    let engine = start_engine(cfg, ca.clone()).await;

    // 明文 absolute-URI 转发与 CONNECT 是同一条链路的两半：凭据只注入
    // CONNECT 那一半的话，二级代理的 407 会原样穿给客户端（实测即此）。
    let (status, body, _) = absolute_get(
        proxy,
        &format!("http://svc.test:{origin}/x"),
        &format!("svc.test:{origin}"),
        None,
    )
    .await;
    assert_eq!(
        status, 200,
        "authed chained plain http must be served, not 407: {body}"
    );
    assert!(body.contains("path=/x"), "{body}");
    engine.stop().expect("engine stops cleanly");
    std::fs::remove_dir_all(&dir).ok();
}

/// 真机那条缺陷的进程内复现与收口：详情地址栏的协议由引擎按流量形态记录，
/// 不再由界面猜。明文 absolute-URI = http，CONNECT 隧道内 = https；
/// 清空会话时行、累计、丢弃一起归零（ADR-004 v1.11 口径）。
#[tokio::test]
async fn capture_records_scheme_by_traffic_form_and_clear_resets_counts() {
    use envboard_engine::proxy::Listen;
    use envboard_engine::{EngineBackend, EngineSpec, InstanceState, ProxyEngine};

    let plain_origin = spawn_echo(false).await;
    let tls_origin = spawn_echo(true).await;
    let dir = temp("capture-scheme");
    let (ca, _) = SharedCa::load_or_create(&dir).unwrap();
    let backend = EngineBackend::new(CaStore::new(Arc::clone(&ca)));
    let template = EngineSpec {
        // listen 每尝试覆写为新鲜 free_port（见下方重试），此处只是占位。
        listen: Listen::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 0),
        insecure_hosts: vec!["svc.test".to_string()],
        mitm_hosts: Vec::new(),
        proxy_user: None,
        proxy_password: None,
        upstream: None,
        rules_text: Some("127.0.0.1 svc.test".to_string()),
        rules_source: None,
        log: None,
        trajectory: None,
        capture: true,
        capture_budget: 0,
        capabilities: Vec::new(),
    };
    // free_port TOCTOU：端口释放后可能被并行外连临时占用而报 PortConflict，
    // 属装配竞态——换新鲜端口有限重试，其余状态仍响亮失败（同 start_engine）。
    let (handle, proxy) = {
        let mut started = None;
        for attempt in 0..10 {
            let proxy = free_port().await;
            let mut spec = template.clone();
            spec.listen = Listen::new(IpAddr::V4(Ipv4Addr::LOCALHOST), proxy);
            let handle = backend.start("s5".into(), spec).await.unwrap();
            for _ in 0..250 {
                if !matches!(backend.report(&handle).state, InstanceState::Starting) {
                    break;
                }
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
            let state = backend.report(&handle).state;
            if state == InstanceState::Running {
                started = Some((handle, proxy));
                break;
            }
            assert!(
                matches!(state, InstanceState::PortConflict { .. }),
                "engine must reach running: {state:?} (attempt {attempt})"
            );
            backend.stop(&handle).await.ok();
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        started.expect("engine must reach running within retries")
    };

    let (status, body, _) = absolute_get(
        proxy,
        &format!("http://svc.test:{plain_origin}/x?q=1"),
        &format!("svc.test:{plain_origin}"),
        None,
    )
    .await;
    assert_eq!(status, 200, "plain absolute-URI must be served: {body}");

    let (established, inner, body) =
        connect_get(proxy, &format!("svc.test:{tls_origin}"), None, &ca).await;
    assert_eq!((established, inner), (200, 200), "CONNECT tunnel: {body}");

    // 抓包行在 exchange 收尾后才入队（响应先写回客户端、再 push 记录），
    // 客户端按 Content-Length 收完即返回时入队可能尚未发生——与上方等
    // Running 同形，轮询等两行齐再断言（立即读是调度竞态，非产品语义）。
    let mut rows = backend
        .capture_rows("s5", 10)
        .expect("running capture session");
    for _ in 0..250 {
        let seen: Vec<&str> = rows.rows.iter().map(|row| row.scheme.as_str()).collect();
        // 条件须含下方断言的计数不变量：push 先插行后计 captured，两值在入队
        // 瞬间可差 1，只看行齐仍会偶发红。
        if seen.contains(&"http")
            && seen.contains(&"https")
            && rows.captured as usize == rows.rows.len()
        {
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
        rows = backend
            .capture_rows("s5", 10)
            .expect("running capture session");
    }
    assert_eq!(
        rows.captured as usize,
        rows.rows.len(),
        "尾部窗口里的行数应与累计计数一致"
    );
    let schemes: Vec<&str> = rows.rows.iter().map(|row| row.scheme.as_str()).collect();
    assert!(
        schemes.contains(&"http") && schemes.contains(&"https"),
        "两种流量形态各带各的协议: {schemes:?}"
    );
    let plain_row = rows
        .rows
        .iter()
        .find(|row| row.scheme == "http")
        .expect("plain row");
    assert_eq!(plain_row.authority, format!("svc.test:{plain_origin}"));
    assert_eq!(plain_row.path, "/x");

    // 清空即归零
    assert!(backend.clear_capture("s5"), "clear on a running session");
    let cleared = backend.capture_rows("s5", 10).expect("capture session");
    assert!(cleared.rows.is_empty(), "清空后没有行");
    assert_eq!(cleared.captured, 0, "累计计数归零");
    assert_eq!(cleared.dropped, 0, "丢弃计数一并归零");

    backend.stop(&handle).await.ok();
    std::fs::remove_dir_all(&dir).ok();
}

/// 101 Upgrade 端到端（P0 前置补测）：客户端 Upgrade 请求 → 上游 101 →
/// exchange 把客户端预发字节冲给上游 → 101 后双向裸字节互抄可达。
/// 两头（Upgrade + Connection: Upgrade）缺一 exchange 不进 101 分支，
/// 故客户端与上游的 101 都把两头写齐。
#[tokio::test]
async fn upgrade_101_tunnels_prefetched_and_subsequent_bytes_both_ways() {
    let (origin_port, mut upstream_rx) = spawn_upgrade_echo().await;
    let dir = temp("upgrade101");
    let (ca, _) = SharedCa::load_or_create(&dir).unwrap();
    let proxy = free_port().await;
    let mut cfg = localhost_config(proxy);
    cfg.rules_text = Some("127.0.0.1 svc.test".to_string());
    let engine = start_engine(cfg, ca.clone()).await;

    let mut socket = TcpStream::connect(("127.0.0.1", proxy)).await.unwrap();
    // 头与预发帧字节同一次 write：预发字节可能落在代理读侧缓冲、内核
    // socket 缓冲或上游读侧缓冲里，断言只看最终到达，不断言单 TCP 段。
    let mut request = format!(
        "GET http://svc.test:{origin_port}/ws HTTP/1.1\r\nHost: svc.test\r\nUpgrade: websocket\r\nConnection: Upgrade\r\n\r\n"
    )
    .into_bytes();
    request.extend_from_slice(b"prelude-bytes");
    socket.write_all(&request).await.unwrap();
    let mut io = BufReader::new(socket);
    let response = tokio::time::timeout(Duration::from_secs(10), http::read_head(&mut io))
        .await
        .expect("101 head in time")
        .unwrap()
        .expect("101 head");
    assert_eq!(response.status(), Some(101), "101 head: {}", response.first);

    io.get_mut().write_all(b"second-frame").await.unwrap();
    // 上游回显：读到的字节里应含 second-frame。
    let mut echoed: Vec<u8> = Vec::new();
    let mut buf = vec![0u8; 1024];
    for _ in 0..20 {
        match tokio::time::timeout(Duration::from_secs(5), io.read(&mut buf)).await {
            Ok(Ok(0)) | Ok(Err(_)) | Err(_) => break,
            Ok(Ok(n)) => {
                echoed.extend_from_slice(&buf[..n]);
                if echoed
                    .windows(b"second-frame".len())
                    .any(|w| w == b"second-frame")
                {
                    break;
                }
            }
        }
    }
    assert!(
        String::from_utf8_lossy(&echoed).contains("second-frame"),
        "upstream echo must reach client: {:?}",
        String::from_utf8_lossy(&echoed)
    );
    drop(io);

    // 上游侧：预发字节与第二帧都到达（可能同块也可能分块）。
    let mut seen: Vec<u8> = Vec::new();
    for _ in 0..20 {
        match tokio::time::timeout(Duration::from_secs(5), upstream_rx.recv()).await {
            Ok(Some(chunk)) => {
                seen.extend_from_slice(&chunk);
                let text = String::from_utf8_lossy(&seen);
                if text.contains("prelude-bytes") && text.contains("second-frame") {
                    break;
                }
            }
            _ => break,
        }
    }
    let seen = String::from_utf8_lossy(&seen).into_owned();
    assert!(
        seen.contains("prelude-bytes"),
        "prefetched bytes at upstream: {seen:?}"
    );
    assert!(
        seen.contains("second-frame"),
        "second frame at upstream: {seen:?}"
    );

    engine.stop().expect("engine stops cleanly");
    std::fs::remove_dir_all(&dir).ok();
}

/// 事件序基线（P0-2）：成功/失败两路断言既有事件的精确序；含
/// pipeline/step 的顺序关系在成功路内另行提取断言（B7）。终局 owner：
/// 成功走 record、失败走 fail，两路都以 request/end 收尾。
#[tokio::test]
async fn event_order_baseline_subsequences_success_and_failure() {
    use envboard_engine::proxy::Listen;
    use envboard_engine::{EngineBackend, EngineSpec, InstanceState, ProxyEngine};

    let plain_origin = spawn_echo(false).await;
    let closed_port = {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        drop(listener);
        port
    };
    let dir = temp("event-order");
    let (ca, _) = SharedCa::load_or_create(&dir).unwrap();
    let backend = EngineBackend::new(CaStore::new(Arc::clone(&ca)));
    let ok_traj = Arc::new(CaptureLines::default());
    let bad_traj = Arc::new(CaptureLines::default());

    fn traj_spec(port: u16, traj: Arc<CaptureLines>, capture: bool) -> EngineSpec {
        EngineSpec {
            listen: Listen::new(IpAddr::V4(Ipv4Addr::LOCALHOST), port),
            insecure_hosts: Vec::new(),
            mitm_hosts: Vec::new(),
            proxy_user: None,
            proxy_password: None,
            upstream: None,
            rules_text: Some("127.0.0.1 svc.test".to_string()),
            rules_source: None,
            log: None,
            trajectory: Some(traj),
            capture,
            capture_budget: 0,
            capabilities: Vec::new(),
        }
    }
    async fn wait_running(backend: &EngineBackend, handle: &envboard_engine::EngineHandle) {
        for _ in 0..250 {
            if !matches!(backend.report(handle).state, InstanceState::Starting) {
                break;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        assert_eq!(backend.report(handle).state, InstanceState::Running);
    }
    async fn wait_end(traj: &CaptureLines) -> Vec<String> {
        for _ in 0..250 {
            let lines = traj.0.lock().unwrap().clone();
            if lines.iter().any(|l| l.contains(r#""type":"request/end""#)) {
                return lines;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        traj.0.lock().unwrap().clone()
    }

    // 成功路（capture 开）：设计 §4.7 定版序 start → upstream → body →
    // capture/saved → response/head → end（emit_upstream 在读体之前发）。
    let ok_port = free_port().await;
    let ok_handle = backend
        .start("evord-ok".into(), traj_spec(ok_port, ok_traj.clone(), true))
        .await
        .unwrap();
    wait_running(&backend, &ok_handle).await;
    let (status, body, _) = absolute_get(
        ok_port,
        &format!("http://svc.test:{plain_origin}/x"),
        &format!("svc.test:{plain_origin}"),
        None,
    )
    .await;
    assert_eq!(status, 200, "plain must be served: {body}");
    let ok_lines = wait_end(&ok_traj).await;
    let ok_labels = event_labels(&ok_lines);
    assert!(
        is_subsequence(
            &ok_labels,
            &[
                "request/start",
                "request/upstream",
                "request/body",
                "capture/saved",
                "response/head",
                "request/end"
            ]
        ),
        "success subsequence: {ok_labels:?}"
    );
    // 精确序（§4.7，pipeline/step 已滤除后）：与设计定版序逐字一致。
    assert_eq!(
        ok_labels,
        [
            "request/start",
            "request/upstream",
            "request/body",
            "capture/saved",
            "response/head",
            "request/end"
        ],
        "exact success order"
    );
    // B7：含 pipeline/step 的顺序关系（管线已接线；event_labels 的过滤
    // 不动，这里另行提取 pipeline/step 投影断言相对序）。
    fn step_kind_of(line: &str) -> Option<String> {
        if !line.contains(r#""kind":"pipeline/step""#) {
            return None;
        }
        let cap_start = line.find(r#""capability":"#)? + r#""capability":"#.len();
        let pat = r#""kind":""#;
        let kind_start = line[cap_start..].find(pat)? + cap_start + pat.len();
        let kind_end = line[kind_start..].find('"')? + kind_start;
        Some(line[kind_start..kind_end].to_string())
    }
    let step_kinds: Vec<String> = ok_lines.iter().filter_map(|l| step_kind_of(l)).collect();
    assert!(
        is_subsequence(
            &step_kinds,
            &[
                "@span-begin",
                "@auth-check",
                "@io-body",
                "@terminal",
                "@span-finalize",
                "@finalize"
            ]
        ),
        "fixed positions must keep run order inside pipeline/step: {step_kinds:?}"
    );
    assert!(
        step_kinds.iter().any(|kind| !kind.starts_with('@')),
        "builtin steps must emit pipeline/step too: {step_kinds:?}"
    );
    // 与具名事件的交错关系：@span-begin 在 request/start 之后、@io-body
    // 在 request/body 之后、@finalize 在 request/end 之后。
    let pos_of = |needle: &str| {
        ok_lines
            .iter()
            .position(|l| l.contains(needle))
            .unwrap_or_else(|| panic!("{needle} must appear in trajectory"))
    };
    assert!(
        pos_of("@span-begin") > pos_of(r#""request/start""#),
        "span-begin after start"
    );
    assert!(
        pos_of("@io-body") > pos_of(r#""request/body""#),
        "io-body after body"
    );
    assert!(
        pos_of("@finalize") > pos_of(r#""request/end""#),
        "finalize after end"
    );

    // 失败路（改写到已关闭端口 → 上游连接失败 502）：start → … → end{error}，
    // 且无 response/head。
    let bad_port = free_port().await;
    let bad_handle = backend
        .start(
            "evord-bad".into(),
            traj_spec(bad_port, bad_traj.clone(), false),
        )
        .await
        .unwrap();
    wait_running(&backend, &bad_handle).await;
    let (status, _body, _) = absolute_get(
        bad_port,
        &format!("http://svc.test:{closed_port}/x"),
        &format!("svc.test:{closed_port}"),
        None,
    )
    .await;
    assert_eq!(status, 502);
    let bad_lines = wait_end(&bad_traj).await;
    let bad_labels = event_labels(&bad_lines);
    assert!(
        is_subsequence(&bad_labels, &["request/start", "request/end"]),
        "failure subsequence: {bad_labels:?}"
    );
    assert!(
        !bad_labels.iter().any(|l| l == "response/head"),
        "failure must not emit response/head: {bad_labels:?}"
    );
    let end_line = bad_lines
        .iter()
        .find(|l| l.contains(r#""type":"request/end""#))
        .expect("request/end");
    assert!(
        end_line.contains(r#""error":""#),
        "failure end must carry error: {end_line}"
    );

    backend.stop(&ok_handle).await.ok();
    backend.stop(&bad_handle).await.ok();
    std::fs::remove_dir_all(&dir).ok();
}

// ── P0-10 终局/帧错误/407 双路/保活补充 ──────────────────────────────

/// 原始套接字一发：写请求原文，读回响应头（不解体）。
async fn raw_exchange(proxy: u16, request: &[u8]) -> (u16, String, Vec<(String, String)>) {
    let mut socket = TcpStream::connect(("127.0.0.1", proxy)).await.unwrap();
    socket.write_all(request).await.unwrap();
    let mut reader = BufReader::new(&mut socket);
    let head = http::read_head(&mut reader)
        .await
        .unwrap()
        .expect("a response head");
    let status = head.status().unwrap_or(0);
    let first = head.first.clone();
    (status, first, head.headers)
}

/// 等轨迹出现含 needle 的终局行（轮询）。
async fn wait_traj(traj: &CaptureLines, needle: &str) -> Vec<String> {
    for _ in 0..250 {
        let lines = traj.0.lock().unwrap().clone();
        if lines.iter().any(|l| l.contains(needle)) {
            return lines;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    traj.0.lock().unwrap().clone()
}

/// 帧错误终局（D1）：400（CL+TE 双头）与 413（超限 CL）都发终局
/// LogRecord(RequestEnd error) + 正确状态码；431 只断状态无终局。
#[tokio::test]
async fn frame_errors_400_413_finalize_and_431_stays_silent() {
    use envboard_engine::proxy::Listen;
    use envboard_engine::{EngineBackend, EngineSpec, ProxyEngine};

    let dir = temp("frame-errors");
    let (ca, _) = SharedCa::load_or_create(&dir).unwrap();
    let backend = EngineBackend::new(CaStore::new(Arc::clone(&ca)));
    let traj = Arc::new(CaptureLines::default());
    let logs = Arc::new(CaptureLines::default());
    let proxy = free_port().await;
    let spec = EngineSpec {
        listen: Listen::new(IpAddr::V4(Ipv4Addr::LOCALHOST), proxy),
        insecure_hosts: Vec::new(),
        mitm_hosts: Vec::new(),
        proxy_user: None,
        proxy_password: None,
        upstream: None,
        rules_text: Some("127.0.0.1 svc.test".to_string()),
        rules_source: None,
        log: Some(logs.clone()),
        trajectory: Some(traj.clone()),
        capture: false,
        capture_budget: 0,
        capabilities: Vec::new(),
    };
    let handle = backend.start("frame".into(), spec).await.unwrap();
    for _ in 0..250 {
        if !matches!(
            backend.report(&handle).state,
            envboard_engine::InstanceState::Starting
        ) {
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }

    // 400：Content-Length 与 chunked 同在（非 0）→ request_framing Err。
    let (status, _, _) = raw_exchange(
        proxy,
        b"POST http://svc.test:80/x HTTP/1.1\r\nHost: svc.test\r\nContent-Length: 5\r\nTransfer-Encoding: chunked\r\nConnection: close\r\n\r\nhello",
    )
    .await;
    assert_eq!(status, 400);
    let lines = wait_traj(&traj, r#""type":"request/end""#).await;
    assert!(
        lines
            .iter()
            .any(|l| l.contains(r#""type":"request/end""#) && l.contains(r#""error":""#)),
        "400 must finalize with error: {lines:?}"
    );
    let loglines = wait_traj(&logs, "400").await;
    assert!(
        loglines.iter().any(|l| l.contains("400")),
        "400 must emit a log line: {loglines:?}"
    );

    // 413：声明超上限 Content-Length（不实发体，framing/read_body 先拒）。
    // max_buffered_body 默认 8MiB；声明 9MiB。
    let (status, _, _) = raw_exchange(
        proxy,
        b"POST http://svc.test:80/x HTTP/1.1\r\nHost: svc.test\r\nContent-Length: 9437184\r\nConnection: close\r\n\r\n",
    )
    .await;
    assert_eq!(status, 413);
    let lines = wait_traj_lines(&traj, 2).await;
    assert!(
        lines
            .iter()
            .filter(|l| l.contains(r#""type":"request/end""#))
            .count()
            >= 2,
        "413 must finalize too: {lines:?}"
    );
    // 裁决 4：413 那条终局须带 error（正文超限），且日志行含 413。
    assert!(
        lines
            .iter()
            .filter(|l| l.contains(r#""type":"request/end""#))
            .any(|l| l.contains(r#""error":""#) && l.contains("exceeds")),
        "413 end must carry the body-too-big error: {lines:?}"
    );
    let loglines = wait_traj(&logs, "413").await;
    assert!(
        loglines.iter().any(|l| l.contains("413")),
        "413 must emit a log line: {loglines:?}"
    );

    // 431：超大请求头在管线与 request_id 之前——只断 431 + 正文前缀，无终局。
    let mut big = Vec::new();
    big.extend_from_slice(b"GET http://svc.test:80/x HTTP/1.1\r\nHost: svc.test\r\nX-Pad: ");
    big.extend_from_slice(&vec![b'a'; 70 * 1024]);
    big.extend_from_slice(b"\r\nConnection: close\r\n\r\n");
    let (status, first, _) = raw_exchange(proxy, &big).await;
    assert_eq!(status, 431, "{first}");
    tokio::time::sleep(Duration::from_millis(200)).await;
    let lines = traj.0.lock().unwrap().clone();
    assert_eq!(
        lines
            .iter()
            .filter(|l| l.contains(r#""type":"request/end""#))
            .count(),
        2,
        "431 must not add a terminal record: {lines:?}"
    );

    backend.stop(&handle).await.ok();
    std::fs::remove_dir_all(&dir).ok();
}

async fn wait_traj_lines(traj: &CaptureLines, ends: usize) -> Vec<String> {
    for _ in 0..250 {
        let lines = traj.0.lock().unwrap().clone();
        if lines
            .iter()
            .filter(|l| l.contains(r#""type":"request/end""#))
            .count()
            >= ends
        {
            return lines;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    traj.0.lock().unwrap().clone()
}

/// 隧道内 407（D6）：CONNECT 带凭据过入口门、内层不带——断言挑战头原字节
/// 与终局（LogRecord 407 + RequestEnd error None）。
#[tokio::test]
async fn tunnel_inner_407_carries_challenge_and_finalizes() {
    use envboard_engine::proxy::Listen;
    use envboard_engine::{EngineBackend, EngineSpec, InstanceState, ProxyEngine};

    let tls_origin = spawn_echo(true).await;
    let dir = temp("tunnel407");
    let (ca, _) = SharedCa::load_or_create(&dir).unwrap();
    let backend = EngineBackend::new(CaStore::new(Arc::clone(&ca)));
    let traj = Arc::new(CaptureLines::default());
    let logs = Arc::new(CaptureLines::default());
    let proxy = free_port().await;
    let creds = basic("alice", "s3cret");
    let spec = EngineSpec {
        listen: Listen::new(IpAddr::V4(Ipv4Addr::LOCALHOST), proxy),
        insecure_hosts: vec!["svc.test".to_string()],
        mitm_hosts: Vec::new(),
        proxy_user: Some("alice".into()),
        proxy_password: Some("s3cret".into()),
        upstream: None,
        rules_text: Some("127.0.0.1 svc.test".to_string()),
        rules_source: None,
        log: Some(logs.clone()),
        trajectory: Some(traj.clone()),
        capture: false,
        capture_budget: 0,
        capabilities: Vec::new(),
    };
    let handle = backend.start("tun407".into(), spec).await.unwrap();
    for _ in 0..250 {
        if !matches!(backend.report(&handle).state, InstanceState::Starting) {
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert_eq!(backend.report(&handle).state, InstanceState::Running);

    // CONNECT 带凭据过入口门 → 200 → 隧道内 GET 不带凭据 → 内层 407。
    let mut socket = TcpStream::connect(("127.0.0.1", proxy)).await.unwrap();
    socket
        .write_all(
            format!("CONNECT svc.test:{tls_origin} HTTP/1.1\r\nHost: svc.test:{tls_origin}\r\nProxy-Authorization: Basic {creds}\r\n\r\n").as_bytes(),
        )
        .await
        .unwrap();
    let established = read_head_raw(&mut socket).await.expect("CONNECT 200");
    assert_eq!(established.status(), Some(200));
    let connector = TlsConnector::from(client_config(&ca));
    let tls = connector
        .connect(ServerName::try_from("svc.test").unwrap(), socket)
        .await
        .unwrap();
    let mut io = BufReader::new(tls);
    io.get_mut()
        .write_all(b"GET /hello HTTP/1.1\r\nHost: svc.test\r\nConnection: close\r\n\r\n")
        .await
        .unwrap();
    let response = http::read_head(&mut io)
        .await
        .unwrap()
        .expect("inner 407 head");
    assert_eq!(response.status(), Some(407));
    assert_eq!(
        response.header("proxy-authenticate"),
        Some("Basic realm=\"envboard\""),
        "inner 407 must carry the challenge verbatim: {}",
        response.first
    );
    let lines = wait_traj(&traj, r#""type":"request/end""#).await;
    assert!(
        lines.iter().any(|l| l.contains(r#""type":"request/end""#)),
        "inner 407 must finalize: {lines:?}"
    );
    // 裁决 6：隧道内 407 须有 request/start，且 RequestEnd error=None（D6）。
    assert!(
        lines
            .iter()
            .any(|l| l.contains(r#""type":"request/start""#)),
        "inner 407 must emit request/start: {lines:?}"
    );
    let end407 = lines
        .iter()
        .find(|l| l.contains(r#""type":"request/end""#))
        .expect("request/end");
    assert!(
        end407.contains(r#""error":null"#),
        "inner 407 RequestEnd error must be None: {end407}"
    );
    let loglines = wait_traj(&logs, "407").await;
    assert!(
        loglines.iter().any(|l| l.contains("407")),
        "inner 407 log line: {loglines:?}"
    );

    backend.stop(&handle).await.ok();
    std::fs::remove_dir_all(&dir).ok();
}

/// absolute 保活第二请求无凭据 407：第一请求带凭据成功（保活），第二请求
/// 同连接不带凭据 → 管道 auth_check 407 带挑战头，且与隧道内 407 同路有
/// 终局（request/start + RequestEnd error=null + 407 日志行，裁决第 2 轮）。
/// 上游用保活夹具（不 shutdown、按 Content-Length 回读）。
#[tokio::test]
async fn absolute_keepalive_second_request_without_credentials_gets_407_with_challenge() {
    use envboard_engine::proxy::Listen;
    use envboard_engine::{EngineBackend, EngineSpec, InstanceState, ProxyEngine};

    let origin_port = spawn_keepalive_echo().await;
    let dir = temp("keepalive407");
    let (ca, _) = SharedCa::load_or_create(&dir).unwrap();
    let backend = EngineBackend::new(CaStore::new(Arc::clone(&ca)));
    let traj = Arc::new(CaptureLines::default());
    let logs = Arc::new(CaptureLines::default());
    let proxy = free_port().await;
    let spec = EngineSpec {
        listen: Listen::new(IpAddr::V4(Ipv4Addr::LOCALHOST), proxy),
        insecure_hosts: Vec::new(),
        mitm_hosts: Vec::new(),
        proxy_user: Some("alice".into()),
        proxy_password: Some("s3cret".into()),
        upstream: None,
        rules_text: Some("127.0.0.1 svc.test".to_string()),
        rules_source: None,
        log: Some(logs.clone()),
        trajectory: Some(traj.clone()),
        capture: false,
        capture_budget: 0,
        capabilities: Vec::new(),
    };
    let handle = backend.start("keepalive407".into(), spec).await.unwrap();
    for _ in 0..250 {
        if !matches!(backend.report(&handle).state, InstanceState::Starting) {
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert_eq!(backend.report(&handle).state, InstanceState::Running);

    let creds = basic("alice", "s3cret");
    let mut socket = TcpStream::connect(("127.0.0.1", proxy)).await.unwrap();
    let mut reader = BufReader::new(&mut socket);
    // 第一发：带凭据、保活（无 Connection: close）。
    reader
        .get_mut()
        .write_all(
            format!("GET http://svc.test:{origin_port}/one HTTP/1.1\r\nHost: svc.test\r\nProxy-Authorization: Basic {creds}\r\n\r\n").as_bytes(),
        )
        .await
        .unwrap();
    let first = http::read_head(&mut reader)
        .await
        .unwrap()
        .expect("first head");
    assert_eq!(first.status(), Some(200), "{}", first.first);
    let _ = http::read_body(
        &mut reader,
        http::response_framing("GET", 200, &first),
        http::MAX_BODY_BYTES,
    )
    .await
    .unwrap();
    // 第二发：同连接、不带凭据。保活循环的入口复查（handle_client 门在
    // 首头、绝对形态循环逐轮 load_full 后由 auth_check 接管——absolute
    // 循环无独立入口门，第二发走管道 auth_check 407）。
    reader
        .get_mut()
        .write_all(
            format!("GET http://svc.test:{origin_port}/two HTTP/1.1\r\nHost: svc.test\r\n\r\n")
                .as_bytes(),
        )
        .await
        .unwrap();
    let second = http::read_head(&mut reader)
        .await
        .unwrap()
        .expect("second head");
    assert_eq!(second.status(), Some(407), "{}", second.first);
    assert_eq!(
        second.header("proxy-authenticate"),
        Some("Basic realm=\"envboard\"")
    );
    // 裁决第 2 轮：第二请求经管道 auth_check，与隧道内 407 同路有终局——
    // 两发各有 request/start，两个 RequestEnd 皆 error=null，日志含 407 行。
    let lines = wait_traj_lines(&traj, 2).await;
    let starts = lines
        .iter()
        .filter(|l| l.contains(r#""type":"request/start""#))
        .count();
    assert!(
        starts >= 2,
        "both requests must emit request/start: {lines:?}"
    );
    let ends: Vec<&String> = lines
        .iter()
        .filter(|l| l.contains(r#""type":"request/end""#))
        .collect();
    assert!(ends.len() >= 2, "both requests must finalize: {lines:?}");
    assert!(
        ends.iter().all(|l| l.contains(r#""error":null"#)),
        "407 RequestEnd error must be None (D6): {ends:?}"
    );
    let loglines = wait_traj(&logs, "407").await;
    assert!(
        loglines.iter().any(|l| l.contains("407")),
        "second-request 407 must emit a log line: {loglines:?}"
    );

    backend.stop(&handle).await.ok();
    std::fs::remove_dir_all(&dir).ok();
}

/// 保活回显上游：一连接多请求、不 shutdown，按 Content-Length 回读。
async fn spawn_keepalive_echo() -> u16 {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    tokio::spawn(async move {
        loop {
            let Ok((mut tcp, _)) = listener.accept().await else {
                return;
            };
            tokio::spawn(async move {
                let mut reader = BufReader::new(&mut tcp);
                loop {
                    let Ok(Some(head)) = http::read_head(&mut reader).await else {
                        break;
                    };
                    let framing = http::request_framing(head.method().unwrap_or("GET"), &head)
                        .unwrap_or(http::Framing::Empty);
                    let Ok(body) =
                        http::read_body(&mut reader, framing, http::MAX_BODY_BYTES).await
                    else {
                        break;
                    };
                    let payload = format!("keepalive body={}\n", String::from_utf8_lossy(&body));
                    let response = format!(
                        "HTTP/1.1 200 OK\r\nContent-Length: {}\r\n\r\n{}",
                        payload.len(),
                        payload
                    );
                    if reader
                        .get_mut()
                        .write_all(response.as_bytes())
                        .await
                        .is_err()
                    {
                        break;
                    }
                }
            });
        }
    });
    port
}

/// 裁决 6 后半：入口门与盲隧道 407 仍静默（无轨迹、无日志）——只有 origin
/// 定型后的隧道内 407 才可见（§0.11/D6 边界）。
#[tokio::test]
async fn entry_and_blind_tunnel_407_stay_silent() {
    use envboard_engine::proxy::Listen;
    use envboard_engine::{EngineBackend, EngineSpec, InstanceState, ProxyEngine};

    let dir = temp("gate407-silent");
    let (ca, _) = SharedCa::load_or_create(&dir).unwrap();
    let backend = EngineBackend::new(CaStore::new(Arc::clone(&ca)));
    let traj = Arc::new(CaptureLines::default());
    let logs = Arc::new(CaptureLines::default());
    let proxy = free_port().await;
    let spec = EngineSpec {
        listen: Listen::new(IpAddr::V4(Ipv4Addr::LOCALHOST), proxy),
        insecure_hosts: Vec::new(),
        // mitm 名单只含 other.test：svc.test 走盲隧道，其 CONNECT 由入口门
        // 在管线外拦截（无凭据进不了隧道），静默断言与入口门同此。
        mitm_hosts: vec!["other.test".to_string()],
        proxy_user: Some("alice".into()),
        proxy_password: Some("s3cret".into()),
        upstream: None,
        rules_text: Some("127.0.0.1 svc.test".to_string()),
        rules_source: None,
        log: Some(logs.clone()),
        trajectory: Some(traj.clone()),
        capture: false,
        capture_budget: 0,
        capabilities: Vec::new(),
    };
    let handle = backend.start("gatesilent".into(), spec).await.unwrap();
    for _ in 0..250 {
        if !matches!(backend.report(&handle).state, InstanceState::Starting) {
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert_eq!(backend.report(&handle).state, InstanceState::Running);

    // 入口门：absolute 无凭据 → 407 带挑战头，静默。
    let (status, first, _headers) = raw_exchange(
        proxy,
        b"GET http://svc.test:80/x HTTP/1.1\r\nHost: svc.test\r\nConnection: close\r\n\r\n",
    )
    .await;
    assert_eq!(status, 407, "{first}");
    // 盲隧道：CONNECT（mitm 名单外）无凭据 → 入口门 407，静默。
    let (status, first, _headers) = raw_exchange(
        proxy,
        b"CONNECT svc.test:443 HTTP/1.1\r\nHost: svc.test:443\r\n\r\n",
    )
    .await;
    assert_eq!(status, 407, "{first}");

    tokio::time::sleep(Duration::from_millis(300)).await;
    let traj_lines = traj.0.lock().unwrap().clone();
    let log_lines = logs.0.lock().unwrap().clone();
    assert!(
        traj_lines.is_empty(),
        "entry/blind 407 must emit no trajectory: {traj_lines:?}"
    );
    assert!(
        log_lines.is_empty(),
        "entry/blind 407 must emit no log line: {log_lines:?}"
    );

    backend.stop(&handle).await.ok();
    std::fs::remove_dir_all(&dir).ok();
}

// ── 双 signer 公开装配面（S2 worked example 的集成侧）──
// P1 返修后 ctx 能力面读/写为 pub：本文件替身是外部 crate 工厂产物，真写头
// （签名 = sha256(sk) hex，与 pipeline.rs crate 内替身同口径），并经回显
// 上游断言两头真实到达上游——只认真引擎经 EngineBackend 的整链。runner
// 内部面（快照/回滚/enter 等）仍 pub(crate)，外部步不可见、不受影响。

mod signer_face {
    use std::collections::BTreeMap;
    use std::sync::{Arc, Mutex};

    use async_trait::async_trait;
    use envboard_engine::pipeline::{
        Anchor, Capability, CapabilityFactory, CapabilityInstanceSpec, CapabilitySecrets, Control,
        Fault, Field, Mode, OnError, RequestCtx, WriteClaim, WriteSet,
    };

    pub struct HeaderSigner {
        header: String,
        policy: OnError,
        signature: String,
    }

    #[async_trait]
    impl Capability for HeaderSigner {
        fn kind(&self) -> &str {
            "signer"
        }
        fn writes(&self) -> WriteSet {
            WriteSet::new(vec![WriteClaim::keyed(
                Field::Header,
                &self.header,
                Mode::Replace,
            )])
        }
        fn anchor(&self) -> Anchor {
            Anchor::PostBody
        }
        fn error_policy(&self) -> OnError {
            self.policy
        }
        async fn on_request(&self, ctx: &mut RequestCtx<'_>) -> Result<Control, Fault> {
            ctx.set_header(&self.header, &self.signature)
                .map_err(|e| Fault::new(502, e.to_string()))?;
            Ok(Control::Continue)
        }
    }

    pub struct CountingFactory {
        pub builds: Arc<Mutex<BTreeMap<String, u64>>>,
    }

    impl CapabilityFactory for CountingFactory {
        fn build(&self, spec: &CapabilityInstanceSpec) -> Result<Arc<dyn Capability>, String> {
            *self
                .builds
                .lock()
                .unwrap()
                .entry(spec.instance.clone())
                .or_default() += 1;
            let header = spec
                .config
                .get("header")
                .map(String::as_str)
                .unwrap_or("x-signature")
                .to_string();
            let secret = spec.secrets.get("sk").unwrap_or_default();
            Ok(Arc::new(HeaderSigner {
                header,
                policy: spec.on_error,
                signature: envboard_engine::sha256::hex(secret.as_bytes()),
            }))
        }

        fn required_secrets(&self) -> &'static [&'static str] {
            &["sk"]
        }
    }

    pub fn instance_spec(
        kind: &str,
        instance: &str,
        header: &str,
        seq: u32,
        secret: &str,
    ) -> CapabilityInstanceSpec {
        CapabilityInstanceSpec {
            kind: kind.to_string(),
            instance: instance.to_string(),
            anchor: Anchor::PostBody,
            on_error: OnError::Fail,
            enabled: true,
            seq,
            budget_ms: Some(100),
            config: BTreeMap::from([("header".to_string(), header.to_string())]),
            secrets: CapabilitySecrets::new(BTreeMap::from([(
                "sk".to_string(),
                secret.to_string(),
            )])),
        }
    }
}

#[tokio::test]
async fn signer_backend_face_counts_and_unknown_kind_keeps_serving() {
    use std::collections::BTreeMap;
    use std::sync::{Arc, Mutex};

    use envboard_engine::pipeline::CapabilityRegistry;
    use envboard_engine::proxy::Listen;
    use envboard_engine::{EngineBackend, EngineSpec, InstanceState, ProxyEngine};

    let origin_port = spawn_echo_headers().await;
    let dir = temp("signer-face");
    let (ca, _) = SharedCa::load_or_create(&dir).unwrap();
    let builds = Arc::new(Mutex::new(BTreeMap::<String, u64>::new()));
    let mut registry = CapabilityRegistry::new();
    registry
        .register(
            "signer",
            Arc::new(signer_face::CountingFactory {
                builds: builds.clone(),
            }),
        )
        .unwrap();
    let backend = EngineBackend::new(CaStore::new(Arc::clone(&ca)))
        .with_capability_registry(Arc::new(registry));
    let proxy = free_port().await;
    let base = EngineSpec {
        listen: Listen::new(IpAddr::V4(Ipv4Addr::LOCALHOST), proxy),
        insecure_hosts: Vec::new(),
        mitm_hosts: Vec::new(),
        proxy_user: None,
        proxy_password: None,
        upstream: None,
        rules_text: None,
        rules_source: None,
        log: None,
        trajectory: None,
        capture: false,
        capture_budget: 0,
        capabilities: Vec::new(),
    };
    let mut spec1 = base.clone();
    spec1.capabilities = vec![
        signer_face::instance_spec("signer", "signer-a", "authorization", 0, "sk-a-sentinel"),
        signer_face::instance_spec("signer", "signer-b", "x-signature", 1, "sk-b-sentinel"),
    ];
    let handle = backend
        .start("signer-face".into(), spec1.clone())
        .await
        .unwrap();
    for _ in 0..250 {
        if !matches!(backend.report(&handle).state, InstanceState::Starting) {
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    assert_eq!(backend.report(&handle).state, InstanceState::Running);
    {
        let builds = builds.lock().unwrap();
        assert_eq!(builds.get("signer-a"), Some(&1));
        assert_eq!(builds.get("signer-b"), Some(&1));
        assert!(!spec1.hashable_json().contains("sk-a-sentinel"));
    }

    // 只改 a 的 sk：公开面计数同样只重建 a（ptr_eq 证据在 src/backend.rs）。
    let mut spec2 = spec1.clone();
    spec2.capabilities[0] =
        signer_face::instance_spec("signer", "signer-a", "authorization", 0, "sk-a-changed");
    backend.apply(&handle, spec2.clone()).unwrap();
    {
        let builds = builds.lock().unwrap();
        assert_eq!(builds.get("signer-a"), Some(&2));
        assert_eq!(builds.get("signer-b"), Some(&1));
    }

    // 双 signer 真写头：上游回显正文须同时含两头（签名 = sha256(sk) hex），
    // 且明文 secret 不回显。a 已在上一步换键，故此处断言新签名。
    {
        let sig_a = envboard_engine::sha256::hex(b"sk-a-changed");
        let sig_b = envboard_engine::sha256::hex(b"sk-b-sentinel");
        let mut socket = TcpStream::connect(("127.0.0.1", proxy)).await.unwrap();
        socket
            .write_all(
                format!("GET http://127.0.0.1:{origin_port}/x HTTP/1.1\r\nHost: svc.test\r\nConnection: close\r\n\r\n")
                    .as_bytes(),
            )
            .await
            .unwrap();
        let mut out = Vec::new();
        socket.read_to_end(&mut out).await.unwrap();
        let text = String::from_utf8_lossy(&out).into_owned();
        assert!(text.starts_with("HTTP/1.1 200"), "{text}");
        assert!(text.contains(&format!("authorization: {sig_a}")), "{text}");
        assert!(text.contains(&format!("x-signature: {sig_b}")), "{text}");
        assert!(
            !text.contains("sk-a-changed") && !text.contains("sk-b-sentinel"),
            "{text}"
        );
    }

    // 同键 Replace（公开装配面）：两实例同 header + Replace 须整次拒绝并点名双方。
    {
        let mut spec_same = spec2.clone();
        spec_same.capabilities = vec![
            signer_face::instance_spec("signer", "signer-a", "authorization", 0, "sk-a-changed"),
            signer_face::instance_spec("signer", "signer-b", "authorization", 1, "sk-b-sentinel"),
        ];
        let err = backend
            .apply(&handle, spec_same)
            .expect_err("same-key Replace must reject apply");
        assert_eq!(err.code, envboard_engine::ErrorCode::InvalidConfig);
        assert!(
            err.message.contains("signer/signer-a") && err.message.contains("signer/signer-b"),
            "{}",
            err.message
        );
    }

    // 未知 kind apply 被拒后旧快照继续服务（发一发仍 200）。
    let mut spec3 = spec2.clone();
    spec3.capabilities = vec![signer_face::instance_spec(
        "signer-ghost",
        "signer-c",
        "authorization",
        0,
        "sk-c-sentinel",
    )];
    let err = backend
        .apply(&handle, spec3)
        .expect_err("unknown kind must reject apply");
    assert_eq!(err.code, envboard_engine::ErrorCode::InvalidConfig);
    assert!(!err.message.contains("sk-c-sentinel"), "{}", err.message);

    let mut socket = TcpStream::connect(("127.0.0.1", proxy)).await.unwrap();
    let mut reader = BufReader::new(&mut socket);
    reader
        .get_mut()
        .write_all(
            format!("GET http://127.0.0.1:{origin_port}/x HTTP/1.1\r\nHost: svc.test\r\nConnection: close\r\n\r\n")
                .as_bytes(),
        )
        .await
        .unwrap();
    let head = http::read_head(&mut reader)
        .await
        .unwrap()
        .expect("response head");
    assert_eq!(head.status(), Some(200), "{}", head.first);

    backend.stop(&handle).await.unwrap();
    std::fs::remove_dir_all(&dir).ok();
}
