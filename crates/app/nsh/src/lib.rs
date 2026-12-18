//! `envboard-nsh` 的库：把业务语义（`model`）、布局（`pages`）、壳（`shell`）
//! 与数据面（`service` / `actions`）摆在一起，给 `main.rs` 一个 `App` 组件。
//!
//! 为什么是 lib + bin 而不是一个 main：golden 测试要能挂到这个 crate 上，
//! 而且 `model` 的纯函数（状态映射、计数、过滤）必须能在不开窗的情况下被单测钉住。

mod actions;
mod brand;
mod export;
mod feedback;
mod model;
mod pages;
mod prefs;
mod service;
mod shell;
// 错误码 / 字段路径的中文名：界面文案的唯一翻译点（服务端原文本身已是中文）。
mod wording;
// N1（方案 §5.3 单实例）：preflight 是产品行为，不在 harness 后面 —— 发布物也要
// 拦住第二个写者。
pub mod single_instance;
// T2（方案 §6）：托盘是产品的常驻形态（关窗即隐藏、单击唤出、计数 tooltip）。
mod tray;
// B1（EB-DESIGN-006 §6.1）：可见性门读 NSH 的 `lifecycle()`（平台真值、零轮询），
// 页面循环挂在它门控的子树里 —— 隐藏即卸载，定时器随 future drop 一起消失。
mod live;
// T3（方案 §6.1 第 5 条）：退出走正常路径 —— 停环境（放端口）→ 合 WAL → 关窗
// 让 `run_app` 返回；托盘「退出」与「关窗即退」共用它。
mod shutdown;
// S4（方案 §4.1 F）：写 / 读两条常驻 worker，取代「一个动作一条临时线程」。
mod worker;
// NSH 0.7+ 窗口模型 v2：可见窗口由 `desktop::window()` 声明，handle 存这里给
// 托盘 / 单实例 / 退出路径用（`main_window()` 在 0.7 起是不可见 host，请求全空操作）。
mod winref;
// T1（P6）托盘探针：只在 harness 构建里存在，产品构建不编这段代码。
#[cfg(feature = "harness")]
pub mod tray_probe;

pub use brand::{APP_ID, NAME, TAGLINE, WINDOW_TITLE, icon_path};
pub use service::record_boot_error;
pub use shell::App;

/// 本 crate 的 UI 集合（`nsh.json` `"rust"`）：`nsh package` 的 describe 步要求
/// crate 根有 `#[native_module]` 注册函数。本应用全部组件都是 Rust 内直接调用，
/// 没有 TSX 按名加载的部件，所以集合只登记根组件 `App`（其内部组件调用期注册）。
///
/// 这里先装 `env_logger`：打包运行器在 `setup()` 里检查「应用是否已有自己的
/// logger」——有了就不再装 NSH 的滚动文件 logger，于是日志继续与 `cargo run`
/// 同口径走 stderr（`RUST_LOG`），也不会在 `%APPDATA%\<id>\logs` 落文件。
#[nsh_core::prelude::native_module("envboard/native")]
fn native(registry: &mut nsh_core::prelude::Registry) {
    let _ = env_logger::try_init();
    registry.register::<App>();
}

/// 起宿主（组合根 + reconcile + 唯一日志照看者）。窗口起来之前调一次；
/// 失败不致命：窗口照常开，错误落在界面的错误槽里（三层反馈的第一层）。
pub fn boot_host() -> Result<(), envboard_engine::Error> {
    service::boot()
}

/// `main.rs` 是否已经跑过进程级启动。`nsh package` 生成的 Windows 运行器
/// 直接起 `Root::of::<App>()`，不经过 `main.rs`，`App` 据此决定是否补一次启动。
static MAIN_STARTED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// `main.rs` 入口第一行调用，声明本次启动已由它完成单实例 preflight 与起宿主。
pub fn mark_main_started() {
    MAIN_STARTED.store(true, std::sync::atomic::Ordering::Release);
}

/// 本次进程是否由 `main.rs` 启动。
pub fn main_started() -> bool {
    MAIN_STARTED.load(std::sync::atomic::Ordering::Acquire)
}

/// 单实例 preflight（方案 §5.2）：必须在 `boot` 之前。主实例的管道句柄存进
/// 进程级槽活到退出；次实例在这里给出结论，`Err(code)` 是应立即退出码
/// （0 = 已交给主实例，3 = 被拒或没应答）。
pub fn start_single_instance() -> Result<(), u8> {
    use single_instance::{Preflight, activation_failed_message, prompt, spawn_waiter};
    static GUARD: std::sync::OnceLock<single_instance::Guard> = std::sync::OnceLock::new();
    match single_instance::preflight() {
        Preflight::Owner(guard) => {
            log::info!("单实例：本进程是主实例");
            // 等待线程立刻起（不等窗口）：这样次实例撞上「主实例正在 boot」
            // 也能马上拿到回执，真正的开窗由界面线程等 ACTIVATE 通道推送完成。
            spawn_waiter(&guard);
            let _ = GUARD.set(guard);
        }
        Preflight::Activated => {
            log::info!("单实例：已有实例接受了激活请求，本进程退出");
            return Err(0);
        }
        Preflight::Rejected(why) | Preflight::NoResponse(why) => {
            log::warn!("单实例：{why}");
            prompt(&activation_failed_message(&why));
            return Err(3);
        }
        Preflight::Unavailable { reason } => {
            // 机制不可用不拦着启动：互斥仍由 `InstanceLock` 兜底。
            log::info!("单实例 preflight 不可用：{reason}");
        }
    }
    Ok(())
}

/// 打包运行器（不经过 `main.rs`）的进程级启动：日志 → 单实例 preflight → 起宿主。
/// cargo 直跑时 `main.rs` 已做过并 mark，`App` 只在 `!main_started()` 时调用。
/// `Err(code)` 表示进程应立刻以该退出码结束（次实例 / 旧版占着同一份账本）。
pub fn start_packaged_process() -> Result<(), u8> {
    let _ = env_logger::try_init();
    start_single_instance()?;
    match boot_host() {
        Ok(()) => log::info!("宿主已就绪"),
        Err(error) => {
            let line = format!("{} · {}", error.code.as_str(), error.message);
            log::error!("宿主启动失败：{line}");
            // 迁移期旧版 envboard（Tauri 版）占着同一份 state-dir 时收口成人话再退出。
            if error.code.as_str() == "conflict" && error.message.contains("状态目录只能有一个写者")
            {
                single_instance::prompt(&single_instance::lock_held_message(&line));
                return Err(2);
            }
            service::record_boot_error(line);
        }
    }
    Ok(())
}

// ---- 测试 / 压测口径（只在 `harness` 特征下生效）----------------------------
//
// 这几个变量（`NG_GOLDEN` / `NG_STRESS` / `NG_PAGE` / `NG_SELECTED` / `NG_DARK` /
// `NG_PLAIN` / `NG_DRAWER` / `NG_SETTINGS` / `NG_CONFIRM`）能改**数据来源**：铺 10k 条
// 假环境、不连宿主、跳到某一页。它们编进发布物的话，一个误设的环境变量就能让正式版
// 显示假数据，所以整族收在特征后面。
//
// 默认构建里这两个函数恒为「没有」：不读环境变量，也不因此报错。

/// `NAME=1` 形式的开关。
pub fn harness_flag(name: &str) -> bool {
    #[cfg(feature = "harness")]
    {
        std::env::var(name).map(|v| v == "1").unwrap_or(false)
    }
    #[cfg(not(feature = "harness"))]
    {
        let _ = name;
        false
    }
}

/// 取值型的开关（`NG_STRESS=10000`、`NG_PAGE=cert`）。
pub fn harness_var(name: &str) -> Option<String> {
    #[cfg(feature = "harness")]
    {
        std::env::var(name).ok()
    }
    #[cfg(not(feature = "harness"))]
    {
        let _ = name;
        None
    }
}
