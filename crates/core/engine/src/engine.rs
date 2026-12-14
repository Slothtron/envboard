//! 进程内引擎实例：一个环境 = 一个 OS 线程 + 一个 current-thread runtime +
//! 一个监听端口。崩溃隔离是任务级的：请求任务 panic 只死这一条连接（tokio
//! 逐任务捕获），引擎线程整体 panic 才让实例进入 failed。
//!
//! 请求管线：
//!
//! 1. 鉴权门：CONNECT 与 absolute-URI 同一道门，不过即 407。
//! 2. 隧道/直连分流：CONNECT → MITM 按 SNI 现签；absolute-URI → 明文上游。
//! 3. 每请求取环境快照 → ConnectTarget 播种 → hosts 规则修订 resolved_addr
//!    → 按最终地址做 insecure 判定 → 上游建连（TLS 依 tls_policy）。
//! 4. 请求体缓冲 → 上游交换 → 响应写回。
//! 5. 终局 LogRecord 投递进日志出口（有界总线）。

use std::panic::AssertUnwindSafe;
use std::pin::Pin;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::task::{Context, Poll};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use arc_swap::ArcSwap;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt, BufReader, ReadBuf};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::watch;
use tokio_rustls::{TlsAcceptor, TlsConnector};

use crate::proxy::Listen;
use crate::text::parse_ip_literal;
use crate::{Error, ErrorCode};

use crate::auth;
use crate::config::{self, CompiledConfig, EngineConfig};
use crate::hosts;
use crate::http::{self, HttpError, Message};
use crate::ports::LineWriter;
use crate::target::{ConnectTarget, ProxyAuth, ProxySpec, TlsPolicy};
use crate::tls;

/// 读一个头（含保活等待）的上限：空闲连接被超时切断，不占 fd。
pub const HEAD_READ_TIMEOUT: Duration = Duration::from_secs(120);
/// 请求体读取的整体超时（有界缓冲，不给慢速请求无限占用连接）。
pub const BODY_READ_TIMEOUT: Duration = Duration::from_secs(120);
/// 上游响应头读取的空闲超时。
pub const RESPONSE_HEAD_TIMEOUT: Duration = Duration::from_secs(120);
/// 上游响应每次读取 / 客户端每次写出的空闲超时（流式正文不设总时长上限）。
pub const RESPONSE_IDLE_TIMEOUT: Duration = Duration::from_secs(120);
/// 上游 TCP 连接超时。
pub const UPSTREAM_CONNECT_TIMEOUT: Duration = Duration::from_secs(10);
/// 上游 TLS 握手超时。
pub const UPSTREAM_HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(10);
/// stop() 等待引擎线程退出的上限（超时仍返回，线程自己收尾）。
pub const SHUTDOWN_JOIN_TIMEOUT: Duration = Duration::from_secs(5);

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EngineState {
    Starting,
    Running,
    Stopped,
    /// 绑定失败即端口被占：不换端口（v2 契约），等一次显式动作。
    PortConflict {
        port: u16,
    },
    /// 线程活着但监听失效（accept 持续出错）。
    Unhealthy {
        reason: String,
    },
    /// 线程终止（panic / 引擎主循环以错误退出）。
    Failed {
        reason: String,
    },
}

impl EngineState {
    /// 契约里的状态字面量（v3 健康表）。
    pub fn as_str(&self) -> &'static str {
        match self {
            EngineState::Starting => "starting",
            EngineState::Running => "running",
            EngineState::Stopped => "stopped",
            EngineState::PortConflict { .. } => "port_conflict",
            EngineState::Unhealthy { .. } => "unhealthy",
            EngineState::Failed { .. } => "failed",
        }
    }
    pub fn reason(&self) -> Option<&str> {
        match self {
            EngineState::Unhealthy { reason } | EngineState::Failed { reason } => Some(reason),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EngineStatus {
    pub state: EngineState,
    pub config_hash: String,
    pub epoch: u64,
    pub last_error: Option<String>,
}

/// 上游连接的两种形态（absolute 明文 / CONNECT 隧道 TLS）。手写双分发实现
/// AsyncRead/AsyncWrite，避免装箱在热路径扩散。
pub(crate) enum Upstream {
    Plain(TcpStream),
    Tls(Box<tokio_rustls::client::TlsStream<TcpStream>>),
}

impl AsyncRead for Upstream {
    fn poll_read(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &mut ReadBuf<'_>,
    ) -> Poll<tokio::io::Result<()>> {
        match &mut *self {
            Upstream::Plain(stream) => Pin::new(stream).poll_read(cx, buf),
            Upstream::Tls(stream) => Pin::new(stream).poll_read(cx, buf),
        }
    }
}

impl AsyncWrite for Upstream {
    fn poll_write(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        data: &[u8],
    ) -> Poll<tokio::io::Result<usize>> {
        match &mut *self {
            Upstream::Plain(stream) => Pin::new(stream).poll_write(cx, data),
            Upstream::Tls(stream) => Pin::new(stream).poll_write(cx, data),
        }
    }
    fn poll_flush(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<tokio::io::Result<()>> {
        match &mut *self {
            Upstream::Plain(stream) => Pin::new(stream).poll_flush(cx),
            Upstream::Tls(stream) => Pin::new(stream).poll_flush(cx),
        }
    }
    fn poll_shutdown(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
    ) -> Poll<tokio::io::Result<()>> {
        match &mut *self {
            Upstream::Plain(stream) => Pin::new(stream).poll_shutdown(cx),
            Upstream::Tls(stream) => Pin::new(stream).poll_shutdown(cx),
        }
    }
}

pub(crate) struct Shared {
    pub(crate) configs: ArcSwap<CompiledConfig>,
    /// 请求日志出口（实例级、启动期注入；apply 热更不接管，杜绝静默丢日志）。
    pub(crate) log_writer: Arc<dyn LineWriter>,
    /// 请求轨迹记录器（backend Entry 持有并跨重启复用；实例只是借用）。
    pub(crate) trajectory: Arc<crate::trajectory::TrajectoryRecorder>,
    /// 抓包会话缓冲（实例生命周期；停止/重启即消失）。
    pub(crate) capture: crate::capture::CaptureBuffer,
    /// 扩展能力实例缓存（随实例生命周期；快照换入不重建同一 digest
    /// 的实例，在途请求的 Arc 克隆不受淘汰影响）。
    pub(crate) capability_cache: crate::pipeline::CapabilityCache,
    /// 共享 CA 的当前值（重新签发即整体换入，下一次 CONNECT 生效）。
    ca: crate::ca::CaStore,
    strict: Arc<rustls::ClientConfig>,
    permissive: Arc<rustls::ClientConfig>,
    bound: Listen,
    status: Mutex<EngineStatus>,
    epoch: AtomicU64,
    shutdown: watch::Sender<bool>,
}

/// 一个引擎实例的句柄。生命周期动作都是同步语义（与"装配即生效"一致）。
pub struct EngineInstance {
    shared: Arc<Shared>,
    join: Mutex<Option<std::thread::JoinHandle<()>>>,
}

impl EngineInstance {
    /// 拉起实例：配置先编译（响亮失败），线程随后台绑定；绑定结果经
    /// [EngineInstance::status] 可见（starting → running / port_conflict / failed）。
    pub fn start(
        config: EngineConfig,
        ca: crate::ca::CaStore,
        recorder: Arc<crate::trajectory::TrajectoryRecorder>,
        log_writer: Arc<dyn LineWriter>,
        capture_session_id: u64,
    ) -> Result<Self, Error> {
        // cache 先行：同一 Arc 注入 config 供 compile 建造/复用，再移入
        // Shared 字面量——解开 compile 先于 Shared 的顺序，start 签名不变。
        let mut config = config;
        let capability_cache = crate::pipeline::new_capability_cache();
        config.capability_cache = capability_cache.clone();
        let compiled = config::compile(&config)?;
        let hash = compiled.config_hash.clone();
        let bound = compiled.listen;
        let (shutdown, _) = watch::channel(false);
        let shared = Arc::new(Shared {
            configs: ArcSwap::from_pointee(compiled),
            log_writer,
            trajectory: recorder,
            capture: crate::capture::CaptureBuffer::new(
                capture_session_id,
                unix_ms(),
                if config.capture_budget > 0 {
                    config.capture_budget
                } else {
                    crate::capture::DEFAULT_CAPTURE_BUDGET
                },
                config.capture_notify.clone(),
            ),
            capability_cache,
            ca,
            strict: tls::strict_upstream_client_config()?,
            permissive: tls::permissive_upstream_client_config()?,
            bound,
            status: Mutex::new(EngineStatus {
                state: EngineState::Starting,
                config_hash: hash,
                epoch: 1,
                last_error: None,
            }),
            epoch: AtomicU64::new(1),
            shutdown,
        });
        let thread_shared = shared.clone();
        // 显式 8 MiB 栈：run_request 的 async 状态机（步克隆 + terminal
        // 双借物化）在默认 ~1 MiB 主栈下会溢出（实测 2026-12）。
        let join = std::thread::Builder::new()
            .name(format!("envboard-engine-{}", bound.port))
            .stack_size(8 * 1024 * 1024)
            .spawn(move || run_thread(thread_shared))
            .map_err(|e| {
                Error::new(
                    ErrorCode::InternalError,
                    format!("cannot spawn engine thread: {e}"),
                )
            })?;
        Ok(EngineInstance {
            shared,
            join: Mutex::new(Some(join)),
        })
    }

    /// 同步热更新：编译通过即整套换入，返回新 config_hash；编译失败即 Err，
    /// 线上旧快照继续服务。listen 是停机字段，改它必须先重启实例。
    pub fn apply_config(&self, mut config: EngineConfig) -> Result<String, Error> {
        // 强制以 Shared 的 cache 覆盖入参 cache：apply 复用同一批实例
        // 对象（快照换入不重建），入参自带的新空 cache 只会被弃用。
        config.capability_cache = self.shared.capability_cache.clone();
        let compiled = config::compile(&config)?;
        if compiled.listen != self.shared.bound {
            return Err(Error::new(
                ErrorCode::InvalidConfig,
                format!(
                    "listen is a stop-time field: bound at {}, cannot move in place; restart the instance",
                    self.shared.bound
                ),
            ));
        }
        let hash = compiled.config_hash.clone();
        self.shared.configs.store(Arc::new(compiled));
        let epoch = self.shared.epoch.fetch_add(1, Ordering::AcqRel) + 1;
        let mut status = self.shared.status.lock().unwrap();
        status.config_hash = hash.clone();
        status.epoch = epoch;
        Ok(hash)
    }

    pub fn status(&self) -> EngineStatus {
        self.shared.status.lock().unwrap().clone()
    }

    /// 抓包面内部接缝：backend 经它读取会话缓冲（不进 pub API 语义面）。
    pub(crate) fn shared_handle(&self) -> Arc<Shared> {
        self.shared.clone()
    }

    /// 仅测试：换成一条受控的线程，用来确定性地模拟 stop 超时。
    #[cfg(test)]
    pub(crate) fn replace_join_for_test(
        &self,
        join: std::thread::JoinHandle<()>,
    ) -> Option<std::thread::JoinHandle<()>> {
        self.join.lock().unwrap().replace(join)
    }

    /// 等实例离开 starting（绑定成功或冲突/失败都是"定态"）。
    pub fn wait_until_settled(&self, within: Duration) -> EngineStatus {
        let deadline = std::time::Instant::now() + within;
        loop {
            let status = self.status();
            if !matches!(status.state, EngineState::Starting)
                || std::time::Instant::now() >= deadline
            {
                return status;
            }
            std::thread::sleep(Duration::from_millis(2));
        }
    }

    /// 优雅停止：关监听并等待线程真正退出，正常退出后才置 stopped。
    /// 超时返回 Err 且保留 join handle，可重试；已成功停止后重复调用幂等成功。
    pub fn stop(&self) -> Result<(), Error> {
        self.stop_within(SHUTDOWN_JOIN_TIMEOUT)
    }

    pub(crate) fn stop_within(&self, within: Duration) -> Result<(), Error> {
        let _ = self.shared.shutdown.send(true);
        let join = self.join.lock().unwrap().take();
        let Some(join) = join else {
            return Ok(());
        };
        let (result, retry) = finish_stop(join, &self.shared.shutdown, &self.shared.status, within);
        if let Some(join) = retry {
            *self.join.lock().unwrap() = Some(join);
        }
        result
    }
}

impl Drop for EngineInstance {
    fn drop(&mut self) {
        let _ = self.shared.shutdown.send(true);
        // 不阻塞 join：持有者析构不是停机命令的规范入口（那是 stop()）。
        let _ = self.join.lock().unwrap().take();
    }
}

impl std::fmt::Debug for EngineInstance {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("EngineInstance")
            .field("status", &self.status())
            .finish_non_exhaustive()
    }
}

fn set_state(shared: &Shared, state: EngineState, last_error: Option<String>) {
    let mut status = shared.status.lock().unwrap();
    status.state = state;
    status.last_error = last_error;
}

/// 等待线程退出；超时时把 join handle 原样交回调用方，绝不假装停止成功。
fn finish_stop(
    join: std::thread::JoinHandle<()>,
    shutdown: &watch::Sender<bool>,
    status: &Mutex<EngineStatus>,
    within: Duration,
) -> (Result<(), Error>, Option<std::thread::JoinHandle<()>>) {
    let _ = shutdown.send(true);
    let start = std::time::Instant::now();
    while !join.is_finished() && start.elapsed() < within {
        std::thread::sleep(Duration::from_millis(2));
    }
    if !join.is_finished() {
        return (
            Err(Error::new(
                ErrorCode::InternalError,
                format!(
                    "engine stop timed out after {} ms; instance retained for retry",
                    within.as_millis()
                ),
            )),
            Some(join),
        );
    }
    let result = match join.join() {
        Ok(()) => {
            status.lock().unwrap().state = EngineState::Stopped;
            Ok(())
        }
        Err(_) => Err(Error::new(
            ErrorCode::InternalError,
            "engine thread panicked while stopping".to_string(),
        )),
    };
    (result, None)
}

fn run_thread(shared: Arc<Shared>) {
    let outcome = std::panic::catch_unwind(AssertUnwindSafe(|| {
        let runtime = match tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
        {
            Ok(runtime) => runtime,
            Err(e) => {
                set_state(
                    &shared,
                    EngineState::Failed {
                        reason: format!("cannot build runtime: {e}"),
                    },
                    Some(e.to_string()),
                );
                return;
            }
        };
        runtime.block_on(engine_main(shared.clone()));
    }));
    if outcome.is_err() {
        set_state(
            &shared,
            EngineState::Failed {
                reason: "engine thread panicked".to_string(),
            },
            Some("panic".to_string()),
        );
    }
}

async fn engine_main(shared: Arc<Shared>) {
    let listener = match TcpListener::bind((shared.bound.host, shared.bound.port)).await {
        Ok(listener) => listener,
        Err(error) if error.kind() == std::io::ErrorKind::AddrInUse => {
            set_state(
                &shared,
                EngineState::PortConflict {
                    port: shared.bound.port,
                },
                None,
            );
            return;
        }
        Err(error) => {
            set_state(
                &shared,
                EngineState::Failed {
                    reason: format!("bind failed: {error}"),
                },
                Some(error.to_string()),
            );
            return;
        }
    };
    let mut shutdown = shared.shutdown.subscribe();
    // 绑定即 running：v2 的"状态文件 TTL + 收敛窗口"整条链路不再存在。
    set_state(&shared, EngineState::Running, None);
    loop {
        tokio::select! {
            changed = shutdown.changed() => {
                if changed.is_err() || *shutdown.borrow() { break; }
            }
            accepted = listener.accept() => {
                match accepted {
                    Ok((socket, _peer)) => {
                        let per_shared = shared.clone();
                        // 任务级崩溃隔离：这个 spawn 里 panic 只死这一条连接。
                        tokio::spawn(async move {
                            let _ = handle_client(socket, per_shared).await;
                        });
                    }
                    Err(error) => {
                        // 持续 accept 错误（fd 耗尽等）：标记 unhealthy 并继续等；
                        // 重启决策属于管理面。
                        set_state(
                            &shared,
                            EngineState::Unhealthy {
                                reason: format!("accept: {error}"),
                            },
                            Some(error.to_string()),
                        );
                        tokio::time::sleep(Duration::from_millis(50)).await;
                    }
                }
            }
        }
    }
}

/// 一条客户端连接：头（逐字节读，绝不吞 CONNECT 后的 TLS 记录）→ 鉴权门 →
/// 分流 CONNECT 隧道 / absolute-URI 转发。
async fn handle_client(mut socket: TcpStream, shared: Arc<Shared>) -> Result<(), HttpError> {
    let cfg = shared.configs.load_full();
    let head =
        match tokio::time::timeout(HEAD_READ_TIMEOUT, http::read_head_exactly(&mut socket)).await {
            Err(_elapsed) => return Ok(()),
            Ok(Err(error)) => {
                let _ = write_status(&mut socket, error.status(), &error.reason()).await;
                drain_after_error(&mut socket).await;
                return Err(error);
            }
            Ok(Ok(None)) => return Ok(()),
            Ok(Ok(Some(head))) => head,
        };
    let method = head.method().unwrap_or("").to_ascii_uppercase();
    if cfg.auth_required() && !credentials_ok(&cfg, &head) {
        let _ = socket.write_all(auth::challenge()).await;
        return Ok(());
    }
    if method == "CONNECT" {
        connect_flow(socket, &head, &shared).await
    } else {
        absolute_flow(socket, head, &shared).await
    }
}

pub(crate) fn credentials_ok(cfg: &CompiledConfig, head: &Message) -> bool {
    let Some(value) = head.header("proxy-authorization") else {
        return false;
    };
    match auth::parse_basic(value) {
        Some((user, password)) => cfg.check_credentials(&user, &password),
        None => false,
    }
}

async fn connect_flow(socket: TcpStream, head: &Message, shared: &Shared) -> Result<(), HttpError> {
    let mut socket = socket;
    let authority = head.uri().unwrap_or("");
    let Some((host, port)) = http::split_authority(authority, 443) else {
        let _ = write_status(&mut socket, 400, "malformed CONNECT authority").await;
        return Ok(());
    };
    // MITM 白名单：名单非空且这个主机不在里面 → **不解密**，字节原样转给上游。
    // 名单为空是默认（全部解密），判断在快照上做，所以热更新立刻生效。
    let cfg = shared.configs.load_full();
    if !cfg.mitm_allowed(&host) {
        return tunnel_flow(&mut socket, shared, &cfg, head, &host, port).await;
    }

    // 每条 CONNECT 取一次当前 CA：重新签发后，正在跑的实例下一条连接就用新证书。
    // 服务器配置在回 200 之前就绪：准备失败还能如实回一个 5xx，而不是让客户端
    // 拿到"连接已建立"之后才发现没有证书可用。
    let acceptor = match tls::mitm_server_config(shared.ca.current()) {
        Ok(server) => TlsAcceptor::from(server),
        Err(error) => {
            let _ = write_status(&mut socket, 500, &error.message).await;
            return Ok(());
        }
    };
    socket
        .write_all(b"HTTP/1.1 200 Connection Established\r\n\r\n")
        .await?;
    let tls = match acceptor.accept(socket).await {
        Ok(tls) => tls,
        // 客户端不发 TLS：它可能只是探测端口。静默关闭，不报错给谁。
        Err(_) => return Ok(()),
    };
    let client_sni = {
        let (_, conn) = tls.get_ref();
        conn.server_name().map(str::to_string)
    };
    let mut io = BufReader::new(tls);
    loop {
        let cfg = shared.configs.load_full();
        let head = match tokio::time::timeout(HEAD_READ_TIMEOUT, http::read_head(&mut io)).await {
            Err(_) => return Ok(()),
            Ok(Err(error)) => {
                let _ = write_status(io.get_mut(), error.status(), &error.reason()).await;
                return Err(error);
            }
            Ok(Ok(None)) => return Ok(()),
            Ok(Ok(Some(head))) => head,
        };
        if head
            .method()
            .is_some_and(|method| method.eq_ignore_ascii_case("CONNECT"))
        {
            let _ = write_status(
                io.get_mut(),
                400,
                "CONNECT inside a TLS tunnel is not supported",
            )
            .await;
            return Ok(());
        }
        // Inner auth gate moved into the pipeline auth_check fixed position
        // (200 precedes inner 407; 407 emits LogRecord{407}+RequestEnd).
        // The entry gate in handle_client still intercepts credential-less
        // connections outside the pipeline.
        let origin = RequestOrigin {
            host: host.clone(),
            port,
            sni: client_sni.clone(),
            with_tls: true,
        };
        if serve_request(&mut io, shared, &cfg, head, &origin).await? {
            return Ok(());
        }
    }
}

/// 白名单外的 CONNECT：**不解密**，把客户端的字节原样转给上游（盲隧道）。
///
/// 与 MITM 路径的三处不同（都是"不解密"的直接后果）：
///
/// * **鉴权只能在 CONNECT 上判**：隧道里看不到 HTTP，所以要求这层请求自带
///   `Proxy-Authorization`；缺了或不对就 407，不放行（否则名单外的域名等于
///   绕过代理鉴权）。
/// * **没有 HTTP 语义**：不记请求轨迹、不抓包、不改写内容 —— 这些都需要解密后
///   的报文。隧道只保证"连得上、转得走"。
/// * **上游建连先于 200**：连不上就如实回 502，而不是让客户端拿到"已建立"
///   之后才发现对面是死的。
///
/// 白名单只管**解密**，不管**路由**：hosts 规则照旧改写连接目标。理由是同一条
/// CONNECT 在解密与不解密两种情形下连到不同的地方，用户无从预期；要不要解密
/// 是他显式选的，连到哪不该跟着变。名单外的目标被改写后，TLS 由客户端自己与
/// 那个目标谈 —— 证书不匹配会由客户端报错。
async fn tunnel_flow(
    socket: &mut TcpStream,
    shared: &Shared,
    cfg: &config::CompiledConfig,
    head: &Message,
    host: &str,
    port: u16,
) -> Result<(), HttpError> {
    if cfg.auth_required() && !credentials_ok(cfg, head) {
        let _ = socket.write_all(auth::challenge()).await;
        return Ok(());
    }

    // 二级代理同样适用：隧道走它，CONNECT 由 connect_via_chained_proxy 建。
    // 播种与管道共用 seed_target；盲隧道仍自调 hosts::apply，Err 仍 write_status
    // 502 返回（盲隧道无管线、无 Fault，口径与管道分开）。
    let mut target = crate::pipeline::seed_target(cfg, host, port);
    if let Err(reason) = hosts::apply(&cfg.rules, &mut target) {
        let _ = write_status(socket, 502, &reason).await;
        return Ok(());
    }

    // with_tls = false：这里要的是**裸字节管道**，TLS 由客户端与目标自己谈。
    // 盲隧道明传 Verify：with_tls=false 时本参数不参与选档，明传杜绝静默降级。
    let upstream = match connect_upstream(shared, &target, TlsPolicy::Verify, false).await {
        Ok(upstream) => upstream,
        Err(reason) => {
            let _ = write_status(socket, 502, &reason).await;
            return Ok(());
        }
    };
    socket
        .write_all(b"HTTP/1.1 200 Connection Established\r\n\r\n")
        .await?;

    match upstream {
        Upstream::Plain(mut tcp) => {
            let _ = tokio::io::copy_bidirectional(socket, &mut tcp).await;
        }
        // with_tls = false 不会产出 TLS 上游；真出现了说明调用点写错了，
        // 这里不静默吞掉，直接按连接错误收场。
        Upstream::Tls(_) => {
            let _ = write_status(socket, 502, "tunnel expected a plain upstream").await;
        }
    }
    Ok(())
}

async fn absolute_flow(
    socket: TcpStream,
    first: Message,
    shared: &Shared,
) -> Result<(), HttpError> {
    let mut io = BufReader::new(socket);
    let mut head = Some(first);
    loop {
        let cfg = shared.configs.load_full();
        let message = match head.take() {
            Some(message) => message,
            None => match tokio::time::timeout(HEAD_READ_TIMEOUT, http::read_head(&mut io)).await {
                Err(_) => return Ok(()),
                Ok(Err(error)) => {
                    let _ = write_status(io.get_mut(), error.status(), &error.reason()).await;
                    drain_after_error(io.get_mut()).await;
                    return Err(error);
                }
                Ok(Ok(None)) => return Ok(()),
                Ok(Ok(Some(head))) => head,
            },
        };
        let method = message.method().unwrap_or("GET").to_ascii_uppercase();
        if method == "CONNECT" {
            let _ = write_status(io.get_mut(), 405, "use a plain TCP connection for CONNECT").await;
            return Ok(());
        }
        let Some((host, port, _path)) = message.uri().and_then(http::parse_absolute_http_uri)
        else {
            let _ = write_status(
                io.get_mut(),
                400,
                "forwarded request needs an absolute http:// URI",
            )
            .await;
            return Ok(());
        };
        // absolute-URI 形态：authority 取 URI 本身，Host 头只透传不改写。
        let origin = RequestOrigin {
            host,
            port,
            sni: None,
            with_tls: false,
        };
        if serve_request(&mut io, shared, &cfg, message, &origin).await? {
            return Ok(());
        }
    }
}

/// 请求的来源形态：CONNECT 隧道（tls）或 absolute-URI（明文）。
pub(crate) struct RequestOrigin {
    pub(crate) host: String,
    pub(crate) port: u16,
    pub(crate) sni: Option<String>,
    pub(crate) with_tls: bool,
}

/// serve_request thin wrapper: fixed positions and step order live in pipeline::run_request.
/// Returns true = this connection ends here. Call sites unchanged.
async fn serve_request<W: AsyncRead + AsyncWrite + Unpin>(
    io: &mut BufReader<W>,
    shared: &Shared,
    cfg: &Arc<CompiledConfig>,
    head: Message,
    origin: &RequestOrigin,
) -> Result<bool, HttpError> {
    Ok(crate::pipeline::run_request(io, shared, cfg.clone(), head, origin).await)
}

pub(crate) fn unix_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or_default()
}

/// 按描述符建上游：地址（hosts 规则修订后的终值）+ TLS（依策略）。
///
/// with_tls 由流量形态决定：CONNECT 隧道内必然 TLS；absolute-URI 是 http
/// scheme 的明文代理语义。校验档位由传入的 tls_policy（已拆槽）决定。
/// 配置了二级代理（chained_proxy）时：先 TCP 连代理；TLS 目标在其上发
/// `CONNECT <authority>` 建隧道（内层 TLS 与直连逐字节一致，insecure_hosts
/// 语义不变）；明文 http 直接把这条代理连接交给 exchange（absolute-URI）。
pub(crate) async fn connect_upstream(
    shared: &Shared,
    target: &ConnectTarget,
    tls_policy: TlsPolicy,
    with_tls: bool,
) -> Result<Upstream, String> {
    let tcp = match &target.chained_proxy {
        Some(proxy) => connect_via_chained_proxy(proxy, target, with_tls).await?,
        None => match tokio::time::timeout(UPSTREAM_CONNECT_TIMEOUT, async {
            match target.resolved_addr {
                Some(addr) => TcpStream::connect(addr).await,
                None => TcpStream::connect((target.host.as_str(), target.port)).await,
            }
        })
        .await
        {
            Err(_) => return Err(format!("upstream connect timed out: {}", target.authority)),
            Ok(Ok(tcp)) => tcp,
            Ok(Err(error)) => return Err(format!("upstream connect failed: {error}")),
        },
    };
    if !with_tls {
        return Ok(Upstream::Plain(tcp));
    }
    let config = match tls_policy {
        TlsPolicy::Verify => &shared.strict,
        TlsPolicy::Insecure => &shared.permissive,
    };
    let server_name = match server_name_for(target) {
        Ok(name) => name,
        Err(text) => return Err(text),
    };
    let connector = TlsConnector::from(Arc::clone(config));
    match tokio::time::timeout(
        UPSTREAM_HANDSHAKE_TIMEOUT,
        connector.connect(server_name, tcp),
    )
    .await
    {
        Err(_) => Err(format!(
            "upstream TLS handshake timed out: {}",
            target.authority
        )),
        Ok(Ok(tls_stream)) => Ok(Upstream::Tls(Box::new(tls_stream))),
        Ok(Err(error)) => {
            let mut message = format!("upstream TLS handshake failed: {error}");
            let text = error.to_string().to_ascii_lowercase();
            if text.contains("certificate") || text.contains("cert") {
                message.push_str(&format!(
                    " | if {} must be served with an unverifiable certificate, add it to insecure_hosts",
                    target.sni.as_deref().unwrap_or(&target.host)
                ));
            }
            Err(message)
        }
    }
}

/// 经二级代理建连：TCP 连代理 →（TLS 目标）CONNECT 隧道。隧道内的字节流返回
/// 给调用方做内层 rustls 握手；明文 http 直接返回这条代理连接。
/// TCP 连接与 CONNECT 往返共用 [`UPSTREAM_CONNECT_TIMEOUT`] 一个预算。
async fn connect_via_chained_proxy(
    proxy: &ProxySpec,
    target: &ConnectTarget,
    with_tls: bool,
) -> Result<TcpStream, String> {
    let described = format!("upstream proxy {}:{}", proxy.host, proxy.port);
    let mut tcp = match tokio::time::timeout(
        UPSTREAM_CONNECT_TIMEOUT,
        TcpStream::connect((proxy.host.as_str(), proxy.port)),
    )
    .await
    {
        Err(_) => return Err(format!("{described} connect timed out")),
        Ok(Ok(tcp)) => tcp,
        Ok(Err(error)) => return Err(format!("{described} connect failed: {error}")),
    };
    if !with_tls {
        return Ok(tcp);
    }

    // CONNECT 目标 = 插件链修订后的终址：规则改写过 resolved_addr 就连改写后的
    // 地址（含义：改写出的内网地址必须经该代理可达，否则是配置错误）。
    let connect_authority = match target.resolved_addr {
        Some(addr) => addr.to_string(),
        None => format!("{}:{}", target.host, target.port),
    };
    let mut request =
        format!("CONNECT {connect_authority} HTTP/1.1\r\nHost: {connect_authority}\r\n");
    if let Some(auth) = &proxy.auth {
        request.push_str(&format!(
            "Proxy-Authorization: Basic {}\r\n",
            auth::basic_credentials(&auth.user, &auth.password)
        ));
    }
    request.push_str("\r\n");
    match tokio::time::timeout(UPSTREAM_CONNECT_TIMEOUT, tcp.write_all(request.as_bytes())).await {
        Err(_) => return Err(format!("{described} CONNECT write timed out")),
        Ok(Err(error)) => return Err(format!("{described} CONNECT write failed: {error}")),
        Ok(Ok(())) => {}
    }
    let mut reader = BufReader::new(tcp);
    let response =
        match tokio::time::timeout(UPSTREAM_CONNECT_TIMEOUT, http::read_head(&mut reader)).await {
            // 三层 Result：外层超时 → read_head 的 io 错误 → None（连接关闭）。
            Err(_) => return Err(format!("{described} CONNECT response timed out")),
            Ok(Err(error)) => {
                return Err(format!("{described} CONNECT response: {}", error.reason()));
            }
            Ok(Ok(None)) => return Err(format!("{described} closed without a CONNECT response")),
            Ok(Ok(Some(response))) => response,
        };
    let status = response.status().unwrap_or(0);
    if !(200..300).contains(&status) {
        return Err(format!(
            "{described} refused CONNECT with {status}; check its credentials or allow-list"
        ));
    }
    Ok(reader.into_inner())
}

fn server_name_for(
    target: &ConnectTarget,
) -> Result<rustls::pki_types::ServerName<'static>, String> {
    let host = target.sni.as_deref().unwrap_or(&target.host);
    if let Some(ip) = parse_ip_literal(host) {
        return Ok(rustls::pki_types::ServerName::IpAddress(ip.into()));
    }
    rustls::pki_types::ServerName::try_from(host.to_string())
        .map_err(|_| format!("host {host:?} is not a legal TLS server name"))
}

pub(crate) enum Exchange {
    /// 101：透传已结束这条上游连接上的一切事务。
    Tunneled,
    /// 响应已写回；保留有界预览与真实字节数供抓包 / 日志使用。
    Forwarded(ForwardedResponse),
}

pub(crate) struct ForwardedResponse {
    pub(crate) status: u16,
    pub(crate) headers: Vec<(String, String)>,
    pub(crate) body: http::ForwardedBody,
}

pub(crate) struct ExchangeRequest<'a> {
    pub(crate) head: &'a Message,
    pub(crate) method: &'a str,
    pub(crate) path: &'a str,
    pub(crate) request_body: &'a [u8],
    /// 明文 http 经带鉴权的二级代理时注入的出向凭据。
    pub(crate) chained_auth: Option<&'a ProxyAuth>,
    pub(crate) limits: http::ResponseLimits,
}

/// 一问一答的转发内核（外层 serve_request 负责门禁与终局记录）。
pub(crate) async fn exchange<W: AsyncRead + AsyncWrite + Unpin>(
    io: &mut BufReader<W>,
    mut upstream: Upstream,
    request: ExchangeRequest<'_>,
) -> Result<Exchange, String> {
    let ExchangeRequest {
        head,
        method,
        path,
        request_body,
        chained_auth,
        limits,
    } = request;
    let first = format!("{method} {path} HTTP/1.1");
    let mut headers = http::forward_request_headers(head);
    if let Some(auth) = chained_auth {
        headers.push((
            "proxy-authorization".to_string(),
            format!(
                "Basic {}",
                auth::basic_credentials(&auth.user, &auth.password)
            ),
        ));
    }
    if !head.is_upgrade_request() {
        headers.push(("connection".to_string(), "close".to_string()));
    }
    http::write_message(&mut upstream, &first, &headers, request_body, true)
        .await
        .map_err(|e| format!("upstream write failed: {}", e.reason()))?;

    let mut reader = BufReader::new(&mut upstream);
    let response = match http::read_response_head(&mut reader, limits.timeouts.head).await {
        Err(error) => return Err(format!("upstream response head: {}", error.reason())),
        Ok(None) => return Err("upstream closed without a response".to_string()),
        Ok(Some(response)) => response,
    };
    let status = response.status().unwrap_or(505);

    if status == 101 && head.is_upgrade_request() {
        // 先冲掉客户端读侧已缓冲的 WS 帧，写出 101，再裸字节互抄。
        let pending = io.buffer().to_vec();
        if !pending.is_empty() {
            let _ = upstream.write_all(&pending).await;
        }
        let headers = http::forward_response_headers(&response);
        http::write_message(io.get_mut(), &response.first, &headers, &[], false)
            .await
            .map_err(|e| format!("client write failed: {}", e.reason()))?;
        let client = io.get_mut();
        let _ = tokio::io::copy_bidirectional(client, &mut upstream).await;
        return Ok(Exchange::Tunneled);
    }
    let body = http::forward_response(&mut reader, io.get_mut(), method, status, &response, limits)
        .await
        .map_err(|error| format!("response forwarding failed: {}", error.reason()))?;
    Ok(Exchange::Forwarded(ForwardedResponse {
        status,
        headers: http::forward_response_headers(&response),
        body,
    }))
}

/// 错误响应写完后的连接收尾：对端可能还在送未读字节（超限请求头、被拒的
/// 请求体），直接 drop 套接字在 Windows 上会以 RST 结束，可能把刚写出的
/// 错误响应冲掉（客户端只看到连接被重置）。先半关写端发 FIN，再限时吸干
/// 对端剩余字节，让 FIN 正常收尾。
async fn drain_after_error<S: AsyncRead + AsyncWrite + Unpin>(socket: &mut S) {
    let _ = socket.shutdown().await;
    let mut buf = [0u8; 4096];
    let deadline = tokio::time::Instant::now() + std::time::Duration::from_millis(1000);
    loop {
        let remaining = deadline.saturating_duration_since(tokio::time::Instant::now());
        if remaining.is_zero() {
            break;
        }
        match tokio::time::timeout(remaining, socket.read(&mut buf)).await {
            Ok(Ok(0)) | Ok(Err(_)) | Err(_) => break,
            Ok(Ok(_)) => {}
        }
    }
}

/// 我们自产的错误响应。
pub(crate) async fn write_status<W: AsyncWriteExt + Unpin>(
    writer: &mut W,
    status: u16,
    reason: &str,
) -> Result<(), HttpError> {
    // 正文回声状态行：拿到的响应体自带"502 Bad Gateway: ..."—— 与 v2 的失败页
    // 同款可辨识（live 判据依赖它），也方便人从任何一层日志直接读出发生了什么。
    let body = format!("{status} {}: {reason}\n", reason_for_status(status));
    let head = format!(
        "HTTP/1.1 {status} {text}\r\nContent-Type: text/plain; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        body.len(),
        text = reason_for_status(status),
    );
    writer
        .write_all(head.as_bytes())
        .await
        .map_err(|e| HttpError::Io(e.to_string()))?;
    writer
        .write_all(body.as_bytes())
        .await
        .map_err(|e| HttpError::Io(e.to_string()))?;
    writer
        .flush()
        .await
        .map_err(|e| HttpError::Io(e.to_string()))
}

pub(crate) fn reason_for_status(status: u16) -> &'static str {
    match status {
        101 => "Switching Protocols",
        400 => "Bad Request",
        405 => "Method Not Allowed",
        407 => "Proxy Authentication Required",
        408 => "Request Timeout",
        413 => "Payload Too Large",
        431 => "Request Header Fields Too Large",
        502 => "Bad Gateway",
        505 => "HTTP Version Not Supported",
        _ => "Error",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ca::{CaStore, SharedCa};
    use crate::config::EngineConfig;
    use crate::http::{self, Framing};
    use crate::trajectory::TrajectoryRecorder;
    use envboard_protocol::RecordBody;
    use std::net::{IpAddr, Ipv4Addr};
    use tokio::io::{AsyncWriteExt, BufReader};
    use tokio::net::{TcpListener, TcpStream};

    /// 大响应只进有界预览，但记录 / 轨迹保留真实总字节数。
    #[tokio::test]
    async fn streamed_response_capture_is_previewed_and_marked() {
        let size = crate::capture::CAPTURE_BODY_LIMIT + 1024;
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let origin_port = listener.local_addr().unwrap().port();
        tokio::spawn(async move {
            let Ok((mut socket, _)) = listener.accept().await else {
                return;
            };
            let mut reader = BufReader::new(&mut socket);
            let _ = http::read_head(&mut reader).await;
            let payload = vec![b'a'; size];
            let _ = socket
                .write_all(format!("HTTP/1.1 200 OK\r\nContent-Length: {size}\r\n\r\n").as_bytes())
                .await;
            let _ = socket.write_all(&payload).await;
        });

        let proxy_listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let proxy_port = proxy_listener.local_addr().unwrap().port();
        drop(proxy_listener);
        let dir = std::env::temp_dir().join(format!("envboard-preview-{}", std::process::id()));
        let (ca, _) = SharedCa::load_or_create(&dir).unwrap();
        let recorder = Arc::new(TrajectoryRecorder::start(Arc::new(crate::NullLineWriter)));
        let config = EngineConfig {
            listen: crate::proxy::Listen::new(IpAddr::V4(Ipv4Addr::LOCALHOST), proxy_port),
            rules_text: Some("127.0.0.1 capture.test".to_string()),
            max_buffered_body: Some(1024),
            capture: true,
            ..EngineConfig::default()
        };
        let engine = EngineInstance::start(
            config,
            CaStore::new(ca),
            recorder,
            Arc::new(crate::NullLineWriter),
            7,
        )
        .unwrap();

        let mut socket = TcpStream::connect(("127.0.0.1", proxy_port)).await.unwrap();
        socket
            .write_all(
                format!(
                    "GET http://capture.test:{origin_port}/big HTTP/1.1\r\nHost: capture.test\r\nConnection: close\r\n\r\n"
                )
                .as_bytes(),
            )
            .await
            .unwrap();
        let mut reader = BufReader::new(&mut socket);
        let response = http::read_head(&mut reader).await.unwrap().unwrap();
        assert_eq!(response.status(), Some(200));
        let body = http::read_body(
            &mut reader,
            Framing::Length(size as u64),
            http::MAX_BODY_BYTES,
        )
        .await
        .unwrap();
        assert_eq!(body.len(), size, "client must receive the complete body");

        let record = loop {
            let shared = engine.shared_handle();
            if let Some(record) = shared.capture.get(1) {
                break record;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        };
        let body = record.response.as_ref().unwrap().body.as_ref().unwrap();
        assert_eq!(body.size(), size as u64, "真实总长度不能被预览长度替代");
        assert!(body.text().unwrap().contains("[truncated:"));
        assert!(matches!(body, RecordBody::Present { .. }));
        assert!(body.text().unwrap().len() < size, "抓包正文必须有界");
        engine.stop().unwrap();
        std::fs::remove_dir_all(&dir).ok();
    }
}
