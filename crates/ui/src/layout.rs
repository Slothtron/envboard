//! 应用外壳的纯布局常量。
//!
//! 这里只放**应用外壳自己决定的几何**（窗口分栏宽度、标题栏/状态条高度、对话框
//! 宽度档），不放任何设计令牌：颜色、字阶、控件高度、圆角、间距全部来自
//! nsh-longbridge 的主题（见 `docs/tokens.md`），要改观感改主题，不改这里。
//!
//! 之所以还留一组合常量：这些是**页面的排版决定**（侧栏多宽、对话框多宽、
//! 列表列多宽），不是设计系统的一部分 —— 库没有、也不该有对应用户可调的令牌。

/// 列表行高。Win11 设置页 32–40；取 36 与库的 `table` lg 行高一致。
pub const ROW_H: f32 = 36.0;

/// 表头高。与库的 `table` md 表头一致。
pub const HEAD_H: f32 = 32.0;

/// 工具条 / 抽屉头 / 抽屉脚高。
pub const BAR_H: f32 = 44.0;

/// 页内详情页签高。
pub const TAB_H: f32 = 36.0;

/// 输入框与按钮的标准高度（默认档，= 库的 `control-height-md`）。
pub const CONTROL_H: f32 = 32.0;

/// 紧凑档：行内 / 紧凑控件。
pub const CONTROL_H_SM: f32 = 26.0;

/// 宽松档：仅弹层表单使用。
pub const CONTROL_H_LG: f32 = 40.0;

/// 内容窗格的页面留白。
pub const PAGE_GAP: f32 = 12.0;

/// 表单标签、控件、说明之间的紧凑间距。
pub const FIELD_GAP: f32 = 4.0;

/// 间距尺度（2 / 4 / 6 / 8 / 12 / 16 / 24 / 32）：间距一律取这里的常量。
pub const SPACE_1: f32 = 2.0;
pub const SPACE_2: f32 = 4.0;
pub const SPACE_3: f32 = 6.0;
pub const SPACE_4: f32 = 8.0;
pub const SPACE_5: f32 = 12.0;
pub const SPACE_6: f32 = 16.0;
pub const SPACE_7: f32 = 24.0;
pub const SPACE_8: f32 = 32.0;

/// 左侧导航栏宽（图标 + 文字档，展开态）。
pub const SIDEBAR_W: f32 = 200.0;

/// 左侧导航栏收起宽（仅图标）。
pub const SIDEBAR_W_SM: f32 = 56.0;

/// 侧栏导航项高。
pub const NAV_ITEM_H: f32 = 36.0;

/// 三个子页签共用的搜索框宽度。
pub const SEARCH_W: f32 = 300.0;

/// 多行输入框的初始最小高度。
pub const MULTILINE_MIN_H: f32 = 72.0;

/// 多行输入框在对话框内允许增长到的最大高度。
pub const MULTILINE_MAX_H: f32 = 160.0;

/// 下拉列表的最大可见高度。
pub const SELECT_MAX_H: f32 = 240.0;

/// 对话框正文的最大高度。
pub const DIALOG_BODY_MAX_H: f32 = 480.0;

/// 键盘焦点环宽度。
pub const FOCUS_RING_W: f32 = 2.0;

/// 键盘焦点环与控件边缘的间距。
pub const FOCUS_RING_OFFSET: f32 = 1.0;

/// 全局状态条高。
pub const STATUS_H: f32 = 28.0;

/// 平台标题栏高（与 `TitleBarOptions::height` 同一个值）。
pub const TITLE_BAR_H: f32 = 40.0;

/// 平台标题栏右侧三个系统按钮的总宽（40 × 3）。
pub const CAPTION_W: f32 = 40.0 * 3.0;

/// 详情抽屉宽。
pub const DRAWER_W: f32 = 480.0;

/// 确认框宽。
pub const DIALOG_W: f32 = 420.0;

/// 设置框宽。
pub const DIALOG_W_LG: f32 = 480.0;

/// 中型编辑框宽（规则编辑器）。
pub const DIALOG_W_MD: f32 = 720.0;

/// 大型编辑框宽（环境编辑器）。
pub const DIALOG_W_XL: f32 = 760.0;

/// 状态形编码的条宽。
pub const BAR_W: f32 = 3.0;
