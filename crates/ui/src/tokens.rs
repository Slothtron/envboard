//! 设计系统的颜色层：33 个具名角色，全部在绘制时从 `themes/default.json`
//! 解析（`theme().color(name)`），所以切换浅/深只是重解名字，没有一处重绘代码。
//!
//! 本文件里**没有** hex：值是数据，名字是代码。名字与 JSON 键的对账由
//! `tests/tokens_match.rs` 守着；拼错的名字会解析成透明（表现为一个洞），
//! 不会悄悄变成一个错色。
//!
//! 字号与度量不在这里：见 `font.rs`（12/14/16/20）与 `metrics.rs`（行高、抽屉宽）。
//! 颜色是 NSH 令牌能承载的东西，尺寸不是。

use nsh_base::theme;
use nsh_core::element::AdaptiveColor;

/// 角色名，唯一一处字符串真值；`ROLES` 与取色函数都引用它。
///
/// 自有语义键一律 `eb-` 前缀；shadcn 组件键（`background` / `accent` …）
/// 由原生组件按字段名直读，不进这张表。唯一例外是 `selection`：nsh-base 按
/// 名字读它，改名会让原生选择高亮回落 primary 22%，详见 `selection()`。
pub mod role {
    pub const PAGE: &str = "eb-page";
    pub const LAYER: &str = "eb-layer";
    pub const CARD_LAYER: &str = "eb-card-layer";
    pub const CONTROL_FILL: &str = "eb-control-fill";
    pub const SUBTLE_HOVER: &str = "eb-subtle-hover";
    pub const SUBTLE_PRESSED: &str = "eb-subtle-pressed";
    /// 唯一保留原名的自有键，理由见 `selection()`。
    pub const SELECTION: &str = "selection";
    pub const DIVIDER: &str = "eb-divider";
    pub const CONTROL_STROKE: &str = "eb-control-stroke";
    pub const CONTROL_STROKE_STRONG: &str = "eb-control-stroke-strong";
    pub const CARD_STROKE: &str = "eb-card-stroke";
    pub const TEXT_PRIMARY: &str = "eb-text-primary";
    pub const TEXT_SECONDARY: &str = "eb-text-secondary";
    pub const TEXT_TERTIARY: &str = "eb-text-tertiary";
    pub const TEXT_DISABLED: &str = "eb-text-disabled";
    pub const BRAND: &str = "eb-brand";
    pub const BRAND_HOVER: &str = "eb-brand-hover";
    pub const BRAND_INK: &str = "eb-brand-ink";
    pub const ON_BRAND: &str = "eb-on-brand";
    pub const SUCCESS: &str = "eb-success";
    pub const CAUTION: &str = "eb-caution";
    pub const CAUTION_DOT: &str = "eb-caution-dot";
    pub const CRITICAL: &str = "eb-critical";
    pub const CRITICAL_HOVER: &str = "eb-critical-hover";
    /// 模态遮罩：只有对话框用它，页面与抽屉不许拿它当底色。
    pub const SCRIM: &str = "eb-scrim";
    pub const ELEVATED: &str = "eb-elevated";
    pub const BRAND_WEAK: &str = "eb-brand-weak";
    pub const BORDER_SECONDARY: &str = "eb-border-secondary";
    pub const TEXT_PLACEHOLDER: &str = "eb-text-placeholder";
    pub const SHADOW_TINT: &str = "eb-shadow-tint";
    pub const SUCCESS_WEAK: &str = "eb-success-weak";
    pub const CAUTION_WEAK: &str = "eb-caution-weak";
    pub const CRITICAL_WEAK: &str = "eb-critical-weak";
}

/// 全部语义角色（33）。测试用它核对 JSON 的 light/dark 两套键。
pub const ROLES: [&str; 33] = [
    role::PAGE,
    role::LAYER,
    role::CARD_LAYER,
    role::CONTROL_FILL,
    role::SUBTLE_HOVER,
    role::SUBTLE_PRESSED,
    role::SELECTION,
    role::DIVIDER,
    role::CONTROL_STROKE,
    role::CONTROL_STROKE_STRONG,
    role::CARD_STROKE,
    role::TEXT_PRIMARY,
    role::TEXT_SECONDARY,
    role::TEXT_TERTIARY,
    role::TEXT_DISABLED,
    role::BRAND,
    role::BRAND_HOVER,
    role::BRAND_INK,
    role::ON_BRAND,
    role::SUCCESS,
    role::CAUTION,
    role::CAUTION_DOT,
    role::CRITICAL,
    role::CRITICAL_HOVER,
    role::SCRIM,
    role::ELEVATED,
    role::BRAND_WEAK,
    role::BORDER_SECONDARY,
    role::TEXT_PLACEHOLDER,
    role::SHADOW_TINT,
    role::SUCCESS_WEAK,
    role::CAUTION_WEAK,
    role::CRITICAL_WEAK,
];

fn tok(name: &'static str) -> AdaptiveColor {
    theme().color(name).unwrap_or(AdaptiveColor::TRANSPARENT)
}

// ---- 表面 ----------------------------------------------------------------

/// 缟 / 乌黑：窗口自身底色，α 0.80 透 Mica。
pub fn page() -> AdaptiveColor {
    tok(role::PAGE)
}

/// 象牙白 / 玄青：列表体、表头、状态条。
pub fn layer() -> AdaptiveColor {
    tok(role::LAYER)
}

/// 象牙白 / 黛：卡片、抽屉、浮层。
pub fn card() -> AdaptiveColor {
    tok(role::CARD_LAYER)
}

/// 精白 / 黛：输入框与次按钮的面。
pub fn control_fill() -> AdaptiveColor {
    tok(role::CONTROL_FILL)
}

/// 玄青 6% / 霜色 10%。
pub fn hover_fill() -> AdaptiveColor {
    tok(role::SUBTLE_HOVER)
}

/// 玄青 4% / 霜色 7%。
pub fn pressed_fill() -> AdaptiveColor {
    tok(role::SUBTLE_PRESSED)
}

/// 月白 / 藏青：选中行底。
///
/// **唯一保留原名的自有键**，不跟其余 32 个语义键一起加 `eb-` 前缀：
/// nsh-base 的 `Theme::selection()` 按名字读 `selection` 键
/// （`nsh-base-0.9.0/src/theme.rs:259`，缺失回落 `primary` 22%），原生选择高亮
/// 也直调它（`nsh-base-0.9.0/src/diff/view.rs:375`、`editor/view.rs:1198`）。
/// 改成 `eb-selection` 会让原生选择高亮静默回落，是产品可见变化，故保留原名。
pub fn selection() -> AdaptiveColor {
    tok(role::SELECTION)
}

// ---- 描边 ----------------------------------------------------------------

pub fn divider() -> AdaptiveColor {
    tok(role::DIVIDER)
}

pub fn control_stroke() -> AdaptiveColor {
    tok(role::CONTROL_STROKE)
}

pub fn control_stroke_strong() -> AdaptiveColor {
    tok(role::CONTROL_STROKE_STRONG)
}

pub fn card_stroke() -> AdaptiveColor {
    tok(role::CARD_STROKE)
}

// ---- 墨 ------------------------------------------------------------------

pub fn ink() -> AdaptiveColor {
    tok(role::TEXT_PRIMARY)
}

pub fn ink_secondary() -> AdaptiveColor {
    tok(role::TEXT_SECONDARY)
}

pub fn ink_tertiary() -> AdaptiveColor {
    tok(role::TEXT_TERTIARY)
}

pub fn ink_disabled() -> AdaptiveColor {
    tok(role::TEXT_DISABLED)
}

// ---- 品牌与状态 ----------------------------------------------------------

/// 单一品牌色：青（强调与选中）。`accent` 组件键已让给 shadcn 悬停洗色，
/// 品牌语义统一走 `brand*`。
pub fn brand() -> AdaptiveColor {
    tok(role::BRAND)
}

pub fn brand_hover() -> AdaptiveColor {
    tok(role::BRAND_HOVER)
}

/// 品牌色**当文字**时用它：靛蓝在缟上 7.16:1，靛青本身只有 3.92:1，只能做填充。
pub fn brand_ink() -> AdaptiveColor {
    tok(role::BRAND_INK)
}

pub fn on_brand() -> AdaptiveColor {
    tok(role::ON_BRAND)
}

pub fn success() -> AdaptiveColor {
    tok(role::SUCCESS)
}

/// 琥珀 / 缃色，只给 6 pt 点与 4 pt 条，永远不做句子。
pub fn caution() -> AdaptiveColor {
    tok(role::CAUTION_DOT)
}

/// 赭石 / 缃色：告警**文字**（琥珀作文字只有 3.21:1）。
pub fn caution_ink() -> AdaptiveColor {
    tok(role::CAUTION)
}

pub fn critical() -> AdaptiveColor {
    tok(role::CRITICAL)
}

pub fn critical_hover() -> AdaptiveColor {
    tok(role::CRITICAL_HOVER)
}

/// 模态遮罩（玄青 40% / 近黑 80%）。它只出现在对话框背后一层 ——
/// 抽屉按 R-5 明确**不加遮罩**，所以这个角色不许被拿去当页面底色。
pub fn scrim() -> AdaptiveColor {
    tok(role::SCRIM)
}

// ---- 派生弱档与浮层 ------------------------------------------------------

/// 浮层专用不透明面：Popover / Menu / Tooltip 等压在卡片之上的一层。
pub fn elevated() -> AdaptiveColor {
    tok(role::ELEVATED)
}

/// 品牌色 12% 淡底：Tag / Segmented 选中。
pub fn brand_weak() -> AdaptiveColor {
    tok(role::BRAND_WEAK)
}

/// 卡片 / 表格弱描边。
pub fn border_secondary() -> AdaptiveColor {
    tok(role::BORDER_SECONDARY)
}

/// 输入框占位符。
pub fn text_placeholder() -> AdaptiveColor {
    tok(role::TEXT_PLACEHOLDER)
}

/// 阴影颜色，配 `shadow_color()` 使用。
pub fn shadow_tint() -> AdaptiveColor {
    tok(role::SHADOW_TINT)
}

/// 成功状态弱底（Alert / Tag / Toast），不做满色背景。
pub fn success_weak() -> AdaptiveColor {
    tok(role::SUCCESS_WEAK)
}

/// 告警状态弱底（Alert / Tag / Toast），不做满色背景。
pub fn caution_weak() -> AdaptiveColor {
    tok(role::CAUTION_WEAK)
}

/// 失败状态弱底（Alert / Tag / Toast），不做满色背景。
pub fn critical_weak() -> AdaptiveColor {
    tok(role::CRITICAL_WEAK)
}
