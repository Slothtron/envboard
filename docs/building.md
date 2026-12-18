# 构建与发布

发布物只有一个：NSH 原生桌面二进制 `envboard.exe`（引擎 + 管理器 + NSH 壳全在其中，
无 webview、无内嵌 SPA）。发布时由 `nsh package` 打成便携目录包 `envboard.zip` 与
按用户安装包 `envboard-setup.exe`。本地构建命令与离线口径见
[usage.md](usage.md#从源码构建)；本文讲发布链路与分发形态。

## 打包配置

打包元数据在 `crates/app/nsh/nsh.json`：

| 键 | 值 | 说明 |
| --- | --- | --- |
| `name` | `envboard` | 产物目录名、zip 顶层目录名、安装器默认文件名 `envboard-setup.exe` |
| `id` | `io.github.slothtron.envboard` | 安装器 AppId（就地升级/卸载键）、包内 `nsh/app.json` 与生成运行器的 `app_id`；必须与 `crates/app/nsh/src/brand.rs` 的 `APP_ID` 逐字一致 |
| `icon` | `assets/icon.png` | 方形 PNG 源图；打包时生成 `nsh/icon.ico` 并嵌入 exe / 安装器 |
| `theme` | `../../ui/themes/default.json` | 打包运行器读取的主题（与 `envboard_ui::THEME_JSON` 同一份文件），否则运行器会退回 NSH 默认主题 |
| `rust` / `root` | `.` / `App` | 应用 crate 与根组件；crate 根的 `#[native_module]` 注册函数（`src/lib.rs`）是 describe 步的前提 |

`nsh.json` **不写** `version` / `build`：版本号唯一真源仍是根 `Cargo.toml` 的
`[workspace.package] version`，CI 用 `--app-version` 传入、`--build` 传 run number，
避免出现第二份版本号。

`nsh package` 生成的中间工作区与产物落在 `crates/app/nsh/.nsh/`（已 gitignore）：

- `.nsh/out/envboard/`：目录包（`envboard.exe`、`dxcompiler.dll` 及其许可文本、
  `nsh/app.json`、`nsh/icon.ico`）；
- `.nsh/out/envboard.zip`：同一个目录的标准 zip（条目以 `envboard/` 开头）；
- `.nsh/out/envboard.iss`：Inno Setup 6 脚本（`PrivilegesRequired=lowest`、
  `DefaultDirName={autopf}\envboard`、`OutputBaseFilename=envboard-setup`）；
- `.nsh/out/envboard-setup.exe`：装了 Inno Setup 6 时由 `.iss` 编出的安装包；
  没装时 `nsh package` 只警告不失败，所以 CI 显式断言它存在。

## 发布流程

单一渠道：`vX.Y.Z` 标签 → 便携包 `envboard.zip` + 安装包 `envboard-setup.exe`。

**预览渠道暂停**：Tauri 时代的形态标签隔离（ADR-014：preview/dev 各自的数据目录与
端口段）随壳退场，NSH 形态尚未实现等价隔离。为避免预览二进制与正式版共用账本，
workflow 对带预发布段的版本号（`X.Y.Z-preview.N` 等）**直接失败**。恢复预览渠道
需要先在 NSH 侧实现身份隔离，再改 workflow。

流程：

1. 推标签（或手动 `workflow_dispatch`，只出构建产物、不建 Release）；
2. 从根 `Cargo.toml` 的 `[workspace.package]` 读版本号，带预发布段即失败；
3. **发布门禁**：独立 verify job 依次跑 fmt、clippy、check、workspace test、
   contract test 与 rustdoc；任一失败则不构建、不签名、不上传；
4. build job 在 `windows-2025` 上装 Rust 1.98（与 `rust-toolchain.toml` 一致）、
   `native-shell/setup-nsh@v1`（`version: 0.10.0`，与依赖里的 NSH 版本一致）、
   Inno Setup 6（缺则 `choco install innosetup`），并 `cargo fetch --locked`；
5. 在 `crates/app/nsh` 下执行 `nsh package --target windows --app-version <版本>
   --build <run number>`（默认特征，`harness` 探针不进发布物）；
6. 收集产物：
   - 断言 `.nsh/out/envboard-setup.exe` 存在，拷成 `dist/envboard-setup.exe`；
   - 把 `.nsh/out/envboard/` 拷到 `dist/portable/envboard/`，在 exe 旁写入
     `envboard.portable` 标记，再用 `Compress-Archive` 打成 `dist/envboard.zip`
     （顶层条目 `envboard/...`，解压即用且默认走便携数据目录）；
   - 为什么重打 zip：`nsh package` 的 zip 是纯目录包，没有便携标记；标记是
     envboard 自己的状态目录开关，由 CI 在收集阶段注入，scoop 清单另做兜底补写。
7. **默认产物冒烟**（故意设置 `NG_GOLDEN=1`，若 harness 探针误入发布构建则不会
   启动宿主）：
   - 解压 `envboard.zip`，校验 `envboard/envboard.exe`、`envboard.portable`、
     `nsh/app.json`（版本等于本次版本号）、`dxcompiler.dll` 存在；不设
     `ENVBOARD_STATE_DIR` 启动，状态必须落在 `envboard/envboard-data/`，不落
     `LOCALAPPDATA`；
   - 静默安装 `envboard-setup.exe` 到临时目录，校验安装目录含 exe 与
     `nsh/app.json`、不带便携标记；隔离 `LOCALAPPDATA` 启动已安装 exe，状态必须
     落在 `%LOCALAPPDATA%\envboard\`；随后静默卸载并确认卸载器退出 0。
8. 打校验和、cosign 签名，上传 artifact；打标签时创建 GitHub Release。

托盘菜单、中文 IME、像素 golden 与真实代理流量仍由座席真机走查覆盖，不由 CI 冒烟替代。

标签与版本号必须一致：workflow 会核对 `v$version` 与 `Cargo.toml` 的
`[workspace.package] version`，不一致直接失败。版本触点共三处，缺一会漂移：
根 `Cargo.toml` `[workspace.package]`、`README.md`「当前版本」、`CHANGELOG.md`；
改完跑 `cargo update -w --offline` 刷新 `Cargo.lock`。

```bash
cargo build -p envboard-nsh --release            # target/release/envboard-nsh.exe
cargo build -p envboard-nsh --release --features harness   # 验收用（golden / 压测探针）
cd crates/app/nsh && nsh package --target windows --app-version 0.6.0 --build 1
```

### 离线与锁定口径

verify job 的 clippy / check / test / doc 仍保持 `--locked --offline`，`Cargo.lock`
是仓库代码的唯一锁。`nsh package` 会在 `.nsh/rust-describe/` 生成一次性 workspace
（路径依赖指向 `crates/app/nsh`，并按 NSH 运行器完整 feature 集多解析一批 crate），
它默认不读仓库锁；build job 因此这样做：

1. `nsh check` 只生成 `.nsh/rust-describe/` 而不编运行器；
2. 把仓库 `Cargo.lock` 拷成 `.nsh/rust-describe/Cargo.lock` 作种子，再跑
   `cargo metadata --filter-platform x86_64-pc-windows-msvc` 补全运行器与全平台
   新增 crate——cargo 的锁保留策略让共享依赖沿用仓库锁定版本，只有新增 crate
   （及其确实不兼容旧版本的少量依赖）才新解析；
3. `cargo fetch --locked --target x86_64-pc-windows-msvc` 备齐缓存后，在
   `CARGO_NET_OFFLINE=true` 下执行 `nsh package`。

也就是说打包阶段不联网、共享依赖版本仍由仓库 `Cargo.lock` 种子钉住，但临时
workspace 的锁不是提交物（`.nsh/` 已 gitignore），可复现性还依赖钉死的 NSH
0.10.0（`nsh-*` 依赖 `=0.10.0`）。

### 打包运行器与 `main.rs` 的差别

`nsh package` 生成的 Windows 运行器直接构造 `Root::of::<App>()`，**不执行**
`crates/app/nsh/src/main.rs`。启动相关的产品逻辑因此不能只写在 `main.rs`：

- 单实例 preflight 与起宿主集中在 `lib.rs` 的 `start_single_instance()` /
  `start_packaged_process()`；`main.rs` 在入口 `mark_main_started()` 后调用，
  打包路径由 `App` 在 `!main_started()` 时补调用（日志初始化、preflight、起宿主，
  并发出与 `main.rs` 相同的「宿主已就绪」日志）。
- 日志：`#[native_module]` 的 `native()` 比运行器的 `setup()` 先跑，在那里
  `env_logger::try_init()` 装好应用自己的 logger；运行器见已有 logger 就不装它的
  `%APPDATA%\<id>\logs\app.log` 文件 logger，日志与 `cargo run` 同口径走 stderr
  （`RUST_LOG`）。
- 窗口标题、图标仍由 `shell.rs` 的 `desktop::window()` 声明；主题由 `nsh.json`
  的 `theme` 交给运行器。

## 分发形态

产物**不依赖 WebView2**（NSH 原生渲染），目标机器不需要 Node 或任何配置脚本。

- **`envboard-setup.exe`（安装包）**：Inno Setup 6 按用户安装（`PrivilegesRequired=lowest`，
  默认 `%LOCALAPPDATA%\Programs\envboard`，免管理员），创建开始菜单与「已安装的
  应用」条目，按 `AppId` 就地升级；卸载走系统卸载或安装器自带卸载器。数据在
  `%LOCALAPPDATA%\envboard`，与旧 Tauri 版同一份账本，升级即迁移。
- **`envboard.zip`（便携包）**：`envboard\` 目录含 exe、`dxcompiler.dll`、`nsh\` 资源
  与 `envboard.portable` 标记；解压即用，数据在 `envboard\envboard-data\`，整个目录
  可搬走，删目录即卸载。多份副本各放一个目录即多套互不干扰的环境。
- **旧资产退役**：`envboard.exe`（单文件免安装）与 `envboard-portable.zip` 不再
  发布。旧便携包升级时把 `envboard-data\` 挪进新 `envboard\` 目录；Scoop 清单已改
  指向 `envboard.zip`（`extract_dir: envboard`），`persist: envboard-data` 不变。
- **没有 Authenticode 签名，但有完整性与来源证明**：未签名 exe 第一次运行会撞
  SmartScreen（"Windows 已保护你的电脑"），点「更多信息 → 仍要运行」；去掉该提示
  只能买证书签名。Release 另附 `SHA256SUMS` 校验和与 cosign keyless 签名
  （`.sigstore`），用 `sha256sum -c SHA256SUMS` 与
  `cosign verify-blob --bundle <产物>.sigstore <产物>` 验证完整性与来源。
- **杀软误报**：单文件 Rust 二进制偶发被启发式引擎标记，加白或上报即可。
- **没有自动更新**：新版本从 Releases 重新下载覆盖或就地安装即可；应用内不检查更新。
- **平台**：只发 Windows x64。
