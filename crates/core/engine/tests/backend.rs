//! EngineBackend（ProxyEngine 真实现）的实机验收：簿记、内存报告、
//! 热更回执、有界日志总线 —— 全部经 trait 面走，与未来 manager 的用法同形。

use std::net::{IpAddr, Ipv4Addr};
use std::sync::{Arc, Condvar, Mutex};
use std::time::Duration;

use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};

use envboard_engine::EngineBackend;
use envboard_engine::ca::{CaStore, SharedCa};
use envboard_engine::{EngineSpec, InstanceState, LineWriter, Listen, ProxyEngine, sha256};

#[derive(Debug, Default)]
struct Capture(Mutex<Vec<String>>);

impl LineWriter for Capture {
    fn write_line(&self, line: &str) {
        self.0.lock().unwrap().push(line.to_string());
    }
}

/// 闸门写者：release 前每行阻塞泵线程（队列必然积满 → 丢弃计数真实增长），
/// release 后恢复快写。比"每行 sleep"更确定：不依赖时序配速。
#[derive(Debug)]
struct GatedWriter {
    state: Mutex<(bool, Vec<String>)>,
    cv: Condvar,
}

impl GatedWriter {
    fn new() -> Self {
        GatedWriter {
            state: Mutex::new((false, Vec::new())),
            cv: Condvar::new(),
        }
    }
    fn release(&self) {
        let mut state = self.state.lock().unwrap();
        state.0 = true;
        self.cv.notify_all();
    }
    fn lines(&self) -> Vec<String> {
        self.state.lock().unwrap().1.clone()
    }
}

impl LineWriter for GatedWriter {
    fn write_line(&self, line: &str) {
        let mut state = self.state.lock().unwrap();
        while !state.0 {
            state = self.cv.wait(state).unwrap();
        }
        state.1.push(line.to_string());
    }
}

fn seq_of(line: &str) -> u64 {
    let key = "\"seq\":";
    let start = line.find(key).expect("envelope seq") + key.len();
    let digits: String = line[start..]
        .chars()
        .take_while(|c| c.is_ascii_digit())
        .collect();
    digits.parse().expect("seq digits")
}

fn spec(port: u16, rules: Option<&str>) -> EngineSpec {
    EngineSpec {
        listen: Listen::new(IpAddr::V4(Ipv4Addr::LOCALHOST), port),
        insecure_hosts: Vec::new(),
        mitm_hosts: Vec::new(),
        proxy_user: None,
        proxy_password: None,
        upstream: None,
        rules_text: rules.map(str::to_string),
        rules_source: None,
        log: None,
        trajectory: None,
        capture: false,
        capture_budget: 0,
        capabilities: Vec::new(),
    }
}

async fn free_port() -> u16 {
    TcpListener::bind("127.0.0.1:0")
        .await
        .unwrap()
        .local_addr()
        .unwrap()
        .port()
}

async fn origin() -> u16 {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    tokio::spawn(async move {
        loop {
            let Ok((mut tcp, _)) = listener.accept().await else {
                return;
            };
            tokio::spawn(async move {
                let mut buf = Vec::new();
                let mut byte = [0u8; 1];
                loop {
                    match tcp.read(&mut byte).await {
                        Ok(0) | Err(_) => break,
                        Ok(_) => {
                            buf.push(byte[0]);
                            if buf.ends_with(b"\r\n\r\n") {
                                break;
                            }
                        }
                    }
                }
                let body = b"backend-origin\n";
                let _ = tcp
                    .write_all(
                        format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\n\r\n", body.len())
                            .as_bytes(),
                    )
                    .await;
                let _ = tcp.write_all(body).await;
            });
        }
    });
    port
}

/// 经代理发一发 absolute-URI GET 并收全响应（Connection: close）。
async fn get_via_proxy(proxy_port: u16, host: &str, origin_port: u16, path: &str) -> String {
    let mut socket = TcpStream::connect(("127.0.0.1", proxy_port)).await.unwrap();
    socket
        .write_all(
            format!("GET http://{host}:{origin_port}{path} HTTP/1.1\r\nHost: {host}\r\nConnection: close\r\n\r\n")
                .as_bytes(),
        )
        .await
        .unwrap();
    let mut raw = Vec::new();
    let _ = tokio::time::timeout(Duration::from_secs(10), socket.read_to_end(&mut raw)).await;
    String::from_utf8_lossy(&raw).into_owned()
}

async fn settle(engine: &EngineBackend, handle: &envboard_engine::EngineHandle) -> InstanceState {
    for _ in 0..200 {
        let report = engine.report(handle);
        if !matches!(report.state, InstanceState::Starting) {
            return report.state;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    engine.report(handle).state
}

/// 启动并等到 Running，返回句柄与实际端口。free_port 是 TOCTOU：端口释放后
/// 可能被并行外连临时占用而报 PortConflict（装配竞态，非产品错误）——
/// 每次尝试覆写新鲜端口、有限重试；其余状态仍响亮失败。
async fn start_running(
    engine: &EngineBackend,
    env: &str,
    template: EngineSpec,
) -> (envboard_engine::EngineHandle, u16) {
    for attempt in 0..10 {
        let port = free_port().await;
        let mut spec = template.clone();
        spec.listen = Listen::new(IpAddr::V4(Ipv4Addr::LOCALHOST), port);
        let handle = engine.start(env.to_string(), spec).await.unwrap();
        let state = settle(engine, &handle).await;
        if state == InstanceState::Running {
            return (handle, port);
        }
        assert!(
            matches!(state, InstanceState::PortConflict { .. }),
            "engine must reach running: {state:?} (attempt {attempt})"
        );
        engine.stop(&handle).await.ok();
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    unreachable!("running returns above; exhausting retries asserts")
}

#[tokio::test]
async fn backend_lifecycle_through_the_trait_face() {
    let dir = std::env::temp_dir().join(format!("envboard-m4-backend-{}", std::process::id()));
    let (ca, _) = SharedCa::load_or_create(&dir).unwrap();
    let engine = Arc::new(EngineBackend::new(CaStore::new(ca)));
    let capture = Arc::new(Capture::default());
    let origin_port = origin().await;

    let mut starting = spec(0, Some("127.0.0.1 svc.test"));
    starting.log = Some(capture.clone());
    let (handle, proxy_port) = start_running(&engine, "beta", starting).await;

    // 真实转发：absolute-URI GET 走完整管线。
    let mut socket = TcpStream::connect(("127.0.0.1", proxy_port)).await.unwrap();
    socket
        .write_all(
            format!("GET http://svc.test:{origin_port}/x HTTP/1.1\r\nHost: svc.test\r\nConnection: close\r\n\r\n")
                .as_bytes(),
        )
        .await
        .unwrap();
    let mut raw = Vec::new();
    let _ = tokio::time::timeout(Duration::from_secs(10), socket.read_to_end(&mut raw)).await;
    assert!(
        String::from_utf8_lossy(&raw).contains("backend-origin"),
        "traffic through backend: {:?}",
        String::from_utf8_lossy(&raw)
    );

    // 日志经总线落地（终局行由引擎请求终点写）。
    for _ in 0..50 {
        if !capture.0.lock().unwrap().is_empty() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    let lines = capture.0.lock().unwrap().clone();
    assert!(
        lines
            .iter()
            .any(|l| l.contains("-> 200") && l.contains("svc.test")),
        "bus lines: {lines:?}"
    );
    assert_eq!(engine.report(&handle).log_drops, 0);

    // 热更：hash 由 spec 的哈希（core-api 定义），回执一致、epoch+1。
    let report_before = engine.report(&handle);
    // 保留 svc.test 映射（热更后还要用它发一发验证日志；other.test 只为改 hash）。
    let next = spec(proxy_port, Some("127.0.0.1 svc.test\n10.9.8.7 other.test"));
    let hash = engine.apply(&handle, next.clone()).unwrap();
    assert_eq!(hash, sha256::hex(next.hashable_json().as_bytes()));
    let report_after = engine.report(&handle);
    assert_eq!(report_after.config_hash, hash);
    assert_eq!(report_after.epoch, report_before.epoch + 1);

    // 回归（P-1 缺陷 1）：热更后必须仍能写请求日志。旧实现里 apply 把
    // log_writer 落成 Null，此后每条请求日志静默全丢而 log_drops 仍报 0。
    // apply 的 spec.log 为 None（spec 助手默认），正是当时的触发形态。
    let raw = get_via_proxy(proxy_port, "svc.test", origin_port, "/y").await;
    assert!(
        raw.contains("backend-origin"),
        "traffic after hot update: {raw:?}"
    );
    for _ in 0..50 {
        let lines = capture.0.lock().unwrap().clone();
        let hits = lines
            .iter()
            .filter(|l| l.contains("-> 200") && l.contains("svc.test"))
            .count();
        if hits >= 2 {
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    let lines = capture.0.lock().unwrap().clone();
    let hits = lines
        .iter()
        .filter(|l| l.contains("-> 200") && l.contains("svc.test"))
        .count();
    assert!(
        hits >= 2,
        "post-hot-update bus lines must still land (before+after): {lines:?}"
    );

    // stop 幂等面：移除后报告 stopped；重复 stop 报 NotFound。
    engine.stop(&handle).await.unwrap();
    assert_eq!(engine.report(&handle).state, InstanceState::Stopped);
    let error = engine.stop(&handle).await.unwrap_err();
    assert_eq!(error.code, envboard_engine::ErrorCode::NotFound);
    std::fs::remove_dir_all(&dir).ok();
}

#[tokio::test]
async fn double_register_conflicts_without_touching_the_first() {
    let dir = std::env::temp_dir().join(format!("envboard-m4-conf-{}", std::process::id()));
    let (ca, _) = SharedCa::load_or_create(&dir).unwrap();
    let engine = EngineBackend::new(CaStore::new(ca));
    let (handle, port) = start_running(&engine, "beta", spec(0, None)).await;
    let error = engine
        .start("beta".into(), spec(port, None))
        .await
        .expect_err("same env twice is a registration conflict");
    assert_eq!(error.code, envboard_engine::ErrorCode::Conflict);
    assert_eq!(engine.report(&handle).state, InstanceState::Running);
    engine.stop(&handle).await.unwrap();
    std::fs::remove_dir_all(&dir).ok();
}

/// 回归（P-1 缺陷 1 后半）：慢写者把有界日志队列（1024 行）撑满后，
/// log_drops 必须真实增长；热更（apply）后仍成立 —— 旧实现里热更后
/// 引擎根本不往泵投递，drops 恒 0（健康视图谎报「零丢弃」）。
/// 闸门写者让泵线程卡在首行，投递速率与消费速率之争被消除，结果确定。
#[tokio::test]
async fn log_drops_are_real_and_survive_hot_update() {
    let dir = std::env::temp_dir().join(format!("envboard-m4-logdrops-{}", std::process::id()));
    let (ca, _) = SharedCa::load_or_create(&dir).unwrap();
    let engine = Arc::new(EngineBackend::new(CaStore::new(ca)));
    let gated = Arc::new(GatedWriter::new());
    let origin_port = origin().await;

    let mut starting = spec(0, Some("127.0.0.1 svc.test"));
    starting.log = Some(gated.clone());
    let (handle, proxy_port) = start_running(&engine, "logdrops", starting).await;

    // 每请求一行日志；1200 发 > 队列 1024，闸门未开时后段必丢。
    // 期间请求仍成功返回：数据面不阻塞在写日志上。
    let mut last = String::new();
    for _ in 0..1200 {
        last = get_via_proxy(proxy_port, "svc.test", origin_port, "/x").await;
    }
    assert!(last.contains("backend-origin"), "traffic: {last:?}");
    for _ in 0..100 {
        if engine.report(&handle).log_drops > 0 {
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    let drops_before = engine.report(&handle).log_drops;
    assert!(drops_before > 0, "full queue must drop and count");

    // 热更（apply 的 spec.log=None）：仍往同一泵投递，丢弃继续增长。
    let next = spec(proxy_port, Some("127.0.0.1 svc.test"));
    engine.apply(&handle, next).unwrap();
    for _ in 0..30 {
        let raw = get_via_proxy(proxy_port, "svc.test", origin_port, "/x").await;
        assert!(raw.contains("backend-origin"), "traffic: {raw:?}");
    }
    for _ in 0..100 {
        if engine.report(&handle).log_drops > drops_before {
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert!(
        engine.report(&handle).log_drops > drops_before,
        "after hot update the pump must still receive (and here drop) lines"
    );

    // 开闸后队列可排空、日志行真实落到写者。
    gated.release();
    for _ in 0..100 {
        if !gated.lines().is_empty() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert!(!gated.lines().is_empty(), "lines must land after release");
    engine.stop(&handle).await.unwrap();
    std::fs::remove_dir_all(&dir).ok();
}

/// 回归（P-1 缺陷 2）：轨迹经有界泵投递 —— 慢写者下 trajectory_drops
/// 真实增长（旧实现 recorder 直连裸写者，泵恒 0）；stop→start 同 env
/// 后泵与 recorder 不换（未发新请求时 drops 不回零、seq 不重置）。
#[tokio::test]
async fn trajectory_drops_grow_and_pump_survives_restart() {
    let dir = std::env::temp_dir().join(format!("envboard-m4-trajdrops-{}", std::process::id()));
    let (ca, _) = SharedCa::load_or_create(&dir).unwrap();
    let engine = Arc::new(EngineBackend::new(CaStore::new(ca)));
    let gated = Arc::new(GatedWriter::new());
    let origin_port = origin().await;

    let mut starting = spec(0, Some("127.0.0.1 svc.test"));
    starting.trajectory = Some(gated.clone());
    let (handle, proxy_port) = start_running(&engine, "traj", starting.clone()).await;

    // 每请求 5 条轨迹行；300 发 = 1500 行投递 > 队列 1024，必丢。
    let mut last = String::new();
    for _ in 0..300 {
        last = get_via_proxy(proxy_port, "svc.test", origin_port, "/x").await;
    }
    assert!(last.contains("backend-origin"), "traffic: {last:?}");
    for _ in 0..100 {
        if engine.report(&handle).trajectory_drops > 0 {
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert!(
        engine.report(&handle).trajectory_drops > 0,
        "trajectory pump must really drop under a gated writer"
    );

    // 开闸排空，等行数稳定后记下泵累计丢弃与已落盘的最大 seq。
    gated.release();
    let mut stable = 0usize;
    let mut seen = 0usize;
    for _ in 0..100 {
        let n = gated.lines().len();
        if n == seen && n > 0 {
            stable += 1;
            if stable >= 3 {
                break;
            }
        } else {
            stable = 0;
            seen = n;
        }
        tokio::time::sleep(Duration::from_millis(30)).await;
    }
    let lines_before = gated.lines();
    assert!(
        !lines_before.is_empty(),
        "trajectory lines must land via pump"
    );
    let prev_max_seq = lines_before.iter().map(|l| seq_of(l)).max().unwrap();
    let drops_before = engine.report(&handle).trajectory_drops;
    assert!(drops_before > 0);

    // stop→start（同 env、同写者）：新 Entry 的报告在未发任何新请求时
    // 就必须报出旧泵的累计丢弃 —— 泵没换（换了就是新泵的 0）。
    engine.stop(&handle).await.unwrap();
    // 重启模板的 listen 由助手覆写为新鲜端口；轨迹写者仍是首次 start 的 gated。
    let (handle2, proxy_port2) = start_running(&engine, "traj", starting).await;
    assert_eq!(
        engine.report(&handle2).trajectory_drops,
        drops_before,
        "pump must survive stop/start (same recorder slot)"
    );

    // 重启后发一发：新轨迹行的 seq 必须续着旧的走（不重置到 1），
    // 证明 recorder 仍是同一个（直连旧泵/新建 recorder 都会断档）。
    let raw = get_via_proxy(proxy_port2, "svc.test", origin_port, "/z").await;
    assert!(raw.contains("backend-origin"), "traffic: {raw:?}");
    let mut new_max_seq = 0u64;
    for _ in 0..100 {
        let lines = gated.lines();
        new_max_seq = lines.iter().map(|l| seq_of(l)).max().unwrap_or(0);
        if new_max_seq > prev_max_seq {
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert!(
        new_max_seq > prev_max_seq,
        "seq must continue across restart: prev={prev_max_seq} now={new_max_seq}"
    );
    engine.stop(&handle2).await.unwrap();
    std::fs::remove_dir_all(&dir).ok();
}

/// 启动期语义（D7）：apply 传入的 trajectory 写者被忽略 —— 轨迹仍入
/// 首次 start 的写者。manager 每次 apply 都重下发同值，本测钉住「换值
/// 也不换」的契约面，防止日后误报为 bug 或误改成 apply 接管。
#[tokio::test]
async fn apply_keeps_start_time_trajectory_recorder() {
    let dir = std::env::temp_dir().join(format!("envboard-m4-trajapply-{}", std::process::id()));
    let (ca, _) = SharedCa::load_or_create(&dir).unwrap();
    let engine = Arc::new(EngineBackend::new(CaStore::new(ca)));
    let first_writer = Arc::new(Capture::default());
    let second_writer = Arc::new(Capture::default());
    let origin_port = origin().await;

    let mut starting = spec(0, Some("127.0.0.1 svc.test"));
    starting.trajectory = Some(first_writer.clone());
    let (handle, proxy_port) = start_running(&engine, "trajapply", starting).await;

    let mut next = spec(proxy_port, Some("127.0.0.1 svc.test"));
    next.trajectory = Some(second_writer.clone());
    engine.apply(&handle, next).unwrap();

    let raw = get_via_proxy(proxy_port, "svc.test", origin_port, "/x").await;
    assert!(raw.contains("backend-origin"), "traffic: {raw:?}");
    for _ in 0..100 {
        if !first_writer.0.lock().unwrap().is_empty() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert!(
        !first_writer.0.lock().unwrap().is_empty(),
        "trajectory must still go to the start-time writer after apply"
    );
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert!(
        second_writer.0.lock().unwrap().is_empty(),
        "apply-supplied trajectory writer must be ignored (startup-time field)"
    );
    engine.stop(&handle).await.unwrap();
    std::fs::remove_dir_all(&dir).ok();
}
