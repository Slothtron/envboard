//! 应用声明窗口的 `WindowRef`（NSH 0.7+ 窗口模型 v2）。
//!
//! 0.7 起 `main_window()` 只是不可见 app host 的 ref，show/hide/focus/close 全是空操作；
//! 可见窗口由组件树里的 `desktop::window()` 声明。渲染时 `current_window()` 拿到它的
//! handle，存在这里供托盘 / 单实例 / 退出路径使用——监听器与任务里没有 window 上下文，
//! 必须在渲染时取一次并保留。
//!
//! `WindowRef` 含 `Rc`，不是 Send/Sync，所以不能用 `static OnceLock`；这些消费者
//! （托盘回调、单实例命令、退出收摊）都在 NSH 的 UI 线程，用 `thread_local` 即可。

use std::cell::RefCell;

use nsh_core::element::desktop::WindowRef;

thread_local! {
    static WINDOW: RefCell<Option<WindowRef>> = const { RefCell::new(None) };
}

/// 在 `window()` 的 content 渲染时调用一次，记下可见窗口的 handle。
pub fn set(win: WindowRef) {
    WINDOW.with(|slot| *slot.borrow_mut() = Some(win));
}

/// 托盘 / 单实例 / 退出路径取窗口 handle 的克隆（`WindowRef` 是 Clone）。
/// 窗口还没渲染出来时返回 `None`，调用方按「窗口尚未就绪」处理，不要 panic。
pub fn get() -> Option<WindowRef> {
    WINDOW.with(|slot| slot.borrow().clone())
}
