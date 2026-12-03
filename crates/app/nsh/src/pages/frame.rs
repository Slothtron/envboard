//! 页面骨架的唯一定义（治理批次 2）。
//!
//! 环境、抓包、规则、上游代理四页过去各写一遍「根容器 + 内容窗格」：
//! `.flex_1/.w_full/.h_full/.flex_col` 加内层 `.overflow_hidden/.bg(layer)`。
//! 四份拷贝迟早会在某一页漏掉一条，于是同一语义的页面在跨页签时错位。
//! 这里把骨架收成一处；页面只交进来「顶部若干条」和「内容区若干条」。
//!
//! 证书页是刻意的例外：它是居中说明页，没有工具栏与内容窗格，不套这个骨架。

use envboard_ui::tokens as t;
use nsh_core::prelude::*;

/// 内容窗格需要定位浮层（抓包详情）时用这个版本；`relative` 只加在内层，
/// 不挪动任何一个兄弟节点的布局位置。
pub(super) fn page_frame_relative(top: Vec<AnyElement>, body: Vec<AnyElement>) -> AnyElement {
    frame(top, body, true)
}

/// 常规页面骨架：顶部区（页签 / 工具条 / 错误条）+ 内容窗格。
pub(super) fn page_frame(top: Vec<AnyElement>, body: Vec<AnyElement>) -> AnyElement {
    frame(top, body, false)
}

fn frame(top: Vec<AnyElement>, body: Vec<AnyElement>, relative: bool) -> AnyElement {
    let pane = view()
        .flex_1()
        .w_full()
        .overflow_hidden()
        .bg(t::layer)
        .children(body);
    let pane = if relative { pane.relative() } else { pane };

    let root = view()
        .flex_1()
        .w_full()
        .h_full()
        .flex_col()
        .children(top)
        .child(pane);
    // 抓包页原先自带 `bg(page)`（内容窗格要盖在它上面定位详情）；其余三页的根
    // 是透明的，套上同一只色会整片变深 —— 那不是骨架统一，是视觉回归。
    let root = if relative { root.bg(t::page) } else { root };
    root.into_element()
}
