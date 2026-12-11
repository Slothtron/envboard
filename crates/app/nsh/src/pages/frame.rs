//! 页面骨架的唯一定义（治理批次 2）。
//!
//! 环境、抓包、规则、上游代理四页过去各写一遍「根容器 + 内容窗格」：
//! `.flex_1/.w_full/.h_full/.flex_col` 加内层 `.overflow_hidden/.bg(layer)`。
//! 四份拷贝迟早会在某一页漏掉一条，于是同一语义的页面在跨页签时错位。
//! 这里把骨架收成一处；页面只交进来「顶部若干条」和「内容区若干条」。
//!
//! 证书页是刻意的例外：它是居中说明页，没有工具栏与内容窗格，不套这个骨架。

use envboard_ui::metrics as m;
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

/// 嵌套子页骨架（规则 / 上游代理挂在环境页的窗格里）：外层已有卡片窗格，
/// 内层不再套卡片边距与底色，只留「工具条 + 内容」两段竖排，避免卡片套卡片。
pub(super) fn page_frame_flat(top: Vec<AnyElement>, body: Vec<AnyElement>) -> AnyElement {
    view()
        .flex_1()
        .w_full()
        .h_full()
        .flex_col()
        .children(top)
        .child(view().flex_1().w_full().overflow_hidden().children(body))
        .into_element()
}

fn frame(top: Vec<AnyElement>, body: Vec<AnyElement>, relative: bool) -> AnyElement {
    // 内容窗格是卡片：四周留 `PAGE_GAP`，底色透出窗口的 `page` 灰，
    // 靠一圈卡片描边与底色拉开层级（不再靠全文铺同一只色硬撑）。
    let pane = view()
        .flex_1()
        .mx(px(m::PAGE_GAP))
        .mb(px(m::PAGE_GAP))
        .overflow_hidden()
        .rounded(px(m::OVERLAY_RADIUS))
        .border_1()
        .border_color(t::card_stroke)
        .bg(t::layer)
        .children(body);
    let pane = if relative { pane.relative() } else { pane };

    view()
        .flex_1()
        .w_full()
        .h_full()
        .flex_col()
        .bg(t::page)
        .children(top)
        .child(pane)
        .into_element()
}
