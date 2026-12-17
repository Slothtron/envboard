# 验证与排障

## 验证

任务入口统一是 **mise**（只管本地开发环境；`mise run` 列出全部任务）。判据一律在
Rust 测试里，任务只做编排，遇错即停：

```bash
mise run verify            # 全量：Rust 层 + 契约层
mise run verify-rust       # fmt / clippy / check / build / test / doc
mise run verify-contract   # 84 个 fixture
mise run verify-live       # 实机层：引擎直驱（只需 openssl 与 curl）
```

`--locked --offline` 全程在位；离线可构建是验收项。

| 层 | 手段 | 关键断言 |
| --- | --- | --- |
| rust | `cargo fmt --check` / `clippy -D warnings` / `check` / `build` / `test --workspace` / `doc` | 编译、lint、单测 + 冒烟（单实例锁、端口分配、reconcile、健康判定、日志轮转、环境编辑热/停机）+ rustdoc 可构建 |
| contract | `cargo test -p envboard-contract-tests` | **84 个 fixture** 的形状与语义；失败用例钉错误码；能力注册表 ↔ fixture 目录一致 |
| nsh 界面 | `cargo test -p envboard-nsh --features harness --test golden --offline -- --ignored` | 十张基线逐像素（Anode 座席 2560×1440@125%）；数据面 `--test data_path`：真组合根建→起→停→删一条链 |
| live | `live_manager` `--ignored` + 座席真机走查 | 引擎直驱（真端口 / 真 TLS）；NSH 全链路（托盘 / 单实例 / 隐藏态 / 退出，工作区 tools/envboard-p3-check/） |

发布物按**默认特征**构建（`harness` 探针不进发布物）。界面侧的验收是
**golden 十例 + 数据面测试 + 座席真机走查**。

### 任务清单（全部是 mise file tasks）

所有任务都在 `mise-tasks/`：文件即任务，路径 `/` → `:`，`#MISE` 放配置、`#USAGE` 放参数，
`mise run <task> --help` 看参数；没有 `#USAGE` 时参数原样透传
（`mise run test -p envboard-ui` 只跑一个 crate）。`mise.toml` 只留 `[settings]` 与 `[env]`
（工具链钉死），任务名与调用方式不变：

| 任务 | 作用 |
| --- | --- |
| `mise run dev` | 开发运行（真宿主，`RUST_LOG=info` 看装配日志） |
| `mise run test <args...>` | Rust 全量测试，参数透传给 cargo |
| `mise run verify` / `verify-rust` / `verify-contract` | 全量 / Rust 层 / 契约层验证 |
| `mise run verify-{fmt,clippy,check,build,test,doc}` | verify-rust 的六个分步骤 |
| `mise run verify-live` / `live-manager` | 实机层：引擎直驱（需 openssl/curl 与真网络） |
| `mise run build:harness` | 构建 `--features harness` 的 release exe（golden / IME / G3 用；发布物不读 `NG_*`） |
| `mise run build:release` | 构建默认特征发布物 `target/release/envboard-nsh.exe` |
| `mise run data-path` | 数据面真组合根：建→起→停→删 + 凭据三态 + 规则/代理闭环；自动备好 `target/tmp-test` |
| `mise run golden [--update]` | 界面 golden 十张基线；`--update` 重拍（写 `UPDATE_GOLDEN=1`） |
| `mise run launch [debug\|release\|harness] [--reset] [--page <page>]` | 以隔离状态目录 `target/accept-state` 拉起 exe，一条 `Start-Process` |
| `mise run accept:ime [--exe ...] [--winspace]` | 中文 IME 冒烟：薄封装工作区验收脚本（路径见 `mise.toml` 注释） |
| `mise run accept:g3 [--exe ...] [--rows ...] [--tag ...]` | 10k 列表性能：薄封装工作区验收脚本（路径见 `mise.toml` 注释） |

GUI 相关任务（`golden` / `accept:*` / `launch` 拉起的窗口）必须在 Anode 座席里跑：
先 `seat_status` → `seat_lease acquire` → `seat_display 2560x1440@125%`，完事 `seat_lease release`。
座席里执行同一条 `mise run ...` 即可；脚本用相对路径定位工作区脚本，不硬编码本机路径。

## 健康与错误码

环境实际状态全部来自**内存报告**：

| 状态 | 含义 |
| --- | --- |
| `stopped` | 无登记实例 |
| `starting` | 已下发启动，绑定结果未定态 |
| `running` | 引擎线程存活且 listener 已绑定；配置装配即生效 |
| `port_conflict` | 绑定失败（EADDRINUSE）；**不换端口**，等一次显式动作 |
| `unhealthy` | 线程存活但异常：accept 持续失败，或配置被 apply 拒绝（旧快照仍在服务） |
| `failed` | 引擎线程终止（panic）→ reconcile 按 desired 自动重启 |

判定次序：**标记 → desired → 引擎内存报告**；权威判定在
`crates/service/manager/src/reconcile_health.rs`，视图派生同源。

错误码：`invalid_config`（含热更被拒）/ `not_found` / `conflict` / `port_conflict` /
`port_range_exhausted` / `store_failure` / `internal_error` —— 语义与可重试性以
`envboard-engine::api::error` 模块文档为准。

## 故障排查

`store_failure` 的文案**一定带它动的是哪个路径**（`cannot create the CA directory
<path>: …`）。看到 `cannot … <path>: 拒绝访问。 (os error 5)` 先查**进程权限**，
不要查代码。Windows 上最隐蔽的一种是 **exe 所在目录被打了 Low 完整性标签**：进程
继承 Low 完整性后，`%LOCALAPPDATA%` 这类 Medium 位置读得通、写不通，症状正是启动即
`store_failure`。判据：`icacls <exe>` 看 `Mandatory Label`，或把同一份 exe 拷到用户
主目录再跑；修复 `icacls <目录> /setintegritylevel (OI)(CI)M`。
