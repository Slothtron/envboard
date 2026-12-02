//! 三个页面：环境列表（含实例/规则两个子页签与详情抽屉）与证书页。
//! 只组合 `envboard_ui` 的原语；颜色一律经 `tokens.rs` 的具名角色，
//! 业务语义（状态、文案、计数、过滤）一律经 `model`，写操作一律经 `actions`。
//!
//! M3 起列表**不再抬高到编译期**：组件函数只跑一次，行由 `each` 按数据现建，
//! 所以 `filter` / 搜索词 / 快照变化都只是重算一次 items，不重建整页。

mod certificate;
mod dialogs;
mod environment;
mod environment_editor;
mod proxies;
mod rules;

use envboard_ui::{font as f, metrics as m, tokens as t};
use nsh_core::prelude::*;

/// 三个子页签共用的搜索框：样式只在此处定义，避免逐页漂移。
pub(crate) fn search_input(placeholder: &'static str, search: Signal<String>) -> impl IntoElement {
    nsh_base::input()
        .placeholder(placeholder)
        .value(search)
        .on_change(move |text: &str| search.set(text.to_owned()))
        .w(px(300.0))
        .h(px(m::CONTROL_H))
        .px(px(10.0))
        .border_1()
        .border_color(t::control_stroke)
        .rounded(px(m::RADIUS))
        .bg(t::control_fill)
        .text_size(px(f::CAPTION))
        .font_family(f::FONT_TEXT)
        .text_color(t::ink)
}

/// 抓包子页（M5，EB-DESIGN-004 方案 C）。
pub mod capture;

pub use certificate::cert_page;
pub use dialogs::{confirm_dialog, settings_dialog};
pub use environment::{drawer, env_page};
pub use environment_editor::env_editor;
