//! `envboard-ui` —— 应用外壳（chrome）：页面骨架、侧栏、标题栏、状态条，
//! 以及页面之间重复出现的复合结构。
//!
//! **观感不在这里。** 颜色、字阶、控件高度、圆角、间距、动效全部来自
//! [nsh-longbridge](https://github.com/longbridge/nsh-longbridge)：本 crate 只是它的
//! 组合层。规则（`AGENTS.md` §5b）：
//!
//! - 库里有的组件一律直接用库的，不包装、不改名、不重写行为；
//! - 库没有的（侧栏、标题栏、状态条、页骨架）才在这里自己画；
//! - 自己画的也只读库的令牌（`theme().color(..)` / `theme().length(..)`），
//!   不写裸色值；应用自己的排版常量在 [`layout`]。
//!
//! 这个 crate 的边界靠 Cargo 守：没有任何 `envboard-*` 业务依赖，所以这里读不到
//! 实例列表、调不到门面 —— 业务词汇在 `crates/app/nsh`。

pub mod chrome;
pub mod layout;

/// 主题的唯一源：**nsh-longbridge 的默认设计**（`themes/default.json`，由库的
/// `default_theme_json()` 生成：`neutral` 中性色板 + 库的全部组件令牌）。
/// 宿主用 `Theme::from_json(envboard_ui::THEME_JSON)` 取用。
///
/// 换观感只换这一个文件；本 crate 的代码不含任何色值，换主题不改代码。
pub const THEME_JSON: &str = include_str!("../themes/default.json");
