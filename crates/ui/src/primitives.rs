//! 一组原语，一次画好，页面只组合它们（含表格 / 按钮 / 胶囊 / 模态等 28 个入口）。
//!
//! 原语只接**内容与回调**：文字、宽度、是否选中（一个每帧求值的闭包）、点击后做什么。
//! 没有一处 `if health == ...` —— “不健康要不要变黄”是业务判断，在 `model::health` 里；
//! 到这里只剩 `Tone`（四档语气）与 `Shape`（五种可辨形状）。
//!
//! 每个原语的颜色都从 `tokens` 的名字里取，没有 hex，也没有“第 3 个灰度”。

use nsh_base::{button as base_button, tab as base_tab, tabs as base_tabs};
use nsh_core::element::AdaptiveColor;
use nsh_core::prelude::*;

use crate::{font as f, metrics as m, tokens as t};

// 按钮 / 搜索框的唯一实现住在 `forms`；这里再导出一次，页面沿用 `primitives as ui`
// 的别名即可，不必为一次改名改掉每个页面的 import。再导出不是第二份样式。
pub use crate::forms::{
    ButtonSize, ButtonVariant, button, button_sized, button_with_ink, icon_button,
    readonly_multiline_input, search_input,
};

// ---- 语气与形状 ----------------------------------------------------------

/// 颜色的四档语气。只有这四档：多一档就没人记得住哪档该用在哪。
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Tone {
    /// 中性：已停止、说明性文字。
    Neutral,
    /// 正常：运行中。
    Success,
    /// 需处理：不健康、未生效、未导入。
    Caution,
    /// 坏了：启动失败、端口冲突、破坏性动作。
    Critical,
}

impl Tone {
    /// 点 / 条用的色。琥珀只在这一档出现，且只做形状，不做句子。
    fn dot(self) -> fn() -> AdaptiveColor {
        match self {
            Tone::Neutral => t::ink_tertiary,
            Tone::Success => t::success,
            Tone::Caution => t::caution,
            Tone::Critical => t::critical,
        }
    }

    /// 文字用的色。琥珀当文字只有 3.21:1，所以 Caution 的墨换成赭石。
    pub fn ink(self) -> fn() -> AdaptiveColor {
        match self {
            Tone::Neutral => t::ink_secondary,
            Tone::Success => t::success,
            Tone::Caution => t::caution_ink,
            Tone::Critical => t::critical,
        }
    }
}

/// 状态形只剩实心/空心两档：旧版的点+横条/竖条/叹号在真机截图里不可读
/// （不健康像减号、端口冲突像喇叭），已收敛。语义由「色 + 形 + 文字」
/// 三者共同承担，形只区分活/停两态，细分语气交给 `Tone` 与文案。
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Shape {
    /// 实心点：运行中、不健康、端口冲突、启动失败（色与文字区分）。
    Dot,
    /// 空心环：已停止、启动中。
    Ring,
}

fn solid_of(shape: Shape) -> bool {
    matches!(shape, Shape::Dot)
}

/// 点 · 形状 · 文字，`width` 宽（列表里传列宽，抽屉头里传自然宽）。
pub fn status_cell(tone: Tone, shape: Shape, label: &'static str, width: f32) -> impl IntoElement {
    status_cell_live(move || tone, move || shape, label, width)
}

/// [`status_cell`] 的随行版：语气、形状、文字都从闭包现取。
///
/// 为虚拟列表（`list` 只造视口附近的行、把一个格挪给别的行）而加：
/// 格的**结构**造一次，行换了只重跑读位置的绑定；`Tone`/`Shape` 要是常量，
/// 被复用的格就会一直显示上一行的状态。
pub fn status_cell_live<To, Sh>(
    tone: To,
    shape: Sh,
    label: impl IntoReactive<SharedString> + 'static,
    width: f32,
) -> impl IntoElement
where
    To: Fn() -> Tone + Copy + 'static,
    Sh: Fn() -> Shape + Copy + 'static,
{
    view()
        .w(px(width))
        .flex_row()
        .items_center()
        .pl(px(m::SPACE_5))
        .child(
            view()
                .w(px(7.0))
                .h(px(7.0))
                .rounded(px(3.5))
                .border_1()
                .border_color(move || {
                    if solid_of(shape()) {
                        AdaptiveColor::TRANSPARENT
                    } else {
                        (tone().dot())()
                    }
                })
                .bg(move || {
                    if solid_of(shape()) {
                        (tone().dot())()
                    } else {
                        AdaptiveColor::TRANSPARENT
                    }
                }),
        )
        .child(view().w(px(m::SPACE_4)))
        .child(
            text(label)
                .text_size(px(f::CAPTION))
                .font_family(f::FONT_TEXT)
                .font_weight(f::W_MEDIUM)
                // 告警/失败的文字跟语气色走（扫读时先看到色）；中性与正常的
                // 状态文字保持次级墨，不和名字列抢。
                .text_color(move || match tone() {
                    Tone::Caution | Tone::Critical => (tone().ink())(),
                    Tone::Neutral | Tone::Success => t::ink_secondary(),
                }),
        )
}

// ---- 表格 ----------------------------------------------------------------

pub fn spacer(w: f32) -> impl IntoElement {
    view().w(px(w))
}

pub fn vspacer(h: f32) -> impl IntoElement {
    view().h(px(h))
}

fn cell_base(
    label: impl IntoReactive<SharedString> + 'static,
    width: f32,
    font: &'static str,
    ink: fn() -> AdaptiveColor,
) -> impl IntoElement {
    view()
        .w(px(width))
        .flex_row()
        .items_center()
        .pl(px(m::SPACE_5))
        .child(
            text(label)
                .text_size(px(f::CAPTION))
                .font_family(font)
                .text_color(ink),
        )
}

pub fn head_cell(label: &'static str, width: f32) -> impl IntoElement {
    view()
        .w(px(width))
        .flex_row()
        .items_center()
        .pl(px(m::SPACE_5))
        .child(
            text(label)
                .text_size(px(f::CAPTION))
                .font_family(f::FONT_TEXT)
                .font_weight(f::W_MEDIUM)
                .text_color(t::ink_tertiary),
        )
}

/// 会长的那一列（环境名）：吃掉固定列剩下的宽度。
pub fn head_cell_grow(label: &'static str) -> impl IntoElement {
    view()
        .flex_1()
        .flex_row()
        .items_center()
        .pl(px(m::SPACE_5))
        .child(
            text(label)
                .text_size(px(f::CAPTION))
                .font_family(f::FONT_TEXT)
                .font_weight(f::W_MEDIUM)
                .text_color(t::ink_tertiary),
        )
}

pub fn cell(label: impl IntoReactive<SharedString> + 'static, width: f32) -> impl IntoElement {
    cell_base(label, width, f::FONT_TEXT, t::ink)
}

pub fn cell_grow(label: impl IntoReactive<SharedString> + 'static) -> impl IntoElement {
    view()
        .flex_1()
        .flex_row()
        .items_center()
        .pl(px(m::SPACE_5))
        .child(
            text(label)
                .text_size(px(f::CAPTION))
                .font_family(f::FONT_TEXT)
                .font_weight(f::W_MEDIUM)
                .text_color(t::ink),
        )
}

pub fn mono_cell(label: impl IntoReactive<SharedString> + 'static, width: f32) -> impl IntoElement {
    cell_base(label, width, f::FONT_MONO, t::ink_secondary)
}

/// 静默的次要列（规则名、最近活动）：三级墨，不和名字抢。
pub fn quiet_cell(
    label: impl IntoReactive<SharedString> + 'static,
    width: f32,
) -> impl IntoElement {
    cell_base(label, width, f::FONT_TEXT, t::ink_tertiary)
}

/// 静默列的条件变色版（§6 P2-5）：`alert` 为真时走该语气的文字色，
/// 否则三级墨。判据在 model（`Env::rules_missing`），这里只接色，不认识业务。
pub fn quiet_cell_live<A>(
    label: impl IntoReactive<SharedString> + 'static,
    width: f32,
    alert: A,
    tone: Tone,
) -> impl IntoElement
where
    A: Fn() -> bool + Copy + 'static,
{
    let alert_ink = tone.ink();
    view()
        .w(px(width))
        .flex_row()
        .items_center()
        .pl(px(m::SPACE_5))
        .child(
            text(label)
                .text_size(px(f::CAPTION))
                .font_family(f::FONT_TEXT)
                .text_color(move || {
                    if alert() {
                        alert_ink()
                    } else {
                        t::ink_tertiary()
                    }
                }),
        )
}

// ---- 行 ------------------------------------------------------------------

/// 一行的壳：下边线 + 悬停/选中底 + 点击。
/// `is_sel` 每帧读一次，所以高亮跟着信号走，不用重建行。
///
/// 行为归原生 `button(selected)`：button 角色、`selected` 读屏态、
/// Space/Return 激活与焦点环由基座持有，本层只铺行样式（手搓
/// `view().on_press` 没有语义角色，EB-UI-GUIDES-01 阶段 1 的
/// P0-1）。虚拟列表回收下本壳仍只读位置闭包（`is_sel` / `on` 均
/// 由调用方按 `at.index()` 求值），不建行内状态。
/// 左侧 3pt 选中条已删：选中态由 selection 填充承载，竖条是第二条
/// 竞争边缘（指南 Interaction states 明禁 leading-edge bar）。
pub fn row_shell<S, O>(is_sel: S, on: O) -> impl FnOnce(Vec<AnyElement>) -> AnyElement
where
    S: Fn() -> bool + Copy + 'static,
    O: Fn() + Copy + 'static,
{
    move |cells: Vec<AnyElement>| {
        base_button()
            .selected(is_sel)
            .on_press(on)
            .h(px(m::ROW_H))
            .w_full()
            .flex_row()
            .items_center()
            .border_b_1()
            .border_color(t::divider)
            .bg(move || if is_sel() { t::selection() } else { t::layer() })
            .hover(move |s| {
                if is_sel() {
                    s.bg(t::selection)
                } else {
                    s.bg(t::hover_fill)
                }
            })
            .active(move |s| if is_sel() { s } else { s.bg(t::pressed_fill) })
            .focus_visible(crate::forms::focus_ring)
            .children(cells)
            .into_element()
    }
}

// ---- 线、按钮、页签 ------------------------------------------------------

pub fn divider() -> impl IntoElement {
    view().w_full().h(px(1.0)).bg(t::divider)
}

/// 比 `divider` 重一档的线，用于卡内分区（如证书页安装区与信息区之间）。
pub fn toned_divider() -> impl IntoElement {
    view().w_full().h(px(1.0)).bg(t::control_stroke)
}

// 四个按钮语义名的**定义全在 `forms`**（那里只有一份样式），这里按旧名再导出一次，
// 页面沿用 `primitives as ui` 的别名即可；改名不产生第二套按钮组件。
pub use crate::atoms::{IconKind, icon};
pub use crate::forms::{
    destructive_button as btn_destructive, icon_button as btn_icon, primary_button as btn_primary,
    primary_button_busy as btn_primary_busy,
    primary_button_busy_with_icon as btn_primary_busy_icon,
    primary_button_with_icon as btn_primary_icon, secondary_button as btn_subtle,
    secondary_button_with_icon as btn_subtle_icon, text_button as btn_text,
    text_button as btn_text_live, text_button_busy as btn_text_busy,
    text_button_with_icon as btn_text_icon,
};
pub use crate::overlays::{with_hint, with_hint_on};

/// 片组件的唯一实现：筛选片（带计数、有边）、单选档位（无计数、有边）、
/// 页级分段（无计数、无边、放进轨道里）外皮全同，只差这两处。旧版三份
/// 拷贝逐字重复，改一处选中色要改三处——收成这一份，三个公开名只是转发。
///
/// 行为归原生单项 `tab()`（tab 角色、`selected` 读屏态、Space/Return
/// 激活），本层只铺样式——手搓 `view().on_press` 没有语义角色，这是
/// EB-UI-GUIDES-01 阶段 1 的 P0-1 修复点。片不进 `Tabs` 容器：所在面
/// （工具条筛选行、设置三档）没有共住的 tab 兄弟，单项 tab 仍是独立
/// 的 Tab 停靠点。
fn chip_core<L, S, O, C>(label: L, count: C, bordered: bool, is_sel: S, on: O) -> impl IntoElement
where
    L: IntoReactive<SharedString> + 'static,
    S: Fn() -> bool + Copy + 'static,
    O: Fn() + Copy + 'static,
    C: Fn() -> Option<usize> + Copy + 'static,
{
    // 不加 justify_center、子项一律 flex_shrink_0：居中会让计数在首帧
    // 量测未稳时被推到右缘外（golden 实测「全部 8」的 8 被边框切掉）。
    let label_text = label.into_reactive();
    let label_name = label_text.clone();
    let mut chip = base_tab()
        .selected(is_sel)
        .accessibility_label(move || label_name.get())
        .on_press(on)
        .h(px(m::CONTROL_H_SM))
        .px(px(14.0))
        .flex_row()
        .items_center()
        .flex_shrink_0()
        .rounded(m::radius)
        .bg(move || {
            if is_sel() {
                t::selection()
            } else if bordered {
                t::control_fill()
            } else {
                AdaptiveColor::TRANSPARENT
            }
        })
        .hover(move |s| if is_sel() { s } else { s.bg(t::hover_fill) })
        .active(move |s| if is_sel() { s } else { s.bg(t::pressed_fill) });
    if bordered {
        chip = chip.border_1().border_color(move || {
            if is_sel() {
                t::brand()
            } else {
                t::control_stroke()
            }
        });
    }
    chip.child(
        text(label_text)
            .flex_shrink_0()
            .text_size(px(f::CAPTION))
            .font_family(f::FONT_TEXT)
            .font_weight(f::W_MEDIUM)
            .text_color(move || {
                if is_sel() {
                    t::brand_ink()
                } else {
                    t::ink_secondary()
                }
            }),
    )
    .child(when(
        move || count().is_some(),
        move || {
            view()
                .flex_row()
                .items_center()
                .flex_shrink_0()
                .child(view().w(px(m::SPACE_4)).flex_shrink_0())
                .child(
                    text(move || count().map(|n| n.to_string()).unwrap_or_default())
                        .flex_shrink_0()
                        .text_size(px(f::CAPTION))
                        .font_family(f::FONT_MONO)
                        .text_color(move || {
                            if is_sel() {
                                t::brand_ink()
                            } else {
                                t::ink_tertiary()
                            }
                        }),
                )
        },
    ))
}

/// 筛选片：标签 + 计数，选中态由它自己的闭包决定颜色。
///
/// 计数是闭包：M3 起它是从真数据现算的，切换环境、启停之后同屏的四个计数必须
/// 一起动，不能等下次重开窗口。静态版 `pill` 已删（无调用点，留着只是第二套名字）。
pub fn pill_live<S, O, C>(label: &'static str, count: C, is_sel: S, on: O) -> impl IntoElement
where
    S: Fn() -> bool + Copy + 'static,
    O: Fn() + Copy + 'static,
    C: Fn() -> usize + Copy + 'static,
{
    chip_core(label, move || Some(count()), true, is_sel, on)
}

/// 单选档位（设置里的外观三档）。与筛选片同一套皮，但**不带计数**：
/// 档位回答“选哪个”，筛选片回答“还剩几条”，混成一排会让人以为档位也有数量。
pub fn choice_live<L, S, O>(label: L, is_sel: S, on: O) -> impl IntoElement
where
    L: IntoReactive<SharedString> + 'static,
    S: Fn() -> bool + Copy + 'static,
    O: Fn() + Copy + 'static,
{
    chip_core(label, || None, true, is_sel, on)
}

/// 侧栏分组标题：不可选，只作视觉分区（文字档同 `section_label`）。
pub fn nav_group_label(label: &'static str) -> impl IntoElement {
    view()
        .px(px(m::SPACE_5))
        .pb(px(m::SPACE_3))
        .pt(px(m::SPACE_2))
        .child(
            text(label)
                .text_size(px(f::CAPTION))
                .font_family(f::FONT_TEXT)
                .font_weight(f::W_MEDIUM)
                .text_color(t::ink_tertiary),
        )
}

/// 侧栏目的地容器：六个一级目的地同住一个纵向原生 `tabs()`，方向键
/// roving（Up/Down、Home/End、自动激活）与 `selected` 播报由基座
/// 提供；选中背景是原生 indicator 的滑动 pill（core 在 layout 后置位
/// 并以 280ms/0.85 弹簧迁移，reduced motion 直达），容器只给它样式。
/// 非 tab 子项（间隔、组标题、分隔线）可同住——它们不注册、不抢焦点。
///
/// EB-UI-GUIDES-01 阶段 0 复核纠正 2026-12-11「core 不渲染 indicator」
/// 的旧记录（nsh-base `tabs.rs`，2026-12-14 审计）；阶段 1 座席实测
/// 滑动与方向键，通过后旧自绘左条已删，失败按决策 1 回退。
pub fn sidebar_tabs(children: Vec<AnyElement>) -> impl IntoElement {
    base_tabs()
        .orientation(Some(nsh_core::geometry::Axis::Vertical))
        .accessibility_label("主导航")
        .indicator_style(|s| {
            s.left(px(0.0))
                .right(px(0.0))
                .rounded(m::radius)
                .bg(t::selection)
        })
        .flex_col()
        .w_full()
        .children(children)
}

fn sidebar_item_core<S, O, C>(
    icon: crate::atoms::IconKind,
    label: &'static str,
    icon_only: C,
    is_sel: S,
    on: O,
    grouped: bool,
) -> impl IntoElement
where
    S: Fn() -> bool + Copy + 'static,
    O: Fn() + Copy + 'static,
    C: Fn() -> bool + Copy + 'static,
{
    // 组内项的选中面由容器 indicator 的滑动 pill 承载（本层不另铺底色，
    // 否则 pill 被盖住、滑动不可见）；组外单项（设置/收起）没有 indicator，
    // 自己的 selection 填充就是选中态。左竖条两边都不再画。
    let tab = base_tab()
        .selected(is_sel)
        .accessibility_label(label)
        .on_press(on)
        .h(px(m::NAV_ITEM_H))
        .w_full()
        .flex_row()
        .items_center()
        .rounded(m::radius)
        .hover(move |s| {
            if grouped || is_sel() {
                s
            } else {
                s.bg(t::hover_fill)
            }
        })
        .active(move |s| {
            if grouped || is_sel() {
                s
            } else {
                s.bg(t::pressed_fill)
            }
        });
    let tab = if grouped {
        tab
    } else {
        tab.bg(move || {
            if is_sel() {
                t::selection()
            } else {
                AdaptiveColor::TRANSPARENT
            }
        })
    };
    tab.child(when(move || !icon_only(), move || view().w(px(10.0))))
        .child(when(icon_only, move || view().flex_1()))
        .child(crate::atoms::icon(icon, 16.0, move || {
            if is_sel() {
                t::brand_ink()
            } else {
                t::ink_tertiary()
            }
        }))
        .child(when(icon_only, move || view().flex_1()))
        .child(when(
            move || !icon_only(),
            move || {
                view()
                    .flex_row()
                    .items_center()
                    .child(view().w(px(m::SPACE_4)))
                    .child(
                        text(label)
                            .text_size(px(f::BODY))
                            .font_family(f::FONT_TEXT)
                            .font_weight(f::W_MEDIUM)
                            .text_color(move || {
                                if is_sel() {
                                    t::brand_ink()
                                } else {
                                    t::ink_secondary()
                                }
                            }),
                    )
            },
        ))
}

/// 侧栏导航项（组外单项：设置、收起/展开）：独立 tab 停靠点。
/// `icon_only` 为真（侧栏收起态）时只剩居中图标，标签不渲染；读屏名
/// 始终由 `accessibility_label` 给全称（收起态标签不在屏上也不能丢）。
pub fn sidebar_item_live<S, O, C>(
    icon: crate::atoms::IconKind,
    label: &'static str,
    icon_only: C,
    is_sel: S,
    on: O,
) -> impl IntoElement
where
    S: Fn() -> bool + Copy + 'static,
    O: Fn() + Copy + 'static,
    C: Fn() -> bool + Copy + 'static,
{
    sidebar_item_core(icon, label, icon_only, is_sel, on, false)
}

/// 侧栏一级目的地（组内项）：须放进 [`sidebar_tabs`] 容器才获得方向键
/// roving 与滑动选中 pill；放容器外退化为独立停靠点（视觉无选中面）。
pub fn sidebar_dest_live<S, O, C>(
    icon: crate::atoms::IconKind,
    label: &'static str,
    icon_only: C,
    is_sel: S,
    on: O,
) -> impl IntoElement
where
    S: Fn() -> bool + Copy + 'static,
    O: Fn() + Copy + 'static,
    C: Fn() -> bool + Copy + 'static,
{
    sidebar_item_core(icon, label, icon_only, is_sel, on, true)
}

// ---- 详情件 --------------------------------------------------------------

pub fn section_label(label: &'static str) -> impl IntoElement {
    view().pb(px(m::SPACE_4)).child(
        text(label)
            .text_size(px(f::CAPTION))
            .font_family(f::FONT_TEXT)
            .font_weight(f::W_MEDIUM)
            .text_color(t::ink_tertiary),
    )
}

/// 内容区居中说明：加载中、读取失败、列表空态共用这一处样式。
/// rules 与 proxies 原先各写一份逐字相同的 `centered`，由此收口。
pub fn centered_message(message: impl Into<SharedString>) -> AnyElement {
    view()
        .flex_1()
        .w_full()
        .items_center()
        .justify_center()
        .child(
            text(message.into())
                .text_size(px(f::CAPTION))
                .font_family(f::FONT_TEXT)
                .text_color(t::ink_secondary),
        )
        .into_element()
}

/// 列表空态：在居中说明之上多一枚图标（规格 §3 Empty 的 icon 槽）；
/// 加载中与失败仍走无图标的 [`centered_message`]，不靠图标区分状态。
pub fn empty_state(message: impl Into<SharedString>) -> AnyElement {
    view()
        .flex_1()
        .w_full()
        .flex_col()
        .items_center()
        .justify_center()
        .child(crate::atoms::icon(
            crate::atoms::IconKind::Info,
            28.0,
            t::ink_disabled,
        ))
        .child(vspacer(10.0))
        .child(
            text(message.into())
                .text_size(px(f::CAPTION))
                .font_family(f::FONT_TEXT)
                .text_color(t::ink_secondary),
        )
        .into_element()
}

/// 键（84 pt，二级墨）+ 值，行高 28。
pub fn kv(
    k: impl IntoReactive<SharedString> + 'static,
    v: impl IntoReactive<SharedString> + 'static,
    mono: bool,
) -> impl IntoElement {
    view()
        .h(px(28.0))
        .flex_row()
        .items_center()
        .child(
            view().w(px(84.0)).child(
                text(k)
                    .text_size(px(f::CAPTION))
                    .font_family(f::FONT_TEXT)
                    .text_color(t::ink_secondary),
            ),
        )
        .child(
            view().flex_1().child(
                text(v)
                    .text_size(px(f::CAPTION))
                    .font_family(if mono { f::FONT_MONO } else { f::FONT_TEXT })
                    .text_color(t::ink),
            ),
        )
}

/// Alert 一档的面：弱底 / 弱边 / 图标 / 墨。
struct AlertFace {
    bg: fn() -> AdaptiveColor,
    border: fn() -> AdaptiveColor,
    icon: crate::atoms::IconKind,
    ink: fn() -> AdaptiveColor,
}

/// 弱底提示（Lobe soft 面）：状态弱底 + 弱边 + 图标 + 标题 / 说明；不做满色背景（B5）。
///
/// 成功 / 告警 / 失败三档走 `eb-*-weak` 弱底与 `eb-border-secondary` 边；中性档保持
/// 控制面。图标是第二编码，状态列的"色 + 形 + 文字"规则不受这里影响。
pub fn alert(
    tone: Tone,
    title: impl IntoReactive<SharedString> + 'static,
    desc: impl IntoReactive<SharedString> + 'static,
) -> impl IntoElement {
    let face = match tone {
        Tone::Neutral => AlertFace {
            bg: t::control_fill,
            border: t::control_stroke,
            icon: crate::atoms::IconKind::Info,
            ink: t::ink_secondary,
        },
        Tone::Success => AlertFace {
            bg: t::success_weak,
            border: t::border_secondary,
            icon: crate::atoms::IconKind::Check,
            ink: t::success,
        },
        Tone::Caution => AlertFace {
            bg: t::caution_weak,
            border: t::border_secondary,
            icon: crate::atoms::IconKind::AlertTriangle,
            ink: t::caution_ink,
        },
        Tone::Critical => AlertFace {
            bg: t::critical_weak,
            border: t::border_secondary,
            icon: crate::atoms::IconKind::X,
            ink: t::critical,
        },
    };
    view()
        .w_full()
        .flex_row()
        .items_start()
        .gap(px(m::SPACE_4))
        .p(px(m::SPACE_5))
        // 圆角唯一真值在主题 `cssVars.theme.radius`（B3）。
        .rounded(move || Length::from(nsh_base::theme().radius))
        .border_1()
        .border_color(face.border)
        .bg(face.bg)
        .child(crate::atoms::icon(face.icon, 14.0, face.ink))
        .child(
            view()
                .flex_1()
                .flex_col()
                .child(
                    text(title)
                        .text_size(px(f::CAPTION))
                        .font_family(f::FONT_TEXT)
                        .text_color(face.ink),
                )
                .child(vspacer(m::SPACE_2))
                .child(
                    text(desc)
                        .text_size(px(f::CAPTION))
                        .font_family(f::FONT_TEXT)
                        .text_color(t::ink_tertiary),
                ),
        )
}

/// 行内错误条：一次写操作失败后停在表格上方，右侧带「关闭」。///
/// 与 `alert` 的差别不是颜色而是**位置与寿命**：它在内容流里（不是浮层），
/// 有明确的关闭入口，且不属于任何一张卡片——用户还没点之前它是空的。
pub fn error_bar<O>(
    title: impl IntoReactive<SharedString> + 'static,
    detail: impl IntoReactive<SharedString> + 'static,
    on_close: O,
) -> impl IntoElement
where
    O: Fn() + Copy + 'static,
{
    view()
        .w_full()
        .mx(px(m::SPACE_6))
        .my(px(m::SPACE_4))
        .flex_row()
        .rounded(m::radius)
        .border_1()
        .border_color(t::control_stroke)
        .bg(t::control_fill)
        .overflow_hidden()
        .child(view().w(px(m::BAR_W)).h_full().bg(t::critical))
        .child(
            view()
                .flex_1()
                .flex_row()
                .items_center()
                .p(px(m::SPACE_5))
                .child(
                    view()
                        .flex_1()
                        .flex_col()
                        .child(
                            text(title)
                                .text_size(px(f::CAPTION))
                                .font_family(f::FONT_TEXT)
                                .text_color(t::critical),
                        )
                        .child(vspacer(m::SPACE_1))
                        .child(
                            text(detail)
                                .text_size(px(f::CAPTION))
                                .font_family(f::FONT_MONO)
                                .text_color(t::ink_secondary),
                        ),
                )
                .child(button_with_ink(
                    "关闭",
                    ButtonVariant::Text,
                    t::ink_tertiary,
                    false,
                    on_close,
                )),
        )
}

// ---- 模态（对话框）-------------------------------------------------------
//
// 抽屉**不是**模态（R-5：无遮罩、点外不关）；对话框是，两者的分界只有一条。
// 平台负责**行为**：`nsh_base::dialog()` 是原生模态层（焦点隔离、Esc → `on_cancel`、
// 读屏按 dialog 播报）；这层负责**长**相：原生模态自己没有底色，遮罩与卡片留在
// 设计系统里，页面只往里塞内容。

/// 铺满整窗的一层遮罩。它**不接管点击**：对话框只有显式按钮与 Esc 两个关闭入口
/// （确认框被误点窗外等于丢操作，那叫不防误触）。
pub fn scrim() -> impl IntoElement {
    view()
        .absolute()
        .top(px(0.0))
        .left(px(0.0))
        .right(px(0.0))
        .bottom(px(0.0))
        .bg(t::scrim)
}

/// 对话框的壳：`width` 宽的卡片，头（标题 + 一句说明）· 体 · 脚三段。
///
/// 用闭包而不是参数列表，与 [`row_shell`] 同一写法：体与脚的内容由页面给，
/// 壳只决定它们的**位置与背板**（居中的卡片、遮罩在它背后一层）。
pub fn dialog_shell<T, S>(
    width: f32,
    title: T,
    note: S,
) -> impl FnOnce(Vec<AnyElement>, Vec<AnyElement>) -> AnyElement
where
    T: IntoReactive<SharedString> + 'static,
    S: IntoReactive<SharedString> + 'static,
{
    move |body: Vec<AnyElement>, footer: Vec<AnyElement>| {
        view()
            .w_full()
            .h_full()
            .flex_col()
            .items_center()
            .justify_center()
            // 遮罩是 `absolute` 的：没有 `relative` 的父级，它就没有可测量的盒子，
            // 一层本该盖满整窗的暗面会整块不见（踩过）。
            .relative()
            .child(scrim())
            .child(
                view()
                    .w(px(width))
                    .max_h(relative(0.9))
                    .flex_col()
                    // 对话框的卡片必须是**实色**：`card()` 是 0.8 的半透明面（页面上的
                    // 卡片压在 `page()` 上正好透一点底色），压在遮罩上就会把底下的表格
                    // 透出来 —— 模态里没有“半透”这回事。
                    .bg(t::layer)
                    .rounded(px(m::OVERLAY_RADIUS))
                    .border_1()
                    .border_color(t::card_stroke)
                    // B4 三档阴影：Modal 走 `shadow_md`（规格 §2），与 Select 的
                    // `shadow_sm` 同色源；此前只落位未接线，弹窗边缘只剩一条发丝线。
                    .shadow_md()
                    .shadow_color(t::shadow_tint())
                    .overflow_hidden()
                    .child(
                        view()
                            .h(px(m::BAR_H))
                            .w_full()
                            .flex_shrink_0()
                            .px(px(m::SPACE_6))
                            .flex_row()
                            .items_center()
                            .border_b_1()
                            .border_color(t::divider)
                            .child(
                                text(title)
                                    .text_size(px(f::BODY))
                                    .font_family(f::FONT_TEXT)
                                    .font_weight(f::W_SEMIBOLD)
                                    .text_color(t::ink),
                            )
                            .child(spacer(m::SPACE_5))
                            .child(
                                text(note)
                                    .text_size(px(f::CAPTION))
                                    .font_family(f::FONT_TEXT)
                                    .text_color(t::ink_tertiary),
                            ),
                    )
                    .child(
                        // 正文按内容高度撑开，只在超过上限时滚动。
                        // 不能用 flex_1 + min_h(0)：卡片没有确定高度，flex_1 会分到 0，
                        // 正文整块塌掉（设置框 / 编辑器只剩标题栏和按钮行）。
                        scroll().w_full().max_h(px(m::DIALOG_BODY_MAX_H)).child(
                            view()
                                .w_full()
                                .p(px(m::SPACE_6))
                                .flex_col()
                                // 字段块间距唯一来源（F1）：编辑器 body 不再靠行盒余量
                                // 隔开，设置/确认框的手工 vspacer 已删。
                                .gap(px(m::SPACE_4))
                                .children(body),
                        ),
                    )
                    .child(
                        view()
                            .h(px(m::BAR_H))
                            .w_full()
                            .flex_shrink_0()
                            .px(px(m::SPACE_6))
                            .flex_row()
                            .items_center()
                            .justify_end()
                            .border_t_1()
                            .border_color(t::divider)
                            .children(footer),
                    )
                    .into_element(),
            )
            .into_element()
    }
}

// 破坏性动作的实心按钮是**全仓唯一一处胭脂填充**（删除环境），定义见
// `forms::destructive_button`；其余“危险”只用文字/描边（`btn_text` + `t::critical`）。
