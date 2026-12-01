use nsh_core::prelude::*;

use envboard_ui::primitives as ui;
use envboard_ui::{font as f, metrics as m, tokens as t};

// ---- 规则子页 ------------------------------------------------------------
//
// NSH 壳尚未接规则管理入口。这里不摆样例行，也不推断生效状态：
// 规则明细与生效判定都以账本为准，当前页面只把能力边界说清楚。

pub(super) fn rules_empty_state() -> impl IntoElement {
    view()
        .flex_col()
        .flex_1()
        .w_full()
        .h_full()
        .child(
            view()
                .h(px(m::HEAD_H))
                .w_full()
                .flex_row()
                .items_center()
                .bg(t::page)
                .border_b_1()
                .border_color(t::divider)
                .child(view().w(px(m::BAR_W)))
                .child(ui::head_cell_grow("规则管理")),
        )
        .child(
            view()
                .flex_1()
                .w_full()
                .flex_col()
                .items_center()
                .justify_center()
                .child(
                    text("规则管理尚未提供")
                        .text_size(px(f::BODY))
                        .font_family(f::FONT_TEXT)
                        .text_color(t::ink_secondary),
                )
                .child(ui::vspacer(6.0))
                .child(
                    text("已有规则仍按账本生效；本页暂不展示规则明细或生效状态。")
                        .text_size(px(f::CAPTION))
                        .font_family(f::FONT_TEXT)
                        .text_color(t::ink_tertiary),
                ),
        )
}
