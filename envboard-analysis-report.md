# envboard 项目分析报告

- 生成日期：2026-12-04
- 仓库：`/workspace`（envboard 0.5.0，与 git tag `v0.5.0` 一致）
- 分析方式：源码通读（128 个 `.rs`，约 37.5k 行）
- **重要前提**：本次分析在 Linux 沙箱内完成，`rust-toolchain.toml` 钉的 1.98.0 在镜像源 404，且 NSH 与 `cfg(windows)` 路径需要 Windows，因此**未编译、未跑任何测试**。下面每条结论都给了可在你机器上复现的判据。

---

## 1. 一句话结论

工程纪律的落地程度高于同规模项目：分层与依赖方向真实成立，状态目录 / 界面骨架 / 颜色 / 错误翻译各有唯一实现且有守门测试，热应用与失败语义自洽（拒绝整套、旧快照继续服务、标记可见）。主要欠账是**三处文档与实现漂移**、**两处阻塞 / 超时缺口**、少量重复实现，以及一个零测试的转发层。

---

## 2. 规模实测

| crate | 行数 | 角色 |
| --- | --- | --- |
| `crates/core/engine` | 12116 | 代理引擎本体 + rules/domain 纯逻辑 + api 接缝 |
| `crates/app/nsh` | 12172 | NSH 壳（model / pages / shell / service / actions / tray / 单实例） |
| `crates/service/manager` | 6342 | 环境 CRUD、端口分配、账本、健康判定、reconcile |
| `crates/ui` | 2019 | 设计系统（25 语义色角色，主题 39 键 × 浅/深） |
| `crates/service/host` | 1675 | 唯一组合根 + CA 信任库 |
| `crates/core/protocol` | 1022 | 视图 DTO / 请求 DTO / 帧 / 游标 / 错误信封 |
| `crates/core/events` | 849 | 控制面审计 / 数据面轨迹 / JSONL 两档存取 |
| `crates/service/admin` | 435 | 门面（纯转发） |
| `tests/contract-tests` | 500 | 84 个 golden fixture 的形状与语义消费 |

测试计数（`#[test]` + `#[tokio::test]`，含 `#[ignore]`）：engine 131、manager 72、nsh 71、host 25、ui 18、events 13、protocol 12、contract 10、engine-fake 4、**admin 0**。

---

## 3. 架构核验（逐条对照 AGENTS.md）

| 纪律 | 结论 | 证据 |
| --- | --- | --- |
| `ui` 不依赖任何业务 crate | 成立 | `crates/ui/Cargo.toml` 无 `envboard-*`；`ui/tests/dep_face.rs` 守门 |
| 引擎装配只住 `service/host` | 成立 | `host/src/assembly.rs` 是唯一出现 `EngineBackend` / `SharedCa` 的位置 |
| 状态目录路径唯一实现 | 成立 | `manager/src/state.rs` 的 `layout` 模块；其余经常量取 |
| 页面不写 hex、颜色只在主题 JSON | 成立 | `ui/tests/no_hex.rs` + `tokens_match.rs` |
| 骨架 / 按钮 / 输入只有一处定义 | 成立 | `ui/tests/forms_gate.rs` + `nsh/tests/skeleton_gate.rs` |
| 错误翻译唯一在 `actions.rs` | 成立 | `actions.rs::fail` / `fail_page` / `fail_in` |
| 展示派生唯一在 `model.rs` / `model/capture.rs` | 成立 | `model.rs::Env::from_view`、`model/capture.rs` 归并去重 |
| 发布物不带测试探针 | 成立 | `harness` 是独立 feature，`NG_*` / `ENVBOARD_*` 只在它下面读 |
| 数据面依赖「只能被 `service.rs` 用」 | **字面不成立** | `envboard-protocol` DTO 与 `envboard-engine::Error` 出现在 `model/*`、`pages/capture.rs`、`actions.rs`、`export.rs`、`feedback.rs`；但**意图成立**（页面不直调 admin / host） |
| 长列表用 `virtual_list` | 成立 | `pages/environment.rs` 用 `nsh_core::element::virtual_list` |

### 核心机制（读码确认）

- **引擎模型**：一环境 = 一 OS 线程 + current-thread runtime + 一监听端口；任务级 panic 隔离，线程级 panic → `failed` → reconcile 拉回（`engine/src/engine.rs`）。
- **唯一改写接缝**：`ConnectTarget`（authority / sni / resolved_addr / tls_policy / chained_proxy）；`hosts::apply` 只改 `resolved_addr`，规则目标非 IP 字面量即 fail-closed 502。
- **热应用**：`config::compile`（凭据成对校验、规则解析、config_hash）→ `ArcSwap` 换入 → epoch 自增；失败整套拒绝、旧快照继续服务，管理器留 `invalid_config`，健康裁决为 `unhealthy`。
- **持久化**：SQLite + WAL + `synchronous=NORMAL`，`PRAGMA user_version` append-only 迁移，save 为单事务「全删全插」；退出路径显式 `wal_checkpoint(TRUNCATE)`。
- **界面数据流**：`service.rs` 进程内单例 + 两条常驻 worker 车道（写 FIFO 不取消 / 读带代次可作废）；异步门面经 `Handle::block_on` 落到普通线程。
- **TLS 口径**：上游严格档走 `rustls-platform-verifier`（Windows Schannel 全口径）；放宽档是 `TlsPolicy::Insecure` 专用的连接执行器档位，不是可全局选择的 client config；ALPN 两侧只协商 `http/1.1`。

---

## 4. 问题清单（按影响排序）

### P1 文档与实现漂移：窗口几何

- **现象**：`ui.json` 的窗口几何实际不写。
- **证据**：`crates/app/nsh/src/prefs.rs` 只读写 `theme` 与 `close_to_tray`，`window` 键仅在 `write_key` 里被保留（测试里明确断言「写入时把别的键丢了」）；`shell.rs` 只有 `desktop::window().default_size(...)`，无写回。`docs/limitations.md:10` 已写「窗口几何当前不持久化」。
- **漂移点**：`README.md:59`（"窗口几何与主题跨会话记忆"）、`docs/usage.md:156` 与 `:174-175`（"窗口几何跨屏按物理像素还原"）、`AGENTS.md`（"`ui.json` 只放界面偏好（主题 + 窗口几何）"）——均为 Tauri 时代残留。
- **本机验证**：
  ```powershell
  Select-String -Path crates\app\nsh\src\prefs.rs -Pattern 'window|geometry'
  Select-String -Path crates\app\nsh\src\shell.rs -Pattern 'default_size|set_size|geometry'
  ```
  判据：生产代码里没有几何写回路径，只有 `default_size` 与测试中的 `window` 字面量。再手动验：改窗口大小 → 退出 → 重启，尺寸不恢复。
- **建议**：改文档（README / usage.md / AGENTS.md 三处），或补几何持久化；二选一，别留中间态。

### P2 async 上下文里的阻塞 stop

- **现象**：`async fn stop_within` 内部同步调用阻塞轮询。
- **证据**：`core/engine/src/backend.rs` 的 `stop_within`（`async fn`）直接调 `engine.stop_within(within)`；后者在 `engine/src/engine.rs` 的 `finish_stop` 里用 `std::thread::sleep(2ms)` 轮询 `join.is_finished()`，上限 `SHUTDOWN_JOIN_TIMEOUT = 5s`。宿主 runtime 只有 2 个 worker（`nsh/src/service.rs` 的 `worker_threads(2)`）。
- **影响**：一次 stop 最坏占住一个 host worker 5s；`park_all` 顺序停多个实例，退出路径上会叠加。
- **本机验证**：
  ```powershell
  Select-String -Path crates\core\engine\src\backend.rs -Pattern 'engine.stop_within'
  Select-String -Path crates\core\engine\src\engine.rs -Pattern 'thread::sleep|SHUTDOWN_JOIN_TIMEOUT'
  ```
  判据：`async fn` 内出现同步阻塞调用。行为验证：`mise run dev` 起两个环境，对 A 点停止后立刻对 B 点启动，观察 B 的响应是否被推迟（可临时在 `transact` 前后加计时日志）。
- **建议**：`stop_within` 改 `tokio::task::spawn_blocking`，或把 `finish_stop` 的轮询换成 `tokio::time::sleep`（需把 `join` 交给阻塞线程收尾）。

### P3 UI 线程同步落盘

- **现象**：`create` / `remove` / `reallocate_port` 是同步门面，在渲染线程上直穿磁盘写。
- **证据**：`nsh/src/service.rs` 中这三个是同步函数（只有 `start` / `stop` 走 `off_engine` 车道）；`manager.transact` 持 `state_write` 锁做 `repo.save`（SQLite 全删全插），`remove` 还额外 `std::fs::remove_dir_all`（`manager/src/lifecycle.rs`）。
- **影响**：账本小的时候是毫秒级，但这是「写动作里只有 start/stop 走了车道」的不一致；SQLite 偶发慢写会卡界面一帧。
- **本机验证**：临时在 `Manager::transact` 首尾打 `Instant` 日志，然后从界面新建 / 删除环境，看是否落在渲染线程（`RUST_LOG=info`）。
- **建议**：三个入口也走 `off_thread`（写车道），与 `start` / `stop` 形状对齐。

### P4 抓包字节预算低估

- **现象**：`estimate` 不含 headers 与对象开销。
- **证据**：`engine/src/engine.rs` 里 `shared.capture.push(..., request_body.len() + response.preview.len() + 512)`；而单侧头上限 64 KiB（`http.rs` 的 `MAX_HEAD_BYTES`），记录还带 `Arc<Record>` 与 `VecDeque` 开销。`capture.rs` 声称「内存占用永不超预算」。
- **影响**：大 headers / 海量小记录时，实际占用可显著超过 256 MiB 预算。
- **本机验证**：抓包开启 + `NG_STRESS`（或手工刷几百个带大 headers 的请求），对比任务管理器内存与 `captured` / `dropped` 计数；判据：内存峰值明显高于预算。
- **建议**：estimate 加上 `headers` 字节数与固定开销常量；或把文档里的「永不超预算」改成「按估算预算淘汰」。

### P5 CONNECT 之后的 TLS accept 没有超时

- **现象**：`connect_flow` 写完 200 后 `acceptor.accept(socket)` 无超时，而其它读路径都有 120s 上限（`HEAD_READ_TIMEOUT` / `BODY_READ_TIMEOUT` / `RESPONSE_*`）。
- **影响**：只发 CONNECT 不发 TLS 的客户端可长期占住一个任务与 fd。
- **本机验证**：
  ```powershell
  # 手工连上环境端口，只发 CONNECT 头然后挂住
  curl.exe -v -x 127.0.0.1:<环境端口> https://example.com --max-time 200
  netstat -ano | findstr <环境端口>
  ```
  判据：连接在 120s 后仍不被关闭（其它路径会关）。
- **建议**：给 `acceptor.accept` 包一层 `tokio::time::timeout`（与 `UPSTREAM_HANDSHAKE_TIMEOUT` 同量级）。

### P6 凭据比较细节

- **现象**：`check_credentials` 的用户名用 `sha256(a) == sha256(b)`（非常定时间）；密码走 `constant_time_eq` 但长度不等时提前返回。
- **证据**：`core/engine/src/config.rs` 的 `check_credentials` / `constant_time_eq`。
- **影响**：本地回环代理场景下风险很低，但与「定长时间比较」的注释表述不完全一致。
- **本机验证**：读码即可；不建议为此写基准。
- **建议**：两半都走同一个定长时间比较；或把注释改成实际语义。

### P7 重复实现与手写面

- Base64 两份：`core/engine/src/auth.rs`（编解码 + RFC 4648 向量）与 `core/engine/src/ca.rs`（`BASE64_TABLE` + `base64`）。
- `core/engine/src/der.rs`：708 行手写 DER 解析（读 CA 证书信息用）。
- `service/host/src/trust_store.rs`：手写 crypt32 FFI + `#[repr(C)] CERT_CONTEXT`（写只碰当前用户 ROOT，探测只读，边界写得清楚，但结构体布局靠「照抄」）。
- `app/nsh/src/single_instance.rs`：Windows 命名管道实现约 640 行 unsafe（`mod imp`）。
- **本机验证**：`cargo clippy --workspace --all-targets --offline -- -D warnings`（现有门禁）+ 人工读 `der.rs` 的越界分支。
- **建议**：Base64 收敛到一处；`der.rs` 补一条「畸形输入不 panic」的模糊测试。

### P8 测试盲点

- `service/admin` 零测试（纯转发，靠 manager 测试与 `nsh/tests/data_path.rs` 间接覆盖）。
- `Mutex::lock().unwrap()` 在热路径普遍（引擎 `status` / `join`，管理器 `state` / `state_write` / `handles`）：一旦 poisoning 就是 panic 而非降级。
- **本机验证**：`cargo test -p envboard-admin --offline` → 0 tests。
- **建议**：给门面补一层「每个方法转发 + 错误信封原样」的薄测试（成本极低）；关键锁考虑 `lock().unwrap_or_else(|e| e.into_inner())` 或注释说明 poisoning 即 fatal。

### P9 已知但值得记住的性能特征

- 上游连接不复用：每请求 `connection: close`（`engine.rs` 的 `exchange`），MITM 隧道内每个请求一次上游 TLS 握手。已写进 `docs/limitations.md`（正确性优先）。
- 只实现 HTTP/1.1，ALPN 两侧只报 `http/1.1`：强制 h2 的客户端（gRPC 等）会失败。
- `transact` 每次全量 clone `PersistedState` + SQLite 全删全插：账本规模小没问题，规模上去是 O(n)。

---

## 5. 本机验证清单（Windows）

### 5.1 环境准备

```powershell
# 工具链（AGENTS.md：本机直跑 cargo 用它）
$env:RUSTUP_TOOLCHAIN = "1.98.0"
# Git Bash 下必须把 TMP/TEMP 指进仓库，否则 Rust 当成 C:\tmp
$env:TMP = "$PWD\target\tmp-test"; $env:TEMP = "$PWD\target\tmp-test"
New-Item -ItemType Directory -Force -Path $env:TMP | Out-Null
```

### 5.2 先跑既有门禁（确认基线干净）

```powershell
mise run verify-rust       # fmt / clippy -D warnings / check / build / test / doc
mise run verify-contract   # 84 个 fixture 的形状与语义
```

判据：全绿。任何一条红，先记下来再看我这份报告里的对应条目。

### 5.3 逐条验证本报告

| 编号 | 验证动作 | 判据 |
| --- | --- | --- |
| P1 | 上面两条 `Select-String`；再改窗口大小重启 | 无几何写回路径；重启不恢复尺寸 |
| P2 | `Select-String` 确认 `async fn` 内同步阻塞；dev 下停 A 立刻起 B | B 被推迟 / worker 被占 |
| P3 | `transact` 首尾加计时日志，界面新建 / 删除环境 | 写盘发生在渲染线程 |
| P4 | 抓包 + 大量大 headers 请求，对比内存与 `captured`/`dropped` | 内存峰值 > 256 MiB 预算 |
| P5 | `curl.exe -x` 只发 CONNECT 后挂住 + `netstat` | 120s 后连接仍在 |
| P6 | 读 `config.rs` 的 `check_credentials` | 用户名比较非常定时间 |
| P7 | `clippy` + 读 `der.rs` / `trust_store.rs` / `single_instance.rs` | 重复与手写面确认 |
| P8 | `cargo test -p envboard-admin --offline` | 0 tests |

### 5.4 界面与实机（按 AGENTS.md 的口径）

```powershell
# 数据面：真组合根 + 真门面，建→起→停→删一条链（状态目录固定 %TEMP%\eb-m3-gui）
cargo test -p envboard-nsh --test data_path --offline

# 界面 golden 十张基线（必须拉前台，别在用户主屏跑；用 Anode 座席 2560x1440@125%）
mise run golden            # 或 mise run golden --update 重拍

# G3 / IME 需要 harness 口径的 exe（发布物不读 NG_*）
mise run build:harness     # target/release/envboard-nsh.exe，带 --features harness

# 10k 性能（G3）与中文 IME（座席内；注意参数是 --exe，脚本本体在仓库外）
mise run accept:g3  --exe <harness exe> [--rows 10000] [--tag g3] [--page <page>]
mise run accept:ime --exe <exe> [--winspace]

# 实机（需要 openssl 与 curl）
mise run verify-live       # 实际跑 cargo test -p envboard-engine --test live_manager -- --ignored
```

**注意**：`accept:g3` / `accept:ime` 只是薄封装，真正脚本在 `tools/envboard-p3-check/`（`g3.ps1` / `ime9.ps1`），按注释「验收脚本在工作区，不进仓库」——如果你机器上没有这个目录，这两个任务会直接抛「找不到验收脚本」。此时按 `docs/operations.md` 的口径手工跑，或把脚本补到工作区。

golden 判据：十张逐像素一致；不一致时先判断是「改原语不该动页面」还是「页面确实要变」，后者才 `UPDATE_GOLDEN=1` 重拍并肉眼过一遍。

---

## 6. 本次未能验证的部分

- **编译与测试**：沙箱是 Linux，`rust-toolchain.toml` 的 1.98.0 在镜像源 404；NSH 与 `cfg(windows)` 路径需要 Windows。所有结论来自源码阅读，未经 `mise run verify-*` 印证。
- **历史链路**：仓库是 shallow clone（仅 1 个提交 `5f914d5`），文档中「git 历史可查」的退场链路（Tauri 壳 / `frontend/` / GPUI / web 控制台）无法对照；`crates/app/desktop` 与 `frontend/` 确实已不存在。
- **实机行为**：托盘 / 单实例 / 隐藏态 / 退出、IME、10k 滚动帧间隔、Schannel 信任库口径，都需要 Windows 真机或 Anode 座席。

---

## 7. 建议的处理顺序

1. **P1 文档漂移**（改三处文档，零风险，先做）。
2. **P5 TLS accept 超时**（一处 `timeout`，改动最小、收益明确）。
3. **P2 阻塞 stop**（改成 `spawn_blocking`，影响退出与启停路径）。
4. **P3 三个同步写入口上车道**（形状对齐 `start` / `stop`）。
5. **P4 抓包预算估算**（或改文档表述，二选一）。
6. **P7 / P8**（Base64 收敛、`der.rs` 模糊测试、admin 薄测试）作为清理项。
7. **P6 / P9** 记录在案，不急。
