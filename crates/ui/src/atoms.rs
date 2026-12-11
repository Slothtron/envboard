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
        ] {
            assert!(!paths(kind).is_empty(), "{kind:?} 的路径不应为空");
            assert!(
                paths(kind).contains("currentColor") || !paths(kind).contains("stroke"),
                "{kind:?} 不应在路径里自带颜色（统一走 currentColor）"
            );
        }
    }
}
