//! 应用外壳：页面骨架、标题栏、侧栏、状态条。
//!
//! 这四样 nsh-longbridge 没有对应组件（它不提供 Sidebar / AppShell / Toolbar），
//! 所以由应用自己画。规则：**只读库的令牌**——颜色取 `theme().color(..)`，
//! 尺寸取 `theme().length(..)`，字号取 `TEXT_*`，不出现任何色值或自造尺寸。

use nsh_core::element::View;
use nsh_core::prelude::*;
use nsh_longbridge::IconName;
use nsh_longbridge::foundation::typography::line_height;
use nsh_longbridge::theme::semantic::{
    BACKGROUND, BORDER, CARD, DESTRUCTIVE, FOREGROUND, MUTED_FOREGROUND, PRIMARY, RADIUS_LG,
    RADIUS_MD, SHADOW, SIDEBAR, SIDEBAR_ACCENT, SIDEBAR_BORDER, SIDEBAR_FOREGROUND, SUCCESS,
    TEXT_LG, TEXT_SM, TEXT_XS, WARNING,
};

use crate::layout;

/// 页面骨架：顶部区（工具条 / 页签 / 错误条）+ 内容区。
///
/// 内容区是一张卡片：四周留 `PAGE_GAP`，圆角取库的 `radius-lg`，描边取 `border`，
/// 底色 `background`；窗口底色也是 `background`，靠描边与圆角分层。
pub fn page(top: Vec<AnyElement>, body: Vec<AnyElement>) -> AnyElement {
    frame(top, body, false)
}

/// 需要在内层定位浮层（抓包详情抽屉）的页面用这个版本：`relative` 只加在
/// 内容区，不挪动任何兄弟节点。
pub fn page_relative(top: Vec<AnyElement>, body: Vec<AnyElement>) -> AnyElement {
    frame(top, body, true)
}

fn frame(top: Vec<AnyElement>, body: Vec<AnyElement>, relative: bool) -> AnyElement {
    let t = nsh_longbridge::theme();
    let pane = view()
        .flex_1()
        .mx(px(layout::PAGE_GAP))
        .mb(px(layout::PAGE_GAP))
        .overflow_hidden()
        .rounded(move || t.length(RADIUS_LG))
        .border_1()
        .border_color(move || t.color(BORDER))
        .bg(move || t.color(BACKGROUND))
        .children(body);
    let pane = if relative { pane.relative() } else { pane };
    view()
        .flex_1()
        .w_full()
        .h_full()
        .flex_col()
        .children(top)
        .child(pane)
        .into_element()
}

/// 工具条：一行，高 44，左右内边距 16，垂直居中。
pub fn toolbar(children: Vec<AnyElement>) -> impl IntoElement {
    view()
        .h(px(44.0))
        .w_full()
        .px(px(16.0))
        .flex_row()
        .items_center()
        .gap(px(8.0))
        .children(children)
}

/// 页内小标题（分组名、字段组名）：`text-xs` + 次级墨色。
pub fn section_label(label: impl Into<SharedString>) -> impl IntoElement {
    let t = nsh_longbridge::theme();
    text(label.into())
        .text_size(move || t.length(TEXT_XS))
        .line_height(move || nsh_core::LineHeight::from(line_height(t.length(TEXT_XS))))
        .text_color(move || t.color(MUTED_FOREGROUND))
}

/// 正文文字：`text-sm` + 主墨色。`tone` 用库的语义色令牌。
pub fn body_text(label: impl Into<SharedString>) -> impl IntoElement {
    let t = nsh_longbridge::theme();
    text(label.into())
        .text_size(move || t.length(TEXT_SM))
        .line_height(move || nsh_core::LineHeight::from(line_height(t.length(TEXT_SM))))
        .text_color(move || t.color(FOREGROUND))
}

// ---- 侧栏 ----------------------------------------------------------------
//
// 库没有 Sidebar 组件，所以导航项是库的 `Button`（ghost / selected /
// icon_only），配色用 `sidebar-*` 语义令牌。方向键漫游与选中态由 `Tabs`
// 承担的结构已经退场：现在是六个独立按钮，键盘按 Tab 逐个到达。

/// 侧栏导航项：图标 + 文字（收起时仅图标 + tooltip）。
pub struct NavItem {
    pub icon: IconName,
    pub label: &'static str,
    pub selected: bool,
    pub on_press: Box<dyn Fn() + 'static>,
}

/// 侧栏容器，纵向排列导航项与分组标题。
pub fn sidebar(children: Vec<AnyElement>, collapsed: bool) -> View {
    let t = nsh_longbridge::theme();
    view()
        .w(px(if collapsed {
            layout::SIDEBAR_W_SM
        } else {
            layout::SIDEBAR_W
        }))
        .flex_shrink_0()
        .flex_col()
        .px(px(8.0))
        .pt(px(12.0))
        .pb(px(8.0))
        .border_r_1()
        .border_color(move || t.color(SIDEBAR_BORDER))
        .bg(move || t.color(SIDEBAR))
        .children(children)
}

/// 一个导航目的地。
pub fn nav_item(item: NavItem, collapsed: bool) -> AnyElement {
    use nsh_longbridge::{ButtonVariant, button, tooltip};
    let NavItem {
        icon,
        label,
        selected,
        on_press,
    } = item;
    let mut b = button()
        .variant(ButtonVariant::Ghost)
        .selected(selected)
        .icon(icon)
        .on_press(move |_: &_| on_press());
    if collapsed {
        b = b
            .icon_only(true)
            .accessibility_label(label)
            .w_full()
            .justify_center();
    } else {
        b = b.child(label).w_full().justify_start();
    }
    let t = nsh_longbridge::theme();
    let el = b
        .text_color(move || {
            if selected {
                t.color(SIDEBAR_ACCENT)
            } else {
                t.color(SIDEBAR_FOREGROUND)
            }
        })
        .into_element();
    if collapsed {
        tooltip().child(label).child(el).into_element()
    } else {
        el
    }
}

/// 侧栏里的分组标题（"环境" / "工具"）。
pub fn nav_group_label(label: &'static str) -> AnyElement {
    let t = nsh_longbridge::theme();
    view()
        .px(px(10.0))
        .py(px(6.0))
        .child(
            text(label)
                .text_size(move || t.length(TEXT_XS))
                .text_color(move || t.color(MUTED_FOREGROUND)),
        )
        .into_element()
}

// ---- 状态条 --------------------------------------------------------------

/// 全局状态条：只留「需要人处理的信息」。
pub fn status_bar(children: Vec<AnyElement>) -> impl IntoElement {
    let t = nsh_longbridge::theme();
    view()
        .h(px(layout::STATUS_H))
        .w_full()
        .flex_row()
        .items_center()
        .px(px(14.0))
        .gap(px(8.0))
        .border_t_1()
        .border_color(move || t.color(BORDER))
        .bg(move || t.color(BACKGROUND))
        .children(children)
}

/// 状态条 / 表头一类的次要文字。
pub fn muted_text(label: impl IntoReactive<SharedString> + 'static) -> impl IntoElement {
    let t = nsh_longbridge::theme();
    text(label)
        .text_size(move || t.length(TEXT_XS))
        .text_color(move || t.color(MUTED_FOREGROUND))
}

/// 等宽字族：主题的 `font-mono` 种子；没设就用平台默认等宽。
fn font_mono() -> SharedString {
    let tokens = nsh_core::element::tokens();
    tokens
        .font("font-mono")
        .map(|f| SharedString::from(f.to_string()))
        .unwrap_or_else(|| SharedString::from(FONT_MONO))
}

// ---- 表格与内联文本 ------------------------------------------------------
//
// 这些只是把库的令牌套到「库没有组件的那几个位置」：表格单元格里的
// 次要文字、等宽文字、包一层便于在 DataTable 的 `render_cell` 里返回。

/// 主墨色的正文单元格。
pub fn body_cell(label: impl Into<SharedString>) -> AnyElement {
    let t = nsh_longbridge::theme();
    text(label.into())
        .text_size(move || t.length(TEXT_SM))
        .text_color(move || t.color(FOREGROUND))
        .into_element()
}

/// 次要墨色的单元格（规则、状态原因这类辅助列）。
pub fn muted_cell(label: impl Into<SharedString>) -> AnyElement {
    let t = nsh_longbridge::theme();
    text(label.into())
        .text_size(move || t.length(TEXT_SM))
        .text_color(move || t.color(MUTED_FOREGROUND))
        .into_element()
}

/// 等宽单元格：端口、路径、指纹、规则代码。
pub fn mono_cell(label: impl Into<SharedString>) -> AnyElement {
    let t = nsh_longbridge::theme();
    text(label.into())
        .text_size(move || t.length(TEXT_SM))
        .font_family(font_mono)
        .text_color(move || t.color(FOREGROUND))
        .into_element()
}

/// 等宽正文（抽屉里的代理地址这类）。
pub fn mono_text(label: impl Into<SharedString>) -> AnyElement {
    mono_cell(label)
}

/// 把任意元素包成一个占满单元格的容器（徽标、圆点这类非文字内容）。
pub fn cell_wrap(content: impl IntoElement) -> AnyElement {
    view()
        .flex_row()
        .items_center()
        .child(content)
        .into_element()
}

/// 卡片 / 抽屉头的标题字。
pub fn title_text(label: impl Into<SharedString>) -> AnyElement {
    let t = nsh_longbridge::theme();
    text(label.into())
        .text_size(move || t.length(TEXT_LG))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(move || t.color(FOREGROUND))
        .into_element()
}

/// 行内错误条：一行 `code · message` + 「关闭」。
pub fn error_bar(
    title: impl Into<SharedString>,
    line: String,
    on_close: impl Fn() + 'static,
) -> AnyElement {
    let t = nsh_longbridge::theme();
    view()
        .w_full()
        .mx(px(layout::PAGE_GAP))
        .mb(px(8.0))
        .px(px(12.0))
        .py(px(8.0))
        .flex_row()
        .items_center()
        .gap(px(12.0))
        .rounded(move || t.length(RADIUS_MD))
        .border_1()
        .border_color(move || t.color(DESTRUCTIVE))
        .child(
            text(title.into())
                .text_size(move || t.length(TEXT_SM))
                .font_weight(FontWeight::MEDIUM)
                .text_color(move || t.color(DESTRUCTIVE)),
        )
        .child(
            text(line)
                .text_size(move || t.length(TEXT_XS))
                .text_color(move || t.color(MUTED_FOREGROUND))
                .flex_1(),
        )
        .child(
            nsh_longbridge::button()
                .variant(nsh_longbridge::ButtonVariant::Ghost)
                .size(nsh_longbridge::Size::Sm)
                .on_press(move |_: &_| on_close())
                .child("关闭"),
        )
        .into_element()
}

/// 居中一行说明（加载中 / 读取失败）。
pub fn centered_message(message: impl Into<SharedString>) -> AnyElement {
    let t = nsh_longbridge::theme();
    view()
        .w_full()
        .h_full()
        .items_center()
        .justify_center()
        .child(
            text(message.into())
                .text_size(move || t.length(TEXT_SM))
                .text_color(move || t.color(MUTED_FOREGROUND)),
        )
        .into_element()
}

/// 空态：一句话 + 可选的动作由调用方再包一层 `empty()` 的 part。
/// 这里给最常用的一行版本（没有动作、没有图标）。
pub fn empty_state(message: impl Into<SharedString>) -> AnyElement {
    nsh_longbridge::empty()
        .child(
            nsh_longbridge::empty_header()
                .child(nsh_longbridge::empty_title().child(message.into())),
        )
        .into_element()
}

// ---- 语义访问器 ----------------------------------------------------------
//
// 页面仍然要画一部分自己的文字与线条（表格单元格、说明行、状态条）。这些
// 函数只是把 longbridge 的语义令牌按角色重新命名，**不含任何色值**：
// 观感全部由主题决定，换主题就换这些函数的输出。

/// 主墨色。
pub fn ink() -> AdaptiveColor {
    nsh_longbridge::theme().color(FOREGROUND)
}

/// 次要墨色（说明、辅助列）。
pub fn ink_muted() -> AdaptiveColor {
    nsh_longbridge::theme().color(MUTED_FOREGROUND)
}

/// 发丝分隔线。
pub fn divider() -> AdaptiveColor {
    nsh_longbridge::theme().color(BORDER)
}

/// 失败 / 破坏性动作的颜色。
pub fn critical() -> AdaptiveColor {
    nsh_longbridge::theme().color(DESTRUCTIVE)
}

/// 告警（琥珀）作**文字**时的颜色。
pub fn caution_ink() -> AdaptiveColor {
    nsh_longbridge::theme().color(WARNING)
}

/// 成功（绿）作文字时的颜色。
pub fn success_ink() -> AdaptiveColor {
    nsh_longbridge::theme().color(SUCCESS)
}

/// 品牌色作**文字**时（库的 `primary`）。
pub fn brand_ink() -> AdaptiveColor {
    nsh_longbridge::theme().color(PRIMARY)
}

/// 浮层投影的颜色。
pub fn shadow_color() -> AdaptiveColor {
    nsh_longbridge::theme().color(SHADOW)
}

/// 带品牌色的表单控件圆角（= 主题 `radius-md`）。
pub fn radius() -> Points {
    nsh_longbridge::theme().length(RADIUS_MD)
}

/// 浮层的圆角（= 主题 `radius-lg`）。
pub fn radius_lg() -> Points {
    nsh_longbridge::theme().length(RADIUS_LG)
}

/// 水平空隙（纯布局，不是设计令牌）。
pub fn spacer(w: f32) -> impl IntoElement {
    view().w(px(w))
}

/// 垂直空隙（纯布局，不是设计令牌）。
pub fn vspacer(h: f32) -> impl IntoElement {
    view().h(px(h))
}

/// 表格单元格：`text-sm` + 指定墨色，单行省略。
pub fn cell_with(
    label: impl IntoReactive<SharedString> + 'static,
    width: f32,
    mono: bool,
    color: impl Fn() -> AdaptiveColor + Copy + 'static,
) -> AnyElement {
    let t = nsh_longbridge::theme();
    let cell = text(label)
        .flex_1()
        .truncate()
        .text_size(move || t.length(TEXT_SM))
        .text_color(color);
    let cell = if mono {
        cell.font_family(font_mono)
    } else {
        cell
    };
    view()
        .w(px(width))
        .h(px(crate::layout::ROW_H))
        .flex_row()
        .items_center()
        .pl(px(12.0))
        .overflow_hidden()
        .child(cell)
        .into_element()
}

/// 吃掉剩余宽度的单元格（路径、名称列）。
pub fn cell_grow(
    label: impl IntoReactive<SharedString> + 'static,
    mono: bool,
    color: impl Fn() -> AdaptiveColor + Copy + 'static,
) -> AnyElement {
    let t = nsh_longbridge::theme();
    let cell = text(label)
        .flex_1()
        .truncate()
        .text_size(move || t.length(TEXT_SM))
        .text_color(color);
    let cell = if mono {
        cell.font_family(font_mono)
    } else {
        cell
    };
    view()
        .flex_1()
        .h(px(crate::layout::ROW_H))
        .flex_row()
        .items_center()
        .pl(px(12.0))
        .overflow_hidden()
        .child(cell)
        .into_element()
}

// ---- 字阶常量（点的值） --------------------------------------------------
//
// 库把字号放在主题里（`text-xs` 12 / `text-sm` 14 / …）。页面里少数地方需要
// 一个**编译期常量**去做算数（行高推导、pxg 布局），这里给出与库默认主题一致的
// 点数；它们只用于布局算术，绘制时的字号仍走令牌。

/// `text-xs` 的默认点数（12）。
pub const TEXT_XS_PT: f32 = 12.0;
/// `text-sm` 的默认点数（14）。
pub const TEXT_SM_PT: f32 = 14.0;
/// `text-base` 的默认点数（16）。
pub const TEXT_BASE_PT: f32 = 16.0;
/// `text-xl` 的默认点数（20）。
pub const TEXT_XL_PT: f32 = 20.0;

/// 正文族：库的默认主题不写 `font-sans`，即平台默认字体（`system-ui`）。
pub const FONT_SANS: &str = "system-ui";

/// 等宽族：库的默认主题不写 `font-mono`，即平台等宽（`monospace`）。
pub const FONT_MONO: &str = "monospace";

/// 窗口 / 页面底色（库的 `background`）。
pub fn page_bg() -> AdaptiveColor {
    nsh_longbridge::theme().color(BACKGROUND)
}

/// 卡片 / 列表 / 表头底色（库的 `card`）。
pub fn layer_bg() -> AdaptiveColor {
    nsh_longbridge::theme().color(CARD)
}

/// 一行「名称 : 值」。等宽值用于路径、指纹这类机器可读的字段。
pub fn kv(label: &'static str, value: String, mono: bool) -> AnyElement {
    let t = nsh_longbridge::theme();
    let value_text = text(value)
        .text_size(move || t.length(TEXT_SM))
        .text_color(move || t.color(FOREGROUND));
    let value_text = if mono {
        value_text.font_family(font_mono)
    } else {
        value_text
    };
    view()
        .flex_row()
        .items_center()
        .gap(px(8.0))
        .py(px(2.0))
        .child(
            text(label)
                .text_size(move || t.length(TEXT_XS))
                .text_color(move || t.color(MUTED_FOREGROUND)),
        )
        .child(value_text)
        .into_element()
}
