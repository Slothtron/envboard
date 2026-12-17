//! 原生浮层包装（P2）：只做令牌化样式与文案映射，浮层何时出现、如何
//! 消失都归 NSH 原生层（AGENTS.md §5b）。当前只有一个成员：`with_hint`。
//!
//! 样式档位按规格 §2：提示气泡走 `shadow_xs` + `eb-elevated` 面，
//! 与 Select 弹层（`shadow_sm`）、模态/抽屉（`shadow_md`）成套。

use nsh_base::TooltipElement;
use nsh_base::tooltip as base_tooltip;
use nsh_core::element::ComponentBuilder;
use nsh_core::prelude::*;

use crate::{font as f, metrics as m, tokens as t};

fn hint_bubble(label: impl Into<SharedString> + 'static) -> TooltipElement {
    base_tooltip()
        .child(
            text(label.into())
                .text_size(px(f::CAPTION))
                .font_family(f::FONT_TEXT)
                .text_color(t::ink),
        )
        .bg(t::elevated)
        .rounded(m::radius)
        .border_1()
        .border_color(t::border_secondary)
        .shadow_xs()
        .shadow_color(t::shadow_tint())
        .px(px(10.0))
        .py(px(m::SPACE_3))
}

/// 给核心元素（文本、视图等）挂一条提示气泡：文案由调用方给，气泡的面、
/// 边、阴影、圆角按设计系统令牌统一；出现时机与消失路径全归原生层。
pub fn with_hint<E>(trigger: E, label: impl Into<SharedString> + 'static) -> E
where
    E: Interactive,
{
    trigger.tooltip(hint_bubble(label))
}

/// 给组件元素（原生按钮等）挂同一条气泡。原生把两类元素的挂载口分成
/// 两个 trait（核心元素走 `Interactive`、组件元素走 `ComponentBuilder`），
/// 本层各给一个入口，气泡样式仍只有上面一份。
pub fn with_hint_on<E>(trigger: E, label: impl Into<SharedString> + 'static) -> E
where
    E: ComponentBuilder,
{
    trigger.tooltip(hint_bubble(label))
}
