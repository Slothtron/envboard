//! 六个一级页面（侧栏单级导航，EB-UI-SIDEBAR-01）：实例、规则、上游代理、
//! 能力实例、抓包、证书，另有详情抽屉挂在实例页面内。
//! 只组合 `envboard_ui` 的原语；颜色一律经 `tokens.rs` 的具名角色，
//! 业务语义（状态、文案、计数、过滤）一律经 `model`，写操作一律经 `actions`。
//!
//! M3 起列表**不再抬高到编译期**：组件函数只跑一次，行由 `each` 按数据现建，
//! 所以 `filter` / 搜索词 / 快照变化都只是重算一次 items，不重建整页。

mod capabilities;
mod certificate;
mod dialogs;
mod environment;
mod environment_editor;
mod frame;
mod proxies;
mod rules;

/// 抓包页（M5，EB-DESIGN-004 方案 C）。
pub mod capture;

pub use capabilities::{capabilities_page, capability_editor};
pub use certificate::cert_page;
pub use dialogs::{confirm_dialog, settings_dialog};
pub use environment::{drawer, instances_page};
pub use environment_editor::env_editor;
pub use proxies::{proxies_page, proxy_editor};
pub use rules::{rule_editor, rules_page};
