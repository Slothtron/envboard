//! 几何：行高、档位高、抽屉宽。全部是 `const`，因为有三处要用它们**算数**：
//! 页面里的 `px()`、原语的固定高度、以及 golden 断言里的期望行格子。
//!
//! 刻意不做成主题令牌：NSH 的令牌是填充与描边（`Theme::number()` 也能放数字，
//! 但那样密度档就成了运行时可变），而密度是要被 D1 断言钉死的东西。
//! 真要出密度档了，再把这里换成 `fn` 从 `theme().number()` 取，调用点不用动。
//!
//! 列宽**不在**这里：列宽是页面的排版决定（见 `crates/app/nsh/src/pages.rs`）。

/// 列表行高。Win11 设置页 32–40；旧 33 在 12px 字下显得挤，取 36。
pub const ROW_H: f32 = 36.0;

/// 表头高。
pub const HEAD_H: f32 = 32.0;

/// 工具条 / 抽屉头 / 抽屉脚高。
pub const BAR_H: f32 = 44.0;

/// 页内详情页签高（抓包请求/响应切换；主导航已改侧栏，不再用此档）。
pub const TAB_H: f32 = 36.0;

/// 输入框与按钮的标准高度（默认档）。
pub const CONTROL_H: f32 = 32.0;

/// 紧凑档：行内 / 紧凑控件（文字按钮、行内开关、筛选片等）。
pub const CONTROL_H_SM: f32 = 26.0;

/// 内容窗格的页面留白：卡片四周各让这么多，页面底色由 `page` 透出。
pub const PAGE_GAP: f32 = 12.0;

/// 左侧导航栏宽（图标 + 文字档，展开态）。最小窗宽 1120 下内容列
/// 还有约 900，表格固定列（734）仍放得下（见侧栏方案 §6）。
pub const SIDEBAR_W: f32 = 200.0;

/// 左侧导航栏收起宽（仅图标）：内边距 8×2 + 左条 3 + 图标 16 + 居中余量。
pub const SIDEBAR_W_SM: f32 = 56.0;

/// 侧栏导航项高，与列表行同高。
pub const NAV_ITEM_H: f32 = 36.0;

/// 宽松档：仅弹层表单使用，不进列表行与工具条。
pub const CONTROL_H_LG: f32 = 40.0;

/// 表单标签、控件、说明之间的紧凑间距。
pub const FIELD_GAP: f32 = 4.0;

/// 间距尺度（采纳 locus `shell/scale.rs` 的 S1..S8，值同义同值）：间距一律取
/// 这里的常量，不写裸 `px(12.0)`。取值：2 / 4 / 6 / 8 / 12 / 16 / 24 / 32。
///
/// 语义速查：`SPACE_1` 发丝级间隙、`SPACE_2` 紧凑间隙、`SPACE_3` 控件内间隙、
/// `SPACE_4` 默认间隙 / 输入框横内边距、`SPACE_5` 节与行间隙 / 卡片内边距、
/// `SPACE_6` 面板与对话框内边距、`SPACE_7` 页面段间隙、`SPACE_8` 页面外留白。
/// 迁移纪律同 locus：逐文件替换、值恒等才换，不做大爆炸替换；页面侧字面量
/// 随页面逐个迁移到这里。字形尺寸、图标边长、状态点直径这类结构尺寸不是
/// 间距，不进这组常量。
pub const SPACE_1: f32 = 2.0;
pub const SPACE_2: f32 = 4.0;
pub const SPACE_3: f32 = 6.0;
pub const SPACE_4: f32 = 8.0;
pub const SPACE_5: f32 = 12.0;
pub const SPACE_6: f32 = 16.0;
pub const SPACE_7: f32 = 24.0;
pub const SPACE_8: f32 = 32.0;

/// 三个子页签共用的搜索框宽度。
pub const SEARCH_W: f32 = 300.0;

/// 多行输入框的初始最小高度。
pub const MULTILINE_MIN_H: f32 = 72.0;

/// 多行输入框在对话框内允许增长到的最大高度。
pub const MULTILINE_MAX_H: f32 = 160.0;

/// 下拉列表的最大可见高度，超出后由 NSH 原生滚动。
pub const SELECT_MAX_H: f32 = 240.0;

/// 对话框正文的最大高度；头部与脚部保持固定，正文独立滚动。
pub const DIALOG_BODY_MAX_H: f32 = 480.0;

/// 键盘焦点环宽度。
pub const FOCUS_RING_W: f32 = 2.0;

/// 键盘焦点环与控件边缘的间距。
pub const FOCUS_RING_OFFSET: f32 = 1.0;

/// 全局状态条高。只此一条，页面不许再各画一条。
pub const STATUS_H: f32 = 28.0;

/// 平台标题栏高（与 `TitleBarOptions::height` 同一个值）。
pub const TITLE_BAR_H: f32 = 40.0;

/// 平台标题栏右侧三个系统按钮的总宽（40 × 3）。
pub const CAPTION_W: f32 = 40.0 * 3.0;

// 控件圆角没有 Rust 侧常量：唯一真值在主题 `cssVars.theme.radius`，
// 经本文件的 `radius()` 取（原 P0 遗留的 4px 常量已删，白名单只剩浮层覆盖）。
// 放在这里而不是 `tokens`：圆角是几何不是颜色，`tokens` 的取色函数与
// 33 个语义角色一一对应，不能混入非颜色的取口。
use nsh_base::theme;
use nsh_core::element::Length;

/// 控件圆角的唯一取口：读主题的 `radius`（8px），随浅/深主题一起换。
pub fn radius() -> Length {
    Length::from(theme().radius)
}

/// 显式偏离白名单：Modal / Drawer / 内容卡片的 12px 覆盖。圆角真值是主题
/// `cssVars.theme.radius`（8px），本常量只服务这几处显式覆盖，不得再扩散。
pub const OVERLAY_RADIUS: f32 = 12.0;

// 阴影三档映射（B4）：Select 弹层已接 `shadow_sm`，Modal / Drawer /
// 详情面板已接 `shadow_md`，调用点统一配 `shadow_color(t::shadow_tint())`。
// - Tooltip：`shadow_xs`；
// - Popover / Menu / Select 弹层：`shadow_sm`；
// - Modal / Drawer / Toast：`shadow_md`。
// 阴影颜色统一配 `shadow_color(t::shadow_tint)`；卡片 / 表格 / 列表行 / 工具条
// 零阴影。不自定义阴影曲线（D4：只用 nsh-core 预设三档）。
//
// 动效选型（清单见 `crates/ui/design/motion-inventory.md`）：模态进场走原生
// `ModalAnimation::Fade`（不用默认 `Slide`——桌面对话框不该从底下滑上来）；
// 时长与缓动归 NSH 原生，应用层不另立时长常量，免得和原生节奏对不齐。
// 抽屉滑入与指示器弹簧待原生 dock/sheet 迁移探针后一并接入，见清单的待办行。

/// 详情抽屉宽。可拖 420–640，默认 480（440 时抽屉脚五键会溢出右缘）。
pub const DRAWER_W: f32 = 480.0;

/// 确认框宽（一句话 + 两个按钮，再宽就是空白的行）。
pub const DIALOG_W: f32 = 420.0;

/// 设置框宽（放得下三档外观与版本行）。
pub const DIALOG_W_LG: f32 = 480.0;

/// 中型编辑框宽（规则编辑器：名称 + 正文多行框）。对话框宽四档：
/// 420 确认 / 480 设置 / 720 规则 / 760 环境（采纳 locus 三档宽的同款分档纪律）。
pub const DIALOG_W_MD: f32 = 720.0;

/// 大型编辑框宽（环境编辑器：字段最多的一块）。
pub const DIALOG_W_XL: f32 = 760.0;

/// 状态形编码的条宽（选中 3 pt 竖条、告警 3 pt 横条都用它）。
pub const BAR_W: f32 = 3.0;
