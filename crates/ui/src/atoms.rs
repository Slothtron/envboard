//! 自建原子：NSH 没有通用图标元素（命名的只有菜单项的平台符号），这里是
//! 唯一允许自建原子的落点（AGENTS.md §5b）。当前只有一个成员：`icon`。
//!
//! 图标是行内 SVG 标记（24×24 描边视图框，`stroke="currentColor"`），由
//! 原生 `svg()` 元素绘制，颜色跟随调用方给的文本色令牌。路径几何沿用主流
//! 线性图标集（Lucide/Feather）的惯例写法，标记文本本仓自写。

use nsh_core::element::{AdaptiveColor, ImageSrc, svg};
use nsh_core::prelude::*;

/// 设计系统认得的图标种类。只有集合，没有名字字符串：拼错的名字会画出空洞。
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum IconKind {
    Plus,
    Refresh,
    Download,
    Copy,
    Check,
    X,
    Info,
    AlertTriangle,
    Settings,
    Shield,
    Play,
    Square,
    Trash,
    Pencil,
    MoreHorizontal,
    ChevronDown,
    ChevronUp,
    ChevronLeft,
    ChevronRight,
    Lock,
    Search,
    Activity,
    List,
    Network,
}

fn paths(kind: IconKind) -> &'static str {
    match kind {
        IconKind::Plus => r#"<path d="M12 5v14"/><path d="M5 12h14"/>"#,
        IconKind::Refresh => concat!(
            r#"<path d="M3 12a9 9 0 0 1 9-9 9.75 9.75 0 0 1 6.74 2.74L21 8"/>"#,
            r#"<path d="M21 3v5h-5"/>"#,
            r#"<path d="M21 12a9 9 0 0 1-9 9 9.75 9.75 0 0 1-6.74-2.74L3 16"/>"#,
            r#"<path d="M8 16H3v5"/>"#,
        ),
        IconKind::Download => concat!(
            r#"<path d="M21 15v4a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2v-4"/>"#,
            r#"<polyline points="7 10 12 15 17 10"/>"#,
            r#"<line x1="12" x2="12" y1="15" y2="3"/>"#,
        ),
        IconKind::Copy => concat!(
            r#"<rect x="8" y="8" width="14" height="14" rx="2"/>"#,
            r#"<path d="M4 16c-1.1 0-2-.9-2-2V4c0-1.1.9-2 2-2h10c1.1 0 2 .9 2 2v1"/>"#,
        ),
        IconKind::Check => r#"<path d="M20 6 9 17l-5-5"/>"#,
        IconKind::X => r#"<path d="M18 6 6 18"/><path d="m6 6 12 12"/>"#,
        IconKind::Info => concat!(
            r#"<circle cx="12" cy="12" r="10"/>"#,
            r#"<path d="M12 16v-4"/>"#,
            r#"<path d="M12 8h.01"/>"#,
        ),
        IconKind::AlertTriangle => concat!(
            r#"<path d="m21.73 18-8-14a2 2 0 0 0-3.48 0l-8 14A2 2 0 0 0 4 21h16a2 2 0 0 0 1.73-3Z"/>"#,
            r#"<path d="M12 9v4"/>"#,
            r#"<path d="M12 17h.01"/>"#,
        ),
        IconKind::Settings => concat!(
            r#"<path d="M12.22 2h-.44a2 2 0 0 0-2 2v.18a2 2 0 0 1-1 1.73l-.43.25a2 2 0 0 1-2 0l-.15-.08a2 2 0 0 0-2.73.73l-.22.38a2 2 0 0 0 .73 2.73l.15.1a2 2 0 0 1 1 1.72v.51a2 2 0 0 1-1 1.74l-.15.09a2 2 0 0 0-.73 2.73l.22.38a2 2 0 0 0 2.73.73l.15-.08a2 2 0 0 1 2 0l.43.25a2 2 0 0 1 1 1.73V20a2 2 0 0 0 2 2h.44a2 2 0 0 0 2-2v-.18a2 2 0 0 1 1-1.73l.43-.25a2 2 0 0 1 2 0l.15.08a2 2 0 0 0 2.73-.73l.22-.39a2 2 0 0 0-.73-2.73l-.15-.08a2 2 0 0 1-1-1.74v-.5a2 2 0 0 1 1-1.74l.15-.09a2 2 0 0 0 .73-2.73l-.22-.38a2 2 0 0 0-2.73-.73l-.15.08a2 2 0 0 1-2 0l-.43-.25a2 2 0 0 1-1-1.73V4a2 2 0 0 0-2-2z"/>"#,
            r#"<circle cx="12" cy="12" r="3"/>"#,
        ),
        IconKind::Shield => {
            r#"<path d="M20 13c0 5-3.5 7.5-7.66 8.95a1 1 0 0 1-.67-.01C7.5 20.5 4 18 4 13V6a1 1 0 0 1 1-1c2 0 4.5-1.2 6.24-2.72a1.17 1.17 0 0 1 1.52 0C14.51 3.81 17 5 19 5a1 1 0 0 1 1 1z"/>"#
        }
        IconKind::Play => r#"<path d="M6 3 20 12 6 21Z"/>"#,
        IconKind::Square => r#"<rect x="3" y="3" width="18" height="18" rx="2"/>"#,
        IconKind::Trash => concat!(
            r#"<path d="M3 6h18"/>"#,
            r#"<path d="M19 6v14c0 1-1 2-2 2H7c-1 0-2-1-2-2V6"/>"#,
            r#"<path d="M8 6V4c0-1 1-2 2-2h4c1 0 2 1 2 2v2"/>"#,
            r#"<line x1="10" y1="11" x2="10" y2="17"/>"#,
            r#"<line x1="14" y1="11" x2="14" y2="17"/>"#,
        ),
        IconKind::Pencil => concat!(
            r#"<path d="M21.17 6.81a1 1 0 0 0-3.99-3.99L3.84 16.17a2 2 0 0 0-.5.83l-1.32 4.35a.5.5 0 0 0 .62.63l4.35-1.32a2 2 0 0 0 .83-.5z"/>"#,
            r#"<path d="m15 5 4 4"/>"#,
        ),
        IconKind::MoreHorizontal => concat!(
            r#"<circle cx="5" cy="12" r="1"/>"#,
            r#"<circle cx="12" cy="12" r="1"/>"#,
            r#"<circle cx="19" cy="12" r="1"/>"#,
        ),
        IconKind::ChevronDown => r#"<path d="m6 9 6 6 6-6"/>"#,
        IconKind::ChevronUp => r#"<path d="m18 15-6-6-6 6"/>"#,
        IconKind::Lock => concat!(
            r#"<rect x="3" y="11" width="18" height="11" rx="2"/>"#,
            r#"<path d="M7 11V7a5 5 0 0 1 10 0v4"/>"#,
        ),
        IconKind::ChevronLeft => r#"<path d="m15 18-6-6 6-6"/>"#,
        IconKind::ChevronRight => r#"<path d="m9 18 6-6-6-6"/>"#,
        IconKind::Search => concat!(
            r#"<circle cx="11" cy="11" r="8"/>"#,
            r#"<path d="m21 21-4.34-4.34"/>"#,
        ),
        IconKind::Activity => {
            r#"<path d="M22 12h-2.48a2 2 0 0 0-1.93 1.46l-2.35 8.36a.25.25 0 0 1-.48 0L9.24 2.18a.25.25 0 0 0-.48 0l-2.35 8.36A2 2 0 0 1 4.49 12H2"/>"#
        }
        IconKind::List => concat!(
            r#"<line x1="8" y1="6" x2="21" y2="6"/>"#,
            r#"<line x1="8" y1="12" x2="21" y2="12"/>"#,
            r#"<line x1="8" y1="18" x2="21" y2="18"/>"#,
            r#"<line x1="3" y1="6" x2="3.01" y2="6"/>"#,
            r#"<line x1="3" y1="12" x2="3.01" y2="12"/>"#,
            r#"<line x1="3" y1="18" x2="3.01" y2="18"/>"#,
        ),
        IconKind::Network => concat!(
            r#"<rect x="16" y="2" width="6" height="6" rx="1"/>"#,
            r#"<rect x="2" y="16" width="6" height="6" rx="1"/>"#,
            r#"<rect x="9" y="2" width="6" height="6" rx="1"/>"#,
            r#"<path d="M5 16v-3a1 1 0 0 1 1-1h14a1 1 0 0 1 1 1v3"/>"#,
            r#"<path d="M12 12V8"/>"#,
        ),
    }
}

/// 一个图标元素：边长 `size` pt，描边色随 `color` 求值（闭包，主题切换时同步）。
pub fn icon<C>(kind: IconKind, size: f32, color: C) -> impl IntoElement
where
    C: Fn() -> AdaptiveColor + 'static,
{
    let markup = format!(
        concat!(
            r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" "#,
            r#"fill="none" stroke="currentColor" stroke-width="2" "#,
            r#"stroke-linecap="round" stroke-linejoin="round">"#,
            "{}",
            "</svg>"
        ),
        paths(kind)
    );
    svg(ImageSrc::svg_markup(&markup))
        .w(px(size))
        .h(px(size))
        .flex_shrink_0()
        .text_color(color)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_kind_has_paths() {
        for kind in [
            IconKind::Plus,
            IconKind::Refresh,
            IconKind::Download,
            IconKind::Copy,
            IconKind::Check,
            IconKind::X,
            IconKind::Info,
            IconKind::AlertTriangle,
            IconKind::Settings,
            IconKind::Shield,
            IconKind::Play,
            IconKind::Square,
            IconKind::Trash,
            IconKind::Pencil,
            IconKind::MoreHorizontal,
            IconKind::ChevronDown,
            IconKind::ChevronUp,
            IconKind::Lock,
            IconKind::ChevronLeft,
            IconKind::ChevronRight,
            IconKind::Search,
            IconKind::Activity,
            IconKind::List,
            IconKind::Network,
        ] {
            assert!(!paths(kind).is_empty(), "{kind:?} 的路径不应为空");
            assert!(
                paths(kind).contains("currentColor") || !paths(kind).contains("stroke"),
                "{kind:?} 不应在路径里自带颜色（统一走 currentColor）"
            );
        }
    }
}
