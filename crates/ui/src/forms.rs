//! 表单与按钮的统一样式层。
//!
//! 行为来自 NSH 0.9.0：输入框的 `masked` / `multiline` / `max_length`、
//! 按钮与选择控件的禁用态、键盘焦点和读屏语义都由基座负责；这里只定义
//! envboard 的尺寸、颜色与状态样式。所有颜色都经 [`crate::tokens`] 取用。

pub use nsh_base::SelectItem;
use nsh_base::{
    ButtonElement, CheckboxElement, SelectElement, SelectValue, SwitchElement,
    button as base_button, checkbox as base_checkbox, select as base_select, switch as base_switch,
};
use nsh_core::{
    element::{AdaptiveColor, Input, StyleRefinement, color, input},
    prelude::*,
};

use crate::{font as f, metrics as m, tokens as t};

/// 统一焦点环：只在键盘移动焦点时出现，不占用控件内部空间。
pub(crate) fn focus_ring(style: StyleRefinement) -> StyleRefinement {
    style
        .outline(px(m::FOCUS_RING_W))
        .outline_color(t::brand)
        .outline_offset(px(m::FOCUS_RING_OFFSET))
}

/// 能被 [`form_field`] 标记读屏名称的控件。
///
/// NSH 的原生输入框没有“标签指向输入框”的跨节点关系，因此在设计系统层
/// 显式把字段标签同时设为控件的 accessibility label；视觉标签与读屏名称
/// 不会各写一份后悄悄漂移。
pub trait FormControl: IntoElement + Sized {
    /// 设置读屏名称。由 [`form_field`] 调用，调用方无需重复传标签。
    fn form_label(self, label: SharedString) -> Self;
}

impl FormControl for Input {
    fn form_label(self, label: SharedString) -> Self {
        self.label(label)
    }
}

impl FormControl for SelectElement {
    fn form_label(self, label: SharedString) -> Self {
        self.accessibility_label(label)
    }
}

impl FormControl for CheckboxElement {
    fn form_label(self, label: SharedString) -> Self {
        self.accessibility_label(label)
    }
}

impl FormControl for SwitchElement {
    fn form_label(self, label: SharedString) -> Self {
        self.accessibility_label(label)
    }
}

/// 一个带视觉标签、可选说明与错误文本的字段。
#[derive(Debug)]
pub struct FormField<C> {
    label: SharedString,
    control: C,
    description: Option<SharedString>,
    error: Option<SharedString>,
}

impl<C: FormControl> FormField<C> {
    /// 字段下方的辅助说明。有错误时错误优先，避免同时展示两段竞争注意力的文字。
    pub fn description(mut self, description: impl Into<SharedString>) -> Self {
        self.description = Some(description.into());
        self
    }

    /// 字段下方的错误文本；调用方负责把文案翻译成业务错误。
    pub fn error(mut self, error: impl Into<SharedString>) -> Self {
        self.error = Some(error.into());
        self
    }

    fn support_text(&self) -> Option<(&str, bool)> {
        if let Some(error) = &self.error {
            Some((error.as_str(), true))
        } else {
            self.description
                .as_deref()
                .map(|description| (description, false))
        }
    }
}

impl<C: FormControl> IntoElement for FormField<C> {
    fn into_element(self) -> AnyElement {
        let support = self
            .support_text()
            .map(|(text, is_error)| (text.to_owned(), is_error));
        let mut children = vec![
            text(self.label.clone())
                .text_size(px(f::CAPTION))
                .font_family(f::FONT_TEXT)
                .text_color(t::ink_secondary)
                .into_element(),
            self.control.form_label(self.label).into_element(),
        ];
        if let Some((support, is_error)) = support {
            children.push(
                text(support)
                    .text_size(px(f::CAPTION))
                    .font_family(f::FONT_TEXT)
                    .text_color(if is_error {
                        t::critical
                    } else {
                        t::ink_tertiary
                    })
                    .into_element(),
            );
        }
        view()
            .w_full()
            .flex_col()
            .gap(px(m::FIELD_GAP))
            .children(children)
            .into_element()
    }
}

/// 统一字段壳：标签 + 控件 + 可选说明 / 错误。
pub fn form_field<L, C>(label: L, control: C) -> FormField<C>
where
    L: Into<SharedString>,
    C: FormControl,
{
    FormField {
        label: label.into(),
        control,
        description: None,
        error: None,
    }
}

fn input_base<V, O, P>(value: V, on_change: O, placeholder: P) -> Input
where
    V: IntoReactive<String> + 'static,
    O: Fn(&str) + 'static,
    P: IntoReactive<String> + 'static,
{
    input()
        .value(value)
        .on_change(on_change)
        .placeholder(placeholder)
        .placeholder_color(|| color(t::text_placeholder()))
        .caret_color(|| color(t::brand()))
        .selection_color(|| color(t::selection()))
        .w_full()
        .px(px(12.0))
        .text_size(px(f::CAPTION))
        .font_family(f::FONT_TEXT)
        .text_color(t::ink)
        // 圆角唯一真值在主题 `cssVars.theme.radius`（B3），不再读 Rust 侧遗留常量。
        .rounded(move || Length::from(nsh_base::theme().radius))
        .border_1()
        .border_color(t::control_stroke)
        .bg(t::control_fill)
        .hover(|s| s.border_color(t::control_stroke_strong))
        .focus(|s| s.border_color(t::brand))
        .focus_visible(focus_ring)
        .disabled_style(|s| {
            s.bg(t::page())
                .border_color(t::divider)
                .text_color(t::ink_disabled)
        })
}

/// 单行文本输入框。可继续链式调用 NSH 的 `max_length`、`readonly`、`disabled` 等能力。
pub fn text_input<V, O, P>(value: V, on_change: O, placeholder: P) -> Input
where
    V: IntoReactive<String> + 'static,
    O: Fn(&str) + 'static,
    P: IntoReactive<String> + 'static,
{
    input_base(value, on_change, placeholder).h(px(m::CONTROL_H))
}

/// 子页签共用的搜索框：样式只在 [`text_input`] 里定义一次，这里只钉宽度，
/// 并接住「文本变了就写回信号」这一步，页面不再手写一份 `input()`。
pub fn search_input<P>(placeholder: P, search: nsh_core::element::Signal<String>) -> Input
where
    P: IntoReactive<String> + 'static,
{
    let for_change = search;
    text_input(
        search,
        move |text: &str| for_change.set(text.to_owned()),
        placeholder,
    )
    .w(px(m::SEARCH_W))
}

/// 多行文本输入框，复用 NSH 原生 `multiline` 与内容高度测量。
pub fn multiline_input<V, O, P>(value: V, on_change: O, placeholder: P) -> Input
where
    V: IntoReactive<String> + 'static,
    O: Fn(&str) + 'static,
    P: IntoReactive<String> + 'static,
{
    input_base(value, on_change, placeholder)
        .multiline(true)
        .min_h(px(m::MULTILINE_MIN_H))
        .max_h(px(m::MULTILINE_MAX_H))
}

/// 只读多行口（抓包详情正文回显）：原生 `multiline` + `readonly` + `scrollbar`，
/// 样式与可编辑多行共用 `input_base` 一份；高度由调用方链式钉死，这里不设
/// min/max 高，免得和详情面板的固定高度打架。
pub fn readonly_multiline_input<V>(value: V) -> Input
where
    V: IntoReactive<String> + 'static,
{
    input_base(value, |_| {}, String::new())
        .multiline(true)
        .readonly(true)
        .scrollbar(true)
}

/// 密码 / 凭据输入框，复用 NSH 原生 `masked`；值仍由调用方拥有。
pub fn masked_input<V, O, P>(value: V, on_change: O, placeholder: P) -> Input
where
    V: IntoReactive<String> + 'static,
    O: Fn(&str) + 'static,
    P: IntoReactive<String> + 'static,
{
    text_input(value, on_change, placeholder).masked(true)
}

/// 下拉选择框。`value` 是受控值，`on_change` 只报告用户选择，不另建状态。
pub fn select<I, V, O>(
    items: I,
    value: V,
    on_change: O,
    placeholder: &'static str,
    disabled: impl IntoReactive<bool>,
) -> SelectElement
where
    I: IntoIterator<Item = SelectItem>,
    V: IntoReactive<Option<SharedString>> + 'static,
    O: Fn(&Option<SharedString>) + 'static,
{
    let value = value.into_reactive();
    let items: Vec<SelectItem> = items.into_iter().collect();
    let trigger_items = items.clone();
    let trigger_value = value.clone();
    let trigger = move || {
        let label = trigger_value
            .get()
            .and_then(|selected| {
                trigger_items
                    .iter()
                    .find(|item| item.value == selected)
                    .map(|item| item.title.clone())
            })
            .unwrap_or_else(|| placeholder.into());
        view()
            .w_full()
            .h(px(m::CONTROL_H))
            .px(px(12.0))
            .flex_row()
            .items_center()
            .rounded(move || Length::from(nsh_base::theme().radius))
            .border_1()
            .border_color(t::control_stroke)
            .bg(t::control_fill)
            .hover(|s| s.border_color(t::control_stroke_strong))
            .focus(|s| s.border_color(t::brand))
            .focus_visible(focus_ring)
            .disabled_style(|s| s.opacity(0.55))
            .child(
                text(label)
                    .flex_1()
                    .text_size(px(f::CAPTION))
                    .font_family(f::FONT_TEXT)
                    .text_color(t::ink),
            )
            .child(
                text("▾")
                    .text_size(px(f::CAPTION))
                    .font_family(f::FONT_TEXT)
                    .text_color(t::ink_tertiary),
            )
    };

    base_select()
        .items(items)
        .value(move || SelectValue::from(value.get()))
        .on_change(on_change)
        .placeholder(placeholder)
        .disabled(disabled.into_reactive())
        .trigger(trigger())
        .popup_style(|s| {
            s.p(px(4.0))
                .rounded(px(m::OVERLAY_RADIUS))
                .border_1()
                .border_color(t::card_stroke)
                .bg(t::layer)
                // B4：Select 弹层走 `shadow_sm`，阴影色接 `shadow_tint`；
                // 不再用自绘的 `shadow_md` 降档。
                .shadow_sm()
                .shadow_color(t::shadow_tint())
        })
        .list_style(|s| s.max_h(px(m::SELECT_MAX_H)))
        .item_class(
            "hover:bg-eb-subtle-hover focus:bg-selection focus:text-eb-brand-ink disabled:text-eb-text-disabled",
        )
        .item_style(|s| {
            s.px(px(12.0))
                .py(px(8.0))
                .rounded(m::radius)
                .text_size(px(f::CAPTION))
                .font_family(f::FONT_TEXT)
                .text_color(t::ink)
                .selected(|s| s.bg(t::selection).text_color(t::brand_ink))
        })
}

/// 复选控件。`checked` 与 `on_change` 构成受控值，禁用态由 NSH 阻断激活。
pub fn checkbox<L, C, O>(
    label: L,
    checked: C,
    on_change: O,
    disabled: impl IntoReactive<bool>,
) -> CheckboxElement
where
    L: IntoReactive<SharedString> + 'static,
    C: IntoReactive<bool> + 'static,
    O: Fn(bool) + 'static,
{
    let checked = checked.into_reactive();
    let indicator_checked = checked.clone();
    base_checkbox()
        .checked(checked)
        .disabled(disabled.into_reactive())
        .flex_row()
        .items_center()
        .gap(px(8.0))
        .focus_visible(focus_ring)
        .disabled_style(|s| s.opacity(0.55))
        .indicator_style(|s| {
            s.size(px(16.0))
                .rounded(px(3.0))
                .border_1()
                .border_color(t::control_stroke_strong)
                .bg(t::control_fill)
                .items_center()
                .justify_center()
                .checked(|s| s.bg(t::brand).border_color(t::brand))
        })
        .indicator(when(indicator_checked, || {
            text("✓")
                .text_size(px(12.0))
                .font_family(f::FONT_TEXT)
                .text_color(t::on_brand)
        }))
        .on_change(move |next: &bool| on_change(*next))
        .child(
            text(label)
                .text_size(px(f::CAPTION))
                .font_family(f::FONT_TEXT)
                .text_color(t::ink),
        )
}

/// 开关控件。轨道与滑块都由设计系统绘制，行为仍由 NSH `Switch` 拥有。
pub fn toggle<L, C, O>(
    label: L,
    checked: C,
    on_change: O,
    disabled: impl IntoReactive<bool>,
) -> SwitchElement
where
    L: IntoReactive<SharedString> + 'static,
    C: IntoReactive<bool> + 'static,
    O: Fn(bool) + 'static,
{
    base_switch()
        .checked(checked.into_reactive())
        .disabled(disabled.into_reactive())
        .flex_row()
        .items_center()
        .gap(px(8.0))
        .focus_visible(focus_ring)
        .disabled_style(|s| s.opacity(0.55))
        .track_style(|s| {
            s.relative()
                .w(px(34.0))
                .h(px(20.0))
                .rounded_full()
                .bg(t::control_stroke_strong)
                .checked(|s| s.bg(t::brand))
        })
        .thumb_style(|s| {
            s.absolute()
                .top(px(3.0))
                .left(px(3.0))
                .size(px(14.0))
                .rounded_full()
                .bg(t::on_brand)
                .checked(|s| s.translate_x(px(14.0)))
        })
        .on_change(move |next: &bool| on_change(*next))
        .child(
            text(label)
                .text_size(px(f::CAPTION))
                .font_family(f::FONT_TEXT)
                .text_color(t::ink),
        )
}

/// 按钮的有限变体。页面只能选语义，不传颜色、圆角或字号。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ButtonVariant {
    /// 当前对话框 / 表单的主要提交动作。
    Primary,
    /// 次要动作。
    Secondary,
    /// 破坏性动作。
    Destructive,
    /// 低强调的文字动作。
    Text,
}

/// 统一按钮，包含 hover、pressed、focus-visible 与 disabled 状态。
///
/// 标签、墨色、禁用态都从这里的同一份样式出；页面不再自备按钮构造。
/// 按压 / 禁用 / 读屏角色 / selected·busy 无障碍态归 NSH 原生 `button()`；
/// 原生没有 variant 与 size 枚举，四变体的面、描边与悬停由本层铺在原生按钮的
/// 样式槽上（`hover:` / `active:` / `disabled:`），不另建外壳控件。
pub fn button<L, O>(
    label: L,
    variant: ButtonVariant,
    disabled: impl IntoReactive<bool>,
    on_press: O,
) -> ButtonElement
where
    L: IntoReactive<SharedString> + 'static,
    O: Fn() + 'static,
{
    let default_ink: fn() -> AdaptiveColor = match variant {
        ButtonVariant::Primary | ButtonVariant::Destructive => t::on_brand,
        ButtonVariant::Secondary => t::ink,
        ButtonVariant::Text => t::ink_secondary,
    };
    button_with_ink(label, variant, default_ink, disabled, on_press)
}

/// [`button`] 的墨色可覆盖版：操作列按语义取 `t::critical` / `t::brand_ink` 等角色时
/// 走这里，样式仍只有一份，不另起一套 `btn_text_live`。
pub fn button_with_ink<L, I, O>(
    label: L,
    variant: ButtonVariant,
    ink: I,
    disabled: impl IntoReactive<bool>,
    on_press: O,
) -> ButtonElement
where
    L: IntoReactive<SharedString> + 'static,
    I: Fn() -> AdaptiveColor + Copy + 'static,
    O: Fn() + 'static,
{
    button_with_busy(label, variant, ink, disabled, false, on_press)
}

/// 带忙态的按钮：`busy` 归 NSH 原生 `ButtonProps`（读屏播报忙碌），忙时墨色
/// 走禁用色；重复触发由应用层在动作入口守门拒绝（原生 busy 不吞按压）。
/// 样式与 [`button_with_ink`] 共用一份实现，这里只是多接一根忙态信号。
pub fn button_with_busy<L, I, B, O>(
    label: L,
    variant: ButtonVariant,
    ink: I,
    disabled: impl IntoReactive<bool>,
    busy: B,
    on_press: O,
) -> ButtonElement
where
    L: IntoReactive<SharedString> + 'static,
    I: Fn() -> AdaptiveColor + Copy + 'static,
    B: IntoReactive<bool> + 'static,
    O: Fn() + 'static,
{
    button_core(label, variant, ink, disabled, busy, None, on_press)
}

/// 带图标与忙态的按钮：图标走 `atoms::icon`（标签左侧），墨色与标签同步
/// （忙/禁用时一起走禁用色）。样式仍共用同一份实现。
pub fn button_with_icon<L, I, B, O>(
    label: L,
    variant: ButtonVariant,
    ink: I,
    disabled: impl IntoReactive<bool>,
    busy: B,
    icon: crate::atoms::IconKind,
    on_press: O,
) -> ButtonElement
where
    L: IntoReactive<SharedString> + 'static,
    I: Fn() -> AdaptiveColor + Copy + 'static,
    B: IntoReactive<bool> + 'static,
    O: Fn() + 'static,
{
    button_core(label, variant, ink, disabled, busy, Some(icon), on_press)
}

fn button_core<L, I, B, O>(
    label: L,
    variant: ButtonVariant,
    ink: I,
    disabled: impl IntoReactive<bool>,
    busy: B,
    icon: Option<crate::atoms::IconKind>,
    on_press: O,
) -> ButtonElement
where
    L: IntoReactive<SharedString> + 'static,
    I: Fn() -> AdaptiveColor + Copy + 'static,
    B: IntoReactive<bool> + 'static,
    O: Fn() + 'static,
{
    let disabled = disabled.into_reactive();
    let disabled_ink = disabled.clone();
    let busy = busy.into_reactive();
    let busy_ink = busy.clone();
    let (height, horizontal): (f32, f32) = match variant {
        ButtonVariant::Primary | ButtonVariant::Secondary | ButtonVariant::Destructive => {
            (m::CONTROL_H, 16.0)
        }
        ButtonVariant::Text => (m::CONTROL_H_SM, 8.0),
    };

    let mut button = base_button()
        // 原生 `ButtonProps`：禁用态与读屏角色由基座持有；本族按钮均为按压动作，
        // `busy` 由调用方信号驱动（见 `button_with_busy`）；`selected` 留原生
        // 默认（false），可切换触发器将来再走 `selected_style`。
        .disabled(disabled)
        .busy(busy)
        .h(px(height))
        .px(px(horizontal))
        .flex_row()
        .items_center()
        .justify_center()
        // 圆角唯一真值在主题 `cssVars.theme.radius`（B3），不再读 Rust 侧遗留常量。
        .rounded(move || Length::from(nsh_base::theme().radius))
        .active(|s| s.opacity(0.86))
        .focus_visible(focus_ring)
        .disabled_style(|s| {
            s.bg(t::control_fill)
                .border_color(t::control_stroke)
                .opacity(0.65)
        })
        .on_press(on_press);

    button = match variant {
        ButtonVariant::Primary => button.bg(t::brand).hover(|s| s.bg(t::brand_hover)),
        ButtonVariant::Secondary => button
            .border_1()
            .border_color(t::control_stroke)
            .bg(t::control_fill)
            .hover(|s| s.bg(t::hover_fill)),
        ButtonVariant::Destructive => button.bg(t::critical).hover(|s| s.bg(t::critical_hover)),
        ButtonVariant::Text => button.hover(|s| s.bg(t::hover_fill)),
    };

    if let Some(kind) = icon {
        let icon_disabled = disabled_ink.clone();
        let icon_busy = busy_ink.clone();
        button = button
            .child(crate::atoms::icon(kind, 14.0, move || {
                if icon_disabled.get() || icon_busy.get() {
                    t::ink_disabled()
                } else {
                    ink()
                }
            }))
            .child(view().w(px(6.0)));
    }

    let label_weight = match variant {
        ButtonVariant::Primary | ButtonVariant::Secondary | ButtonVariant::Destructive => {
            f::W_MEDIUM
        }
        ButtonVariant::Text => f::W_NORMAL,
    };
    button.child(
        text(label)
            .text_size(px(f::CAPTION))
            .font_family(f::FONT_TEXT)
            .font_weight(label_weight)
            .text_color(move || {
                if disabled_ink.get() || busy_ink.get() {
                    t::ink_disabled()
                } else {
                    ink()
                }
            }),
    )
}

// 四个语义别名只有转发，没有第二份样式：页面按语义挑名字，改样式只改上面的 button。
pub fn primary_button<L, O>(label: L, on: O) -> ButtonElement
where
    L: IntoReactive<SharedString> + 'static,
    O: Fn() + 'static,
{
    button(label, ButtonVariant::Primary, false, on)
}

pub fn secondary_button<L, O>(label: L, on: O) -> ButtonElement
where
    L: IntoReactive<SharedString> + 'static,
    O: Fn() + 'static,
{
    button(label, ButtonVariant::Secondary, false, on)
}

pub fn destructive_button<L, O>(label: L, on: O) -> ButtonElement
where
    L: IntoReactive<SharedString> + 'static,
    O: Fn() + 'static,
{
    button(label, ButtonVariant::Destructive, false, on)
}

pub fn text_button<L, I, O>(label: L, ink: I, on: O) -> ButtonElement
where
    L: IntoReactive<SharedString> + 'static,
    I: Fn() -> AdaptiveColor + Copy + 'static,
    O: Fn() + 'static,
{
    button_with_ink(label, ButtonVariant::Text, ink, false, on)
}

/// 文字按钮的忙态版（行尾启停）：忙时墨色变灰，重复按压由动作入口守门拒绝。
pub fn text_button_busy<L, I, B, O>(label: L, ink: I, busy: B, on: O) -> ButtonElement
where
    L: IntoReactive<SharedString> + 'static,
    I: Fn() -> AdaptiveColor + Copy + 'static,
    B: IntoReactive<bool> + 'static,
    O: Fn() + 'static,
{
    button_with_busy(label, ButtonVariant::Text, ink, false, busy, on)
}

/// 主按钮的忙态版（安装证书）：活儿等系统确认框，忙态要一直亮到回执回来。
pub fn primary_button_busy<L, B, O>(label: L, busy: B, on: O) -> ButtonElement
where
    L: IntoReactive<SharedString> + 'static,
    B: IntoReactive<bool> + 'static,
    O: Fn() + 'static,
{
    button_with_busy(label, ButtonVariant::Primary, t::on_brand, false, busy, on)
}

// 带图标的语义别名：同样只有转发，图标与忙态都走上面的核心实现。
pub fn primary_button_with_icon<L, O>(
    label: L,
    icon: crate::atoms::IconKind,
    on: O,
) -> ButtonElement
where
    L: IntoReactive<SharedString> + 'static,
    O: Fn() + 'static,
{
    button_with_icon(
        label,
        ButtonVariant::Primary,
        t::on_brand,
        false,
        false,
        icon,
        on,
    )
}

pub fn primary_button_busy_with_icon<L, B, O>(
    label: L,
    icon: crate::atoms::IconKind,
    busy: B,
    on: O,
) -> ButtonElement
where
    L: IntoReactive<SharedString> + 'static,
    B: IntoReactive<bool> + 'static,
    O: Fn() + 'static,
{
    button_with_icon(
        label,
        ButtonVariant::Primary,
        t::on_brand,
        false,
        busy,
        icon,
        on,
    )
}

pub fn secondary_button_with_icon<L, O>(
    label: L,
    icon: crate::atoms::IconKind,
    on: O,
) -> ButtonElement
where
    L: IntoReactive<SharedString> + 'static,
    O: Fn() + 'static,
{
    button_with_icon(
        label,
        ButtonVariant::Secondary,
        t::ink,
        false,
        false,
        icon,
        on,
    )
}

pub fn text_button_with_icon<L, I, O>(
    label: L,
    ink: I,
    icon: crate::atoms::IconKind,
    on: O,
) -> ButtonElement
where
    L: IntoReactive<SharedString> + 'static,
    I: Fn() -> AdaptiveColor + Copy + 'static,
    O: Fn() + 'static,
{
    button_with_icon(label, ButtonVariant::Text, ink, false, false, icon, on)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn form_field_keeps_one_label_and_prefers_error_over_description() {
        let field = form_field("名称", input())
            .description("用于列表显示")
            .error("名称不能为空");
        assert_eq!(field.label, "名称");
        assert_eq!(field.support_text(), Some(("名称不能为空", true)));
    }

    #[test]
    fn form_field_without_error_shows_description() {
        let field = form_field("名称", input()).description("用于列表显示");
        assert_eq!(field.support_text(), Some(("用于列表显示", false)));
    }

    type SelectFactory = fn(
        Vec<SelectItem>,
        fn() -> Option<SharedString>,
        fn(&Option<SharedString>),
        &'static str,
        bool,
    ) -> SelectElement;
    type CheckboxFactory = fn(&'static str, fn() -> bool, fn(bool), bool) -> CheckboxElement;
    type ToggleFactory = fn(&'static str, fn() -> bool, fn(bool), bool) -> SwitchElement;

    #[test]
    fn public_form_controls_keep_nsh_return_types() {
        // 只把函数项 coerce 成函数指针，不在引擎线程外构造带内部 signal 的控件。
        let _: fn(String, fn(&str), &'static str) -> Input = text_input;
        let _: fn(String, fn(&str), &'static str) -> Input = multiline_input;
        let _: fn(String, fn(&str), &'static str) -> Input = masked_input;
        let _: SelectFactory = select;
        let _: CheckboxFactory = checkbox;
        let _: ToggleFactory = toggle;
        let _: fn(&'static str, ButtonVariant, bool, fn()) -> ButtonElement = button;
    }
}
