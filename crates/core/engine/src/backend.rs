//! ProxyEngine 的真实现：按环境持有引擎实例的簿记层。
//!
//! 这里只做三件事：句柄登记（start/stop）、热更转发（apply）、内存报告
//! （report）。没有进程监督、没有状态文件、没有试绑 —— 全部生命周期事实
//! 由 [EngineInstance] 的内存状态回答。日志出口经有界总线（logsink），
//! 丢弃计数随报告上抛。

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

use async_trait::async_trait;

use crate::{
    CoreInfo, EngineHandle, EngineReport, EngineSpec, Error, ErrorCode, InstanceState, LineWriter,
    ProxyEngine,
};

use crate::ca::CaStore;
use crate::config::EngineConfig;
use crate::engine::{EngineInstance, EngineState, SHUTDOWN_JOIN_TIMEOUT};
use crate::logsink::BoundedLinePump;
use crate::trajectory::TrajectoryRecorder;

/// config_hash 的唯一真相是 core-api 的 EngineSpec::hashable_json 摘要；
/// 引擎内部编译哈希只做自身幂等，绝不作为对外回执（禁止第二真相）。
fn receipt_of(spec: &EngineSpec) -> String {
    crate::sha256::hex(spec.hashable_json().as_bytes())
}

struct Entry {
    /// None = 被注入过 failed（引擎实例已停并已释放监听），墓碑留在表里，
    /// 报告如实说 failed —— 与真线程死亡后的可观察形态一致。
    engine: Option<EngineInstance>,
    pump: Arc<BoundedLinePump>,
    /// 最近一次成功装配的 spec 回执（start 与 apply 更新）。
    receipt: Mutex<String>,
    injected: Option<String>,
    /// stop 正在同步等待线程退出；这期间禁止第二次 stop 抢走实例。
    stopping: bool,
}

/// 轨迹记录器槽位：recorder 与泵**同寿命**（跨 stop/start 复用）。
/// 泵若 per-Entry 新建，recorder 会仍写旧泵、丢弃计数读新泵，双错。
struct RecorderSlot {
    recorder: Arc<TrajectoryRecorder>,
    session_id: u64,
    /// 与 recorder 同寿命；None = 不记轨迹。
    pump: Option<Arc<BoundedLinePump>>,
}

impl Entry {
    /// 取出活的引擎；被注入过 failed 的实例对此回答"不可操作"。
    fn live_engine(&self) -> Result<&EngineInstance, Error> {
        self.engine.as_ref().ok_or_else(|| {
            Error::new(
                ErrorCode::Conflict,
                "instance is in failed state; stop and start it again".to_string(),
            )
        })
    }
}

/// v3 引擎后端（进程内、多线程安全：簿记锁只保护 map，不跨 await 持有）。
pub struct EngineBackend {
    ca: CaStore,
    entries: Mutex<BTreeMap<String, Entry>>,
    /// start 串行化：最终 contains_key 检查与 insert 在同一临界区，且不会与
    /// 另一个正在装配的 start 交错。std 簿记锁本身不跨 await。
    starts: tokio::sync::Mutex<()>,
    /// 轨迹记录器与会话 id，**独立于 entries 的生命周期**：stop 移除 Entry 后
    /// 再 start，seq/request_id 仍要续着上一次的走（否则轨迹文件断档）。
    /// 锁序（B8）：entries → recorders 单向取锁，禁止反向（持 recorders 时不得取 entries）。
    recorders: Mutex<BTreeMap<String, RecorderSlot>>,
    /// 抓包入队通知（S3）。注册晚于实例启动时，下一次 start 才带上——如实，不追认。
    capture_notify: Mutex<Option<crate::capture::CaptureWatch>>,
    /// 扩展能力工厂注册表（宿主装配面注入；默认空表）。
    capability_registry: Arc<crate::pipeline::CapabilityRegistry>,
}

impl EngineBackend {
    pub fn new(ca: CaStore) -> Self {
        EngineBackend {
            ca,
            entries: Mutex::new(BTreeMap::new()),
            starts: tokio::sync::Mutex::new(()),
            recorders: Mutex::new(BTreeMap::new()),
            capture_notify: Mutex::new(None),
            capability_registry: Arc::new(crate::pipeline::CapabilityRegistry::new()),
        }
    }

    /// 注入扩展能力工厂注册表（构造链；组合根唯一调用点）。
    pub fn with_capability_registry(
        self,
        registry: Arc<crate::pipeline::CapabilityRegistry>,
    ) -> Self {
        EngineBackend {
            capability_registry: registry,
            ..self
        }
    }

    /// 停止实例，`within` 仅测试注入；超时保留 Entry，允许持原 handle 重试。
    pub(crate) async fn stop_within(
        &self,
        handle: &EngineHandle,
        within: std::time::Duration,
    ) -> Result<(), Error> {
        let engine = {
            let mut entries = self.entries.lock().unwrap();
            let entry = entries.get_mut(&handle.env).ok_or_else(|| {
                Error::new(
                    ErrorCode::NotFound,
                    format!("no engine registered for environment {:?}", handle.env),
                )
            })?;
            if entry.stopping {
                return Err(Error::new(
                    ErrorCode::Conflict,
                    format!(
                        "engine for environment {:?} is already stopping",
                        handle.env
                    ),
                ));
            }
            entry.stopping = true;
            entry.engine.take()
        };
        let (engine, result) = match engine {
            Some(engine) => {
                let result = engine.stop_within(within);
                (Some(engine), result)
            }
            None => (None, Ok(())),
        };
        if let Err(error) = result {
            // 失败即保留 Entry 与实例，Manager 可持原 handle 重试。
            if let Some(engine) = engine {
                let mut entries = self.entries.lock().unwrap();
                if let Some(entry) = entries.get_mut(&handle.env) {
                    entry.engine = Some(engine);
                    entry.stopping = false;
                }
            }
            return Err(error);
        }
        self.entries.lock().unwrap().remove(&handle.env);
        Ok(())
    }

    /// 轨迹丢弃数从 RecorderSlot 的泵读（与 recorder 同寿命、真实投递源）；
    /// 查不到槽位或泵为 None（不记轨迹）回 0。
    fn trajectory_drops(&self, env: &str) -> u64 {
        self.recorders
            .lock()
            .unwrap()
            .get(env)
            .and_then(|slot| slot.pump.as_ref())
            .map(|pump| pump.dropped())
            .unwrap_or(0)
    }

    /// 把后端级通知绑到一个环境上：引擎实例不知道自己是哪个环境（v2 纪律），
    /// 环境名在此刻闭包进去。
    fn notify_for(&self, env: &str) -> Option<crate::capture::CaptureNotify> {
        let hook = self.capture_notify.lock().unwrap().clone()?;
        let env = env.to_owned();
        Some(std::sync::Arc::new(move |request_id: u64| {
            hook(&env, request_id)
        }))
    }
}

fn spec_to_config(
    spec: &EngineSpec,
    capture_notify: Option<crate::capture::CaptureNotify>,
    registry: Arc<crate::pipeline::CapabilityRegistry>,
) -> EngineConfig {
    // 日志/轨迹写者不在此：log 是启动期实例级字段（Shared），trajectory
    // 泵随 RecorderSlot 同寿命；apply 经此函数换快照，永不接管写者。
    EngineConfig {
        listen: spec.listen,
        insecure_hosts: spec.insecure_hosts.clone(),
        mitm_hosts: spec.mitm_hosts.clone(),
        proxy_user: spec.proxy_user.clone(),
        proxy_password: spec.proxy_password.clone(),
        upstream: spec.upstream.clone(),
        rules_text: spec.rules_text.clone(),
        max_buffered_body: None,
        capture: spec.capture,
        capture_budget: spec.capture_budget,
        capture_notify,
        capability_registry: registry,
        capabilities: spec.capabilities.clone(),
        // 占位新 cache：start 先行新建并覆盖、apply 入口以 Shared 覆盖，
        // 本字段永不被当作复用源。
        capability_cache: crate::pipeline::new_capability_cache(),
    }
}

fn map_state(state: EngineState) -> InstanceState {
    match state {
        EngineState::Starting => InstanceState::Starting,
        EngineState::Running => InstanceState::Running,
        EngineState::Stopped => InstanceState::Stopped,
        EngineState::PortConflict { port } => InstanceState::PortConflict { port },
        EngineState::Unhealthy { reason } => InstanceState::Unhealthy { reason },
        EngineState::Failed { reason } => InstanceState::Failed { reason },
    }
}

#[async_trait]
impl ProxyEngine for EngineBackend {
    fn describe(&self) -> CoreInfo {
        CoreInfo {
            name: "envboard-engine".to_string(),
            version: env!("CARGO_PKG_VERSION").to_string(),
        }
    }

    async fn start(&self, env: String, spec: EngineSpec) -> Result<EngineHandle, Error> {
        let _start = self.starts.lock().await;
        if self.entries.lock().unwrap().contains_key(&env) {
            return Err(Error::new(
                ErrorCode::Conflict,
                format!("engine for environment {env:?} is already registered; stop it first"),
            ));
        }
        let sink: Arc<dyn LineWriter> = spec
            .log
            .clone()
            .unwrap_or_else(|| Arc::new(crate::NullLineWriter));
        let pump = BoundedLinePump::start(sink);
        // recorder、会话 id 与轨迹泵同寿命跨 stop/start 复用（轨迹 seq
        // 连续性 + drops 读数同源）；抓包会话则随本次实例全新开始。
        // 泵只在此首次建槽时创建：recorder 持泵的 BusWriter（try_send
        // 投递、不回传背压），而非裸写者直连数据面。
        let (recorder, session_id) = {
            let mut recorders = self.recorders.lock().unwrap();
            let slot = recorders.entry(env.clone()).or_insert_with(|| {
                let pump = spec.trajectory.clone().map(BoundedLinePump::start);
                let writer: Arc<dyn LineWriter> = match &pump {
                    Some(pump) => pump.writer(),
                    None => Arc::new(crate::NullLineWriter),
                };
                RecorderSlot {
                    recorder: Arc::new(TrajectoryRecorder::start(writer)),
                    session_id: 1,
                    pump,
                }
            });
            let session_id = slot.session_id;
            slot.session_id += 1;
            (slot.recorder.clone(), session_id)
        };
        let engine = EngineInstance::start(
            spec_to_config(
                &spec,
                self.notify_for(&env),
                self.capability_registry.clone(),
            ),
            self.ca.clone(),
            recorder,
            pump.writer(),
            session_id,
        )?;
        let handle = EngineHandle {
            env: env.clone(),
            listen: spec.listen,
        };
        let receipt = receipt_of(&spec);
        let mut entries = self.entries.lock().unwrap();
        if entries.contains_key(&env) {
            return Err(Error::new(
                ErrorCode::Conflict,
                format!("engine for environment {env:?} is already registered; stop it first"),
            ));
        }
        entries.insert(
            env,
            Entry {
                engine: Some(engine),
                pump,
                receipt: Mutex::new(receipt),
                injected: None,
                stopping: false,
            },
        );
        Ok(handle)
    }

    fn apply(&self, handle: &EngineHandle, spec: EngineSpec) -> Result<String, Error> {
        let guard = self.entries.lock().unwrap();
        let entry = guard.get(&handle.env).ok_or_else(|| {
            Error::new(
                ErrorCode::NotFound,
                format!("no engine registered for environment {:?}", handle.env),
            )
        })?;
        // apply 是同步语义（ArcSwap 换入即生效），锁内直接转发是安全的：
        // EngineInstance::apply_config 不持簿记锁、不做 I/O。
        let engine = entry.live_engine()?;
        // 热更新也要带上通知钩子：否则改一次规则就把「有新行」的提醒弄丢了。
        engine.apply_config(spec_to_config(
            &spec,
            self.notify_for(&handle.env),
            self.capability_registry.clone(),
        ))?;
        let receipt = receipt_of(&spec);
        *entry.receipt.lock().unwrap() = receipt.clone();
        Ok(receipt)
    }

    fn inject_failed(&self, env: &str, reason: &str) -> bool {
        let mut guard = self.entries.lock().unwrap();
        let Some(entry) = guard.get_mut(env) else {
            return false;
        };
        if let Some(engine) = entry.engine.take() {
            // 超时保留活实例与 join handle，不能把它误报成已停止的 failed。
            if engine.stop().is_err() {
                entry.engine = Some(engine);
            }
        }
        entry.injected = Some(format!("injected failure: {reason}"));
        true
    }

    fn capture_view(&self, env: &str, limit: usize) -> Option<crate::CaptureView> {
        let guard = self.entries.lock().unwrap();
        let engine = guard.get(env)?.engine.as_ref()?;
        let shared = engine.shared_handle();
        Some(crate::CaptureView {
            session: crate::SessionInfo {
                id: shared.capture.session_id(),
                started_at: shared.capture.started_at(),
                generation: shared.capture.generation(),
            },
            captured: shared.capture.captured(),
            dropped: shared.capture.dropped(),
            records: shared.capture.tail(limit),
        })
    }

    fn capture_delta(&self, env: &str, after: u64, limit: usize) -> Option<crate::CaptureDelta> {
        let guard = self.entries.lock().unwrap();
        let engine = guard.get(env)?.engine.as_ref()?;
        let shared = engine.shared_handle();
        Some(crate::CaptureDelta {
            session: crate::SessionInfo {
                id: shared.capture.session_id(),
                started_at: shared.capture.started_at(),
                generation: shared.capture.generation(),
            },
            captured: shared.capture.captured(),
            dropped: shared.capture.dropped(),
            oldest: shared.capture.oldest(),
            records: shared.capture.since(after, limit),
        })
    }

    fn capture_get(&self, env: &str, request_id: u64) -> Option<std::sync::Arc<crate::Record>> {
        let guard = self.entries.lock().unwrap();
        let engine = guard.get(env)?.engine.as_ref()?;
        engine.shared_handle().capture.get(request_id)
    }

    fn capture_rows(&self, env: &str, limit: usize) -> Option<crate::CaptureRows> {
        let guard = self.entries.lock().unwrap();
        let engine = guard.get(env)?.engine.as_ref()?;
        let shared = engine.shared_handle();
        Some(crate::CaptureRows {
            session: crate::SessionInfo {
                id: shared.capture.session_id(),
                started_at: shared.capture.started_at(),
                generation: shared.capture.generation(),
            },
            captured: shared.capture.captured(),
            dropped: shared.capture.dropped(),
            oldest: shared.capture.oldest(),
            rows: shared.capture.rows_tail(limit),
        })
    }

    fn clear_capture(&self, env: &str) -> bool {
        let guard = self.entries.lock().unwrap();
        let Some(engine) = guard.get(env).and_then(|entry| entry.engine.as_ref()) else {
            return false;
        };
        engine.shared_handle().capture.clear();
        true
    }

    fn watch_capture(&self, notify: crate::capture::CaptureWatch) {
        *self.capture_notify.lock().unwrap() = Some(notify);
    }

    async fn stop(&self, handle: &EngineHandle) -> Result<(), Error> {
        self.stop_within(handle, SHUTDOWN_JOIN_TIMEOUT).await
    }

    fn report(&self, handle: &EngineHandle) -> EngineReport {
        let guard = self.entries.lock().unwrap();
        let Some(entry) = guard.get(&handle.env) else {
            return EngineReport {
                state: InstanceState::Stopped,
                config_hash: String::new(),
                epoch: 0,
                last_error: None,
                log_drops: 0,
                trajectory_drops: 0,
            };
        };
        match &entry.engine {
            Some(engine) => {
                let status = engine.status();
                EngineReport {
                    state: map_state(status.state),
                    config_hash: entry.receipt.lock().unwrap().clone(),
                    epoch: status.epoch,
                    last_error: status.last_error,
                    log_drops: entry.pump.dropped(),
                    trajectory_drops: self.trajectory_drops(&handle.env),
                }
            }
            None => EngineReport {
                state: InstanceState::Failed {
                    reason: entry
                        .injected
                        .clone()
                        .unwrap_or_else(|| "engine is gone".to_string()),
                },
                config_hash: entry.receipt.lock().unwrap().clone(),
                epoch: 0,
                last_error: entry.injected.clone(),
                log_drops: entry.pump.dropped(),
                trajectory_drops: self.trajectory_drops(&handle.env),
            },
        }
    }
}

impl std::fmt::Debug for EngineBackend {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("EngineBackend")
            .field(
                "environments",
                &self.entries.lock().unwrap().keys().collect::<Vec<_>>(),
            )
            .finish_non_exhaustive()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{EngineSpec, Listen, ProxyEngine};
    use std::net::{IpAddr, Ipv4Addr};

    fn spec(port: u16) -> EngineSpec {
        EngineSpec {
            listen: Listen::new(IpAddr::V4(Ipv4Addr::LOCALHOST), port),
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
        }
    }

    fn cap_spec(
        instance: &str,
        secret: &str,
        enabled: bool,
        seq: u32,
    ) -> crate::pipeline::CapabilityInstanceSpec {
        crate::pipeline::CapabilityInstanceSpec {
            kind: "signer".to_string(),
            instance: instance.to_string(),
            anchor: crate::pipeline::Anchor::PreBody,
            on_error: crate::pipeline::OnError::Fail,
            enabled,
            seq,
            budget_ms: Some(10),
            config: std::collections::BTreeMap::from([("mode".to_string(), "x".to_string())]),
            secrets: crate::pipeline::CapabilitySecrets::new(std::collections::BTreeMap::from([(
                "sk".to_string(),
                secret.to_string(),
            )])),
        }
    }

    /// receipt（sha256(hashable_json)）覆盖 capabilities 摘要：enabled
    /// 翻转、数组重排、只改 secret 三者均改回执，明文永不进序列化。
    #[test]
    fn receipt_covers_capability_summaries_without_cleartext() {
        let mut base = spec(18099);
        base.capabilities = vec![
            cap_spec("a", "sentinel-secret-xyz", true, 0),
            cap_spec("b", "two", true, 1),
        ];
        let receipt = receipt_of(&base);
        let json = base.hashable_json();
        assert!(json.contains("\"capabilities\""), "{json}");
        assert!(!json.contains("sentinel-secret-xyz"), "{json}");

        let mut secret_changed = base.clone();
        secret_changed.capabilities[0] = cap_spec("a", "sentinel-changed", true, 0);
        assert_ne!(receipt_of(&secret_changed), receipt);

        let mut flipped = base.clone();
        flipped.capabilities[1].enabled = false;
        assert_ne!(receipt_of(&flipped), receipt);

        let mut reordered = base.clone();
        reordered.capabilities.reverse();
        assert_ne!(receipt_of(&reordered), receipt);
    }

    // ── 双 signer e2e（S2）：只认真 EngineBackend/EngineInstance 整链 ──
    // ptr_eq 证据须读快照内的 Step.capability，故落点在本模块测试（可达
    // entries → shared_handle）；fake 路径不冒充此语义（见 engine-fake 头注）。

    struct SignerStub {
        policy: crate::pipeline::OnError,
    }

    #[async_trait]
    impl crate::pipeline::Capability for SignerStub {
        fn kind(&self) -> &str {
            "signer"
        }
        fn anchor(&self) -> crate::pipeline::Anchor {
            crate::pipeline::Anchor::PostBody
        }
        fn error_policy(&self) -> crate::pipeline::OnError {
            self.policy
        }
    }

    struct CountingSignerFactory {
        builds: Arc<Mutex<BTreeMap<String, u64>>>,
    }

    impl crate::pipeline::CapabilityFactory for CountingSignerFactory {
        fn build(
            &self,
            spec: &crate::pipeline::CapabilityInstanceSpec,
        ) -> Result<Arc<dyn crate::pipeline::Capability>, String> {
            *self
                .builds
                .lock()
                .unwrap()
                .entry(spec.instance.clone())
                .or_default() += 1;
            Ok(Arc::new(SignerStub {
                policy: spec.on_error,
            }))
        }
    }

    fn signer_instance(
        kind: &str,
        instance: &str,
        seq: u32,
        secret: &str,
    ) -> crate::pipeline::CapabilityInstanceSpec {
        crate::pipeline::CapabilityInstanceSpec {
            kind: kind.to_string(),
            instance: instance.to_string(),
            anchor: crate::pipeline::Anchor::PostBody,
            on_error: crate::pipeline::OnError::Fail,
            enabled: true,
            seq,
            budget_ms: Some(100),
            config: BTreeMap::from([("header".to_string(), "x-signature".to_string())]),
            secrets: crate::pipeline::CapabilitySecrets::new(BTreeMap::from([(
                "sk".to_string(),
                secret.to_string(),
            )])),
        }
    }

    fn signer_arc(
        backend: &EngineBackend,
        env: &str,
        instance: &str,
    ) -> Arc<dyn crate::pipeline::Capability> {
        let entries = backend.entries.lock().unwrap();
        let engine = entries
            .get(env)
            .and_then(|e| e.engine.as_ref())
            .expect("live engine");
        let compiled = engine.shared_handle().configs.load_full();
        compiled
            .pipeline
            .steps()
            .iter()
            .find(|s| s.id.instance.as_ref() == instance)
            .unwrap_or_else(|| panic!("instance {instance} must be in snapshot"))
            .capability
            .clone()
    }

    /// 热更只改 signer-a 的 sk：工厂计数 a+1、b 不变，b 的 Step.capability
    /// Arc::ptr_eq 不变；未知 kind apply 整次拒绝且旧快照（hash/epoch）不变。
    /// 设计 §7.7 字面「同一环境两者都重建」与 B1「只重建 a」矛盾处，取 B1。
    #[tokio::test]
    async fn signer_apply_rebuilds_only_changed_instance() {
        let dir = std::env::temp_dir().join(format!("envboard-signer-e2e-{}", std::process::id()));
        let (ca, _) = crate::ca::SharedCa::load_or_create(&dir).unwrap();
        let builds = Arc::new(Mutex::new(BTreeMap::new()));
        let mut registry = crate::pipeline::CapabilityRegistry::new();
        registry
            .register(
                "signer",
                Arc::new(CountingSignerFactory {
                    builds: builds.clone(),
                }),
            )
            .unwrap();
        let backend =
            EngineBackend::new(CaStore::new(ca)).with_capability_registry(Arc::new(registry));
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        drop(listener);

        let mut spec1 = spec(port);
        spec1.capabilities = vec![
            signer_instance("signer", "signer-a", 0, "sk-a-sentinel"),
            signer_instance("signer", "signer-b", 1, "sk-b-sentinel"),
        ];
        let handle = backend
            .start("signer-e2e".to_string(), spec1.clone())
            .await
            .unwrap();
        for _ in 0..250 {
            if !matches!(backend.report(&handle).state, InstanceState::Starting) {
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }
        assert_eq!(backend.report(&handle).state, InstanceState::Running);
        {
            let builds = builds.lock().unwrap();
            assert_eq!(builds.get("signer-a"), Some(&1));
            assert_eq!(builds.get("signer-b"), Some(&1));
        }
        let (a1, b1) = (
            signer_arc(&backend, "signer-e2e", "signer-a"),
            signer_arc(&backend, "signer-e2e", "signer-b"),
        );
        let receipt1 = backend.report(&handle).config_hash;
        assert!(!spec1.hashable_json().contains("sk-a-sentinel"));

        // 只改 a 的 sk：a 重建、b 复用同一 Arc；回执随之变化。
        let mut spec2 = spec1.clone();
        spec2.capabilities[0] = signer_instance("signer", "signer-a", 0, "sk-a-changed");
        let receipt2 = backend.apply(&handle, spec2.clone()).unwrap();
        assert_ne!(receipt2, receipt1);
        assert!(!spec2.hashable_json().contains("sk-a-changed"));
        {
            let builds = builds.lock().unwrap();
            assert_eq!(builds.get("signer-a"), Some(&2), "a rebuilt once");
            assert_eq!(builds.get("signer-b"), Some(&1), "b untouched");
        }
        assert!(!Arc::ptr_eq(
            &a1,
            &signer_arc(&backend, "signer-e2e", "signer-a")
        ));
        assert!(Arc::ptr_eq(
            &b1,
            &signer_arc(&backend, "signer-e2e", "signer-b")
        ));

        // 未知 kind apply：整次拒绝、旧快照 hash/epoch 与实例不变。
        let report2 = backend.report(&handle);
        let mut spec3 = spec2.clone();
        spec3.capabilities = vec![signer_instance(
            "signer-ghost",
            "signer-c",
            0,
            "sk-c-sentinel",
        )];
        let err = backend
            .apply(&handle, spec3)
            .expect_err("unknown kind must reject apply");
        assert_eq!(err.code, ErrorCode::InvalidConfig);
        assert!(!err.message.contains("sk-c-sentinel"), "{}", err.message);
        let report3 = backend.report(&handle);
        assert_eq!(report3.config_hash, report2.config_hash);
        assert_eq!(report3.epoch, report2.epoch);
        assert!(Arc::ptr_eq(
            &b1,
            &signer_arc(&backend, "signer-e2e", "signer-b")
        ));

        backend.stop(&handle).await.unwrap();
        std::fs::remove_dir_all(&dir).ok();
    }

    /// 超时不移除 Entry、不把状态改成 stopped；重试才真正收尾。
    #[tokio::test]
    async fn stop_timeout_keeps_entry_and_retry_succeeds() {
        let dir =
            std::env::temp_dir().join(format!("envboard-stop-timeout-{}", std::process::id()));
        let (ca, _) = crate::ca::SharedCa::load_or_create(&dir).unwrap();
        let backend = EngineBackend::new(CaStore::new(ca));
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        drop(listener);
        let handle = backend
            .start("stop-timeout".to_string(), spec(port))
            .await
            .unwrap();

        // 换上一条确定不会自己退出的线程，把 stop 超时做成确定性事件。
        let (release, wait) = std::sync::mpsc::channel::<()>();
        let stalled = std::thread::spawn(move || {
            let _ = wait.recv();
        });
        let old = backend
            .entries
            .lock()
            .unwrap()
            .get("stop-timeout")
            .and_then(|entry| entry.engine.as_ref())
            .expect("entry retained")
            .replace_join_for_test(stalled);
        drop(old); // 原引擎线程仍由 shutdown 信号收尾，不在这里 join。

        let error = backend
            .stop_within(&handle, std::time::Duration::from_millis(5))
            .await
            .expect_err("a stalled thread must not be reported as stopped");
        assert_eq!(error.code, ErrorCode::InternalError);
        assert_ne!(
            backend.report(&handle).state,
            InstanceState::Stopped,
            "a failed stop must not be reported as stopped"
        );
        // Entry 保留 => 同名 start 仍冲突，实例可重试。
        let conflict = backend
            .start("stop-timeout".to_string(), spec(port))
            .await
            .expect_err("entry must survive a failed stop");
        assert_eq!(conflict.code, ErrorCode::Conflict);

        release.send(()).unwrap();
        backend
            .stop_within(&handle, std::time::Duration::from_secs(2))
            .await
            .expect("retry after the thread exits succeeds");
        assert_eq!(backend.report(&handle).state, InstanceState::Stopped);
        let missing = backend
            .stop_within(&handle, std::time::Duration::from_millis(5))
            .await
            .expect_err("entry removed after success");
        assert_eq!(missing.code, ErrorCode::NotFound);
        std::fs::remove_dir_all(&dir).ok();
    }
}
