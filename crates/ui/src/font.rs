//! 字体族与字阶。四个字号，各级只差一档，没有 13 / 15 这种半级。
//!
//! 雅黑是**开发期**的替身：它随 Windows 附带、`Microsoft YaHei UI` 在 125% 缩放下
//! 的度量已实测过（golden 就是按它拍的）。发布版必须换成思源黑体（SIL OFL，
//! 可分发），换字体等于重拍全部 golden —— 这是 D6 的由来。
//!
//! 2026-12-11 探针：NSH 0.9 有原生 `register_font(&[u8])`（`nsh_core::prelude`），
//! 运行时注册字体数据即可被 `font_family` 引用，无需改平台层。但思源黑体全量
//! 可变字体 17.8MB，直接入仓/入 exe 太重，落地前需定子集化流水线（静态实例 +
//! 常用汉字子集 + CI 获取方式），单独立项；在此之前保持雅黑（随 Windows 附带，
//! 无可用性风险），换字体时与 golden 重拍同批做。
//! 2026-12-11 定调：P2 本轮不引入新字体，保留雅黑默认（见设计目录动效清单）。

/// 界面正文族。中文优先，不写 fallback 链：Windows 自带雅黑、macOS 自带苹方，
/// 让平台自己兜住比写一条死链更稳。
pub const FONT_TEXT: &str = "Microsoft YaHei UI";

/// 标题族。当前与正文同族，靠字重与字号拉开层级，不引入第二套字形。
pub const FONT_DISPLAY: &str = "Microsoft YaHei UI";

/// 等宽族：端口、路径、指纹、规则代码块。
pub const FONT_MONO: &str = "Cascadia Mono";

/// 字重档：层级靠字号 + 字重的组合拉开，不靠堆色阶。
/// NSH 的 `font_weight` 只收静态值（不支持随信号求值），所以「选中才加粗」
/// 这类条件字重做不出来；需要强调的标题在调用点直接钉一档。
pub const W_NORMAL: nsh_core::element::FontWeight = nsh_core::element::FontWeight::NORMAL;
/// 500：主导航、主按钮、行名。
pub const W_MEDIUM: nsh_core::element::FontWeight = nsh_core::element::FontWeight::MEDIUM;
/// 600：对话框标题、抽屉头、卡片标题。
pub const W_SEMIBOLD: nsh_core::element::FontWeight = nsh_core::element::FontWeight::SEMIBOLD;

/// 12：表头、单元格、说明、按钮文字。
pub const CAPTION: f32 = 12.0;

/// 14：行名、页签、抽屉标题。
pub const BODY: f32 = 14.0;

/// 16：卡片标题（证书页）。
pub const SUBTITLE: f32 = 16.0;

/// 20：窗口级标题。
pub const TITLE: f32 = 20.0;
