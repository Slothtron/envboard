//! 页面骨架的唯一定义（治理批次 2）：顶部区 + 内容卡片。
//!
//! 骨架本体在 `envboard_ui::chrome`（库不提供 AppShell，所以由应用自己画，
//! 但只读库的令牌）。这里只剩一层转发，让页面代码读起来仍然是 `frame::page_frame`。
//!
//! 证书页是刻意的例外：它是居中说明页，没有工具栏与内容窗格，不套这个骨架。

use nsh_core::prelude::*;

/// 需要在内层定位浮层（抓包详情抽屉）的页面用这个版本。
pub(super) fn page_frame_relative(top: Vec<AnyElement>, body: Vec<AnyElement>) -> AnyElement {
    envboard_ui::chrome::page_relative(top, body)
}

/// 常规页面骨架：顶部区（页签 / 工具条 / 错误条）+ 内容窗格。
pub(super) fn page_frame(top: Vec<AnyElement>, body: Vec<AnyElement>) -> AnyElement {
    envboard_ui::chrome::page(top, body)
}
