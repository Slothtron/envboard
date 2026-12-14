//! M3 的数据面验收：**列表读写通**。
//!
//! 不是点界面，而是直接打 `Prepared` 拿到的门面 —— 界面用的就是同一个门面，
//! 所以这里绿了，界面点下去会走的路径也绿了。四个动作一条链：
//! 建 → 起 → 停 → 删，每一步之后都读一次 `snapshot()` 看它确实变了；
//! 再补两条错误路径（重名、坏名字），确认信封是 `code` 而不是 panic。
//!
//! 状态目录每次测试独立生成，测试结束由 RAII 清理；不碰固定目录，可并行重复运行。

use std::collections::BTreeMap;
use std::io::{Read, Write};
use std::net::TcpStream;
use std::path::PathBuf;
use std::time::Duration;

use envboard_host::HostOptions;
use envboard_protocol::{
    CapabilityInstancePutReq, EnvCreateReq, EnvPatchReq, ProxyPutReq, RulesImportReq,
};

/// 测试内自建的最小回显源：收请求头 → 把收到的头逐行回显成正文。
/// 关停：drop listener 后 accept 循环自然结束（端口 0，随机空闲）。
fn spawn_echo() -> u16 {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("echo listener");
    let port = listener.local_addr().unwrap().port();
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(mut tcp) = stream else { break };
            std::thread::spawn(move || {
                let _ = tcp.set_read_timeout(Some(Duration::from_secs(5)));
                let mut raw: Vec<u8> = Vec::new();
                let mut chunk = [0u8; 4096];
                let head_end = loop {
                    match tcp.read(&mut chunk) {
                        Ok(0) | Err(_) => break None,
                        Ok(n) => {
                            raw.extend_from_slice(&chunk[..n]);
                            if let Some(pos) = find_subslice(&raw, b"\r\n\r\n") {
                                break Some(pos + 4);
                            }
                        }
                    }
                };
                let Some(head_end) = head_end else { return };
                // Content-Length 有则把正文读全（GET 无体时已齐）。
                let head_text = String::from_utf8_lossy(&raw[..head_end]).into_owned();
                let mut content_length = 0usize;
                for line in head_text.lines() {
                    if let Some((name, value)) = line.split_once(':')
                        && name.trim().eq_ignore_ascii_case("Content-Length")
                    {
                        content_length = value.trim().parse().unwrap_or(0);
                    }
                }
                while raw.len() < head_end + content_length {
                    match tcp.read(&mut chunk) {
                        Ok(0) | Err(_) => break,
                        Ok(n) => raw.extend_from_slice(&chunk[..n]),
                    }
                }
                let body = text_echo(&raw[..head_end]);
                let response = format!(
                    "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                );
                let _ = tcp.write_all(response.as_bytes());
                let _ = tcp.shutdown(std::net::Shutdown::Both);
            });
        }
    });
    port
}

fn text_echo(head_bytes: &[u8]) -> String {
    String::from_utf8_lossy(head_bytes).into_owned()
}

fn find_subslice(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    haystack
        .windows(needle.len())
        .position(|window| window == needle)
}

/// 经行内代理发一笔普通 HTTP 请求并读回响应正文（回显源把收到的头当正文）。
fn proxied_request(proxy_port: u16, absolute_uri: &str, body: Option<&[u8]>) -> String {
    let mut stream = TcpStream::connect(("127.0.0.1", proxy_port)).expect("connect proxy");
    stream
        .set_read_timeout(Some(Duration::from_secs(10)))
        .expect("read timeout");
    let mut request =
        format!("POST {absolute_uri} HTTP/1.1\r\nHost: example.test\r\nConnection: close\r\n");
    if let Some(bytes) = body {
        request.push_str(&format!("Content-Length: {}\r\n", bytes.len()));
    }
    request.push_str("\r\n");
    stream.write_all(request.as_bytes()).expect("write head");
    if let Some(bytes) = body {
        stream.write_all(bytes).expect("write body");
    }
    let mut response = String::new();
    stream.read_to_string(&mut response).expect("read response");
    let body_start = response.find("\r\n\r\n").expect("response head terminator") + 4;
    response[body_start..].to_owned()
}

fn header_value(echoed: &str, name: &str) -> Option<String> {
    echoed.lines().find_map(|line| {
        let (key, value) = line.split_once(':')?;
        key.trim()
            .eq_ignore_ascii_case(name)
            .then(|| value.trim().to_owned())
    })
}

/// 只给名字的建请求（端口交给管理器随机分）。
fn named(name: &str) -> EnvCreateReq {
    EnvCreateReq {
        name: name.to_owned(),
        ..Default::default()
    }
}

static NEXT_DIR: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

struct TempState(PathBuf);

impl TempState {
    fn path(&self) -> &PathBuf {
        &self.0
    }
}

impl Drop for TempState {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn fresh_state_dir() -> TempState {
    let seq = NEXT_DIR.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    TempState(std::env::temp_dir().join(format!("eb-0.4-data-{}-{seq}", std::process::id())))
}

#[test]
fn list_read_write_round_trip() {
    let dir = fresh_state_dir();
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .expect("test runtime");

    let prepared = envboard_host::prepare(HostOptions {
        state_dir: Some(dir.path().clone()),
        app_dir_name: Some("envboard".to_owned()),
        ..HostOptions::default()
    })
    .expect("prepare");

    runtime.block_on(async {
        let _ = prepared.startup().await.expect("startup");
        let admin = &prepared.admin;

        // 空账本：一个环境都没有，界面的空态就是这一帧。
        assert!(admin.list().expect("list").is_empty());

        // 建两条（端口由管理器在区间里随机分）；alpha 带环境鉴权，供停机后清除。
        let alpha = EnvCreateReq {
            proxy_user: Some("alice".into()),
            proxy_password: Some("s3cret".into()),
            ..named("alpha")
        };
        let a = admin.create(&alpha).expect("create alpha");
        let b = admin.create(&named("beta")).expect("create beta");
        assert_eq!(a.health, "stopped");
        assert!(a.proxy_auth_enabled);
        assert!(!serde_json::to_string(&a).unwrap().contains("s3cret"));
        assert_ne!(a.listen.port, b.listen.port, "两个环境不该分到同一个端口");

        // 起 alpha：start 之后 get 看到的必须是 running（不是 starting 的旧值）。
        let started = admin.start("alpha").await.expect("start alpha");
        assert_eq!(started.health, "running", "启动后应为 running：{started:?}");
        assert_eq!(admin.get("alpha").expect("get").health, "running");

        // 运行中的停机字段必须整单拒绝，界面不能暗示热字段已经保存。
        for patch in [
            EnvPatchReq {
                name: Some("renamed".to_owned()),
                ..Default::default()
            },
            EnvPatchReq {
                listen: Some(envboard_protocol::ListenReq {
                    host: Some("127.0.0.1".to_owned()),
                    port: Some(a.listen.port + 1),
                }),
                ..Default::default()
            },
            EnvPatchReq {
                proxy_user: Some(Some("new".to_owned())),
                proxy_password: Some(Some("new-pass".to_owned())),
                ..Default::default()
            },
        ] {
            let error = admin.update("alpha", &patch).unwrap_err();
            assert_eq!(error.code.as_str(), "conflict", "停机字段运行中必须拒绝");
        }
        assert_eq!(admin.get("alpha").expect("still alpha").name, "alpha");

        // 快照带代次：写操作之后代次必须变（界面靠它省掉无差异重绘）。
        let (cursor_before, _) = admin.snapshot().expect("snapshot");
        let stopped = admin.stop("alpha").await.expect("stop alpha");
        assert_eq!(stopped.health, "stopped");
        let (cursor_after, rows) = admin.snapshot().expect("snapshot");
        assert!(cursor_after > cursor_before, "账本代次应当前进");
        assert_eq!(rows.len(), 2);

        // typed PATCH 经 Admin 转账本 JSON：缺省保留鉴权，显式 null 清除两端凭据。
        let preserved = admin
            .update("alpha", &EnvPatchReq::default())
            .expect("patch without credentials");
        assert!(preserved.proxy_auth_enabled, "未提及的凭据必须保留");
        let cleared = admin
            .update(
                "alpha",
                &EnvPatchReq {
                    proxy_user: Some(None),
                    proxy_password: Some(None),
                    ..Default::default()
                },
            )
            .expect("clear environment credentials");
        assert!(!cleared.proxy_auth_enabled);
        assert_eq!(cleared.health, "stopped");
        assert!(
            !admin
                .get("alpha")
                .expect("get cleared alpha")
                .proxy_auth_enabled
        );

        // 停机后可整体替换 listen，并用 [] 清空域名列表（不是省略字段）。
        let changed = admin
            .update(
                "alpha",
                &EnvPatchReq {
                    listen: Some(envboard_protocol::ListenReq {
                        host: Some("127.0.0.1".to_owned()),
                        port: Some(19999),
                    }),
                    insecure_hosts: Some(vec![]),
                    ..Default::default()
                },
            )
            .expect("full listen and empty list");
        assert_eq!(changed.listen.port, 19999);
        assert!(changed.insecure_hosts.is_empty());

        // 错误信封：重名、坏名字都必须是 Error（code + message），不是 panic。
        let dup = admin.create(&named("beta")).unwrap_err();
        assert!(!dup.message.is_empty(), "错误必须带人话 message：{dup:?}");
        let bad = admin.create(&named("has space / slash")).unwrap_err();
        assert!(!bad.code.as_str().is_empty());

        // 规则闭环：typed 导入返回真实跳过计数；被绑定时删除必须拒绝，解绑后才能删。
        let imported = admin
            .rules_import(&RulesImportReq {
                name: "corp".to_owned(),
                text: "10.0.0.1 api.example.com\nnonsense\n".to_owned(),
            })
            .expect("import rules");
        assert_eq!(imported.entries, 1);
        assert_eq!(imported.skipped, 1);
        assert!(
            admin
                .rules_list()
                .expect("rules list")
                .contains(&"corp".to_owned())
        );
        assert!(
            admin
                .rules_read("corp")
                .expect("rules read")
                .contains("api.example.com")
        );
        let bound = admin
            .update(
                "alpha",
                &EnvPatchReq {
                    rules: Some(Some("corp".to_owned())),
                    ..Default::default()
                },
            )
            .expect("bind rules");
        assert_eq!(bound.rules.as_deref(), Some("corp"));
        let refused = admin.rules_delete("corp").unwrap_err();
        assert_eq!(refused.code.as_str(), "conflict");
        assert!(refused.message.contains("alpha"), "conflict 必须点名引用方");
        admin
            .update(
                "alpha",
                &EnvPatchReq {
                    rules: Some(None),
                    ..Default::default()
                },
            )
            .expect("unbind rules");
        admin.rules_delete("corp").expect("delete unbound rules");
        assert!(admin.rules_list().expect("rules list").is_empty());

        // 删一条：列表少一行，再读一次确认真的没了。
        admin.remove("beta").expect("remove beta");
        let rows = admin.list().expect("list");
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].name, "alpha");
    });
}

/// M2 的上游代理闭环：typed PUT → 引用可见 → 引用删除保护 → 解绑后删除。
/// 凭据只进不出：所有 view（单个 / 列表 / 覆盖后的结果）序列化后都不含用户名或密码。
#[test]
fn proxy_round_trip_reference_guard_and_no_credential_echo() {
    let dir = fresh_state_dir();
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .expect("test runtime");
    let prepared = envboard_host::prepare(HostOptions {
        state_dir: Some(dir.path().clone()),
        app_dir_name: Some("envboard".to_owned()),
        ..HostOptions::default()
    })
    .expect("prepare");

    runtime.block_on(async {
        let _ = prepared.startup().await.expect("startup");
        let admin = &prepared.admin;
        assert!(admin.proxy_list().expect("proxy list").is_empty());

        let saved = admin
            .proxy_put(&ProxyPutReq {
                name: "corp".to_owned(),
                host: "proxy.example.com".to_owned(),
                port: Some(8080),
                user: Some("alice".to_owned()),
                password: Some("s3cret".to_owned()),
            })
            .expect("put proxy");
        assert_eq!(saved.name, "corp");
        assert_eq!(saved.host, "proxy.example.com");
        assert_eq!(saved.port, 8080);
        assert!(saved.has_auth);
        assert!(saved.references.is_empty());
        assert!(!serde_json::to_string(&saved).unwrap().contains("alice"));
        assert!(!serde_json::to_string(&saved).unwrap().contains("s3cret"));

        // 单读与列表一致，且都没有凭据回显。
        let got = admin.proxy_get("corp").expect("get proxy");
        assert_eq!(got, saved);
        assert_eq!(admin.proxy_list().expect("proxy list").len(), 1);
        assert!(
            !serde_json::to_string(&admin.proxy_list().expect("proxy list"))
                .unwrap()
                .contains("s3cret")
        );

        // 被环境引用后，视图点名引用方；删除必须被账本拒绝。
        let env = admin
            .create(&EnvCreateReq {
                name: "alpha".to_owned(),
                upstream: Some("corp".to_owned()),
                ..Default::default()
            })
            .expect("create alpha");
        assert_eq!(env.upstream.as_deref(), Some("corp"));
        assert_eq!(
            admin.proxy_get("corp").expect("get bound proxy").references,
            vec!["alpha".to_owned()]
        );
        let refused = admin.proxy_delete("corp").unwrap_err();
        assert_eq!(refused.code.as_str(), "conflict");
        assert!(refused.message.contains("alpha"), "conflict 必须点名引用方");

        // 同名覆盖：typed PUT 不带凭据即明确关闭鉴权；旧凭据不出现在任何视图里。
        let replaced = admin
            .proxy_put(&ProxyPutReq {
                name: "corp".to_owned(),
                host: "10.0.0.9".to_owned(),
                port: Some(3128),
                user: None,
                password: None,
            })
            .expect("replace proxy");
        assert_eq!(replaced.host, "10.0.0.9");
        assert_eq!(replaced.port, 3128);
        assert!(!replaced.has_auth);
        assert_eq!(
            replaced.references,
            vec!["alpha".to_owned()],
            "覆盖不应丢掉引用关系"
        );
        assert!(!serde_json::to_string(&replaced).unwrap().contains("s3cret"));

        // 解绑后删除成功，清单回到空。
        admin
            .update(
                "alpha",
                &EnvPatchReq {
                    upstream: Some(None),
                    ..Default::default()
                },
            )
            .expect("unbind proxy");
        admin.proxy_delete("corp").expect("delete unbound proxy");
        assert!(admin.proxy_list().expect("proxy list").is_empty());
    });
}

/// True-chain proof (B9 + signer): real composition root -> signer put ->
/// env binding -> start -> proxied request to a local echo origin -> the
/// [[authorization]] header must equal the independently computed HMAC.
///
/// Expected value is recomputed HERE from the canonical contract
/// (METHOD\nPATH\nsha256hex(body)\nak) with engine's sha256 + a test-local
/// HMAC built only on that digest — never via signer.rs internals, so a
/// canonical-format drift on either side turns this test red.
#[test]
fn signer_writes_expected_hmac_header_through_real_assembled_proxy() {
    let dir = fresh_state_dir();
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .expect("test runtime");
    let prepared = envboard_host::prepare(HostOptions {
        state_dir: Some(dir.path().clone()),
        app_dir_name: Some("envboard".to_owned()),
        ..HostOptions::default()
    })
    .expect("prepare");

    // Independent HMAC-SHA256 over engine sha256 digest only.
    fn hex_lower(bytes: &[u8]) -> String {
        bytes.iter().map(|b| format!("{b:02x}")).collect()
    }
    fn hmac_sha256(key: &[u8], message: &[u8]) -> Vec<u8> {
        let mut block = [0u8; 64];
        if key.len() > 64 {
            block[..32].copy_from_slice(&envboard_engine::sha256::digest(key));
        } else {
            block[..key.len()].copy_from_slice(key);
        }
        let mut inner: Vec<u8> = block.iter().map(|b| b ^ 0x36).collect();
        inner.extend_from_slice(message);
        let inner_digest = envboard_engine::sha256::digest(&inner);
        let mut outer: Vec<u8> = block.iter().map(|b| b ^ 0x5c).collect();
        outer.extend_from_slice(&inner_digest);
        envboard_engine::sha256::digest(&outer).to_vec()
    }

    const AK: &str = "ak-test-001";
    const SK: &str = "sk-test-001-secret";
    const BODY: &[u8] = b"hello-signer";

    runtime.block_on(async {
        let _ = prepared.startup().await.expect("startup");
        let admin = &prepared.admin;

        // kinds facade sees the real registered kind (B9 final proof layer 1).
        assert_eq!(admin.capability_kinds(), vec!["signer".to_owned()]);

        // put signer bound to the default header (no config header -> authorization).
        let mut secrets = BTreeMap::new();
        secrets.insert("ak".to_owned(), AK.to_owned());
        secrets.insert("sk".to_owned(), SK.to_owned());
        let saved = admin
            .capability_instance_put(&CapabilityInstancePutReq {
                name: "signer-a".to_owned(),
                kind: "signer".to_owned(),
                anchor: "post_body".to_owned(),
                on_error: Some("fail".to_owned()),
                enabled: Some(true),
                budget_ms: None,
                config: None,
                secrets: Some(secrets),
            })
            .expect("put signer (B9: must pass with real registry)");
        assert_eq!(saved.kind, "signer");
        assert!(saved.has_secrets);
        assert!(saved.references.is_empty());
        let saved_json = serde_json::to_string(&saved).unwrap();
        assert!(
            !saved_json.contains(AK),
            "view must never echo ak: {saved_json}"
        );
        assert!(
            !saved_json.contains(SK),
            "view must never echo sk: {saved_json}"
        );

        // Echo origin + a rules-free env bound to signer-a.
        let echo_port = spawn_echo();
        let env = admin
            .create(&EnvCreateReq {
                name: "signed".to_owned(),
                capabilities: Some(vec!["signer-a".to_owned()]),
                ..Default::default()
            })
            .expect("create env");
        assert_eq!(env.capabilities, vec!["signer-a".to_owned()]);
        assert_eq!(
            admin
                .capability_instance_get("signer-a")
                .expect("get")
                .references,
            vec!["signed".to_owned()]
        );
        // Referenced instances refuse deletion and name the referrer.
        let refused = admin.capability_instance_delete("signer-a").unwrap_err();
        assert_eq!(refused.code.as_str(), "conflict");
        assert!(refused.message.contains("signed"), "{}", refused.message);
        assert!(!refused.message.contains(SK), "{}", refused.message);

        let started = admin.start("signed").await.expect("start signed env");
        assert_eq!(started.health, "running", "{started:?}");

        // One proxied POST; echo origin returns the headers it received.
        let path = "/sign?x=1";
        let absolute_uri = format!("http://127.0.0.1:{echo_port}{path}");
        let echoed = proxied_request(started.listen.port, &absolute_uri, Some(BODY));
        let seen =
            header_value(&echoed, "authorization").expect("echo origin must see the signer header");

        // Independently computed expectation from the pinned canonical string.
        let canonical = format!("POST\n{path}\n{}\n{AK}", envboard_engine::sha256::hex(BODY));
        let expected = hex_lower(&hmac_sha256(SK.as_bytes(), canonical.as_bytes()));
        assert_eq!(seen, expected, "signer header must equal independent HMAC");
        assert!(!echoed.contains(SK), "echo must never contain sk");
        assert!(
            !echoed.contains(AK),
            "ak is bound into the signature, never sent as a value"
        );

        // Cleanup: stop -> unbind -> delete.
        let stopped = admin.stop("signed").await.expect("stop signed env");
        assert_eq!(stopped.health, "stopped");
        admin
            .update(
                "signed",
                &EnvPatchReq {
                    capabilities: Some(vec![]),
                    ..Default::default()
                },
            )
            .expect("unbind signer");
        admin
            .capability_instance_delete("signer-a")
            .expect("delete signer");
        assert!(admin.capability_instance_list().expect("list").is_empty());
        admin.remove("signed").expect("remove env");
    });
}
