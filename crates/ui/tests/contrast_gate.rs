//! 对比度守门（采纳 locus `util/colors.rs` 的做法）：文字角色对表面的
//! WCAG 对比度下限钉在测试里，改主题色时比现在更差即红。
//!
//! 解析自己做（同 `tokens_match` 纪律）：不借被测代码的解析器，主题解析坏了
//! 测试不会跟着一起坏。颜色带 alpha 的（如 `eb-*-weak` 八分透明弱底、
//! `eb-page` 的半透明面）先按 alpha 合成到其下垫面再比。
//!
//! 下限统一 4.5（WCAG AA 正文）。2026-12-17 曾有三处低于 4.5 的弱底对
//! （浅色三级文字在页底 4.16、critical 在其弱底 4.28/4.39、浅色
//! `muted-foreground` 在 `muted` 上 4.12），已修色达标（浅三级字
//! `#71717a→#66666f`、浅 critical `#dc2626→#d11f1f`、深 critical
//! `#f87171→#f98080`，弱底同步换基）并随 golden 重拍验收；再改色
//! 低于 4.5 即红。注意 `eb-success` 在其弱底上仅 4.52（浅），在边缘
//! 上，动 success 前先看这条。
//!
//! 豁免（不进表）：`eb-caution-dot` 只作状态点的色不作文字（`Tone::dot`
//! 注释为据，浅色对层 3.19）；`eb-text-disabled` / `eb-text-placeholder`
//! 是装饰性弱色（同 locus `tx5` 的定位）。

use std::collections::BTreeMap;

#[derive(Clone, Copy)]
struct Rgba {
    rgb: [u8; 3],
    alpha: f32,
}

fn parse_hex(s: &str) -> Rgba {
    let hex = s.trim().trim_start_matches('#');
    let byte = |i: usize| u8::from_str_radix(&hex[i..i + 2], 16).expect("主题颜色应为合法 hex");
    Rgba {
        rgb: [byte(0), byte(2), byte(4)],
        alpha: if hex.len() == 8 {
            byte(6) as f32 / 255.0
        } else {
            1.0
        },
    }
}

/// 把（可能带 alpha 的）前景合成到不透明垫面上。
fn composite(fg: Rgba, bg: [u8; 3]) -> [u8; 3] {
    let mut out = [0u8; 3];
    for i in 0..3 {
        out[i] = (fg.rgb[i] as f32 * fg.alpha + bg[i] as f32 * (1.0 - fg.alpha)).round() as u8;
    }
    out
}

fn luminance(rgb: [u8; 3]) -> f64 {
    let chan = |v: u8| {
        let v = v as f64 / 255.0;
        if v <= 0.04045 {
            v / 12.92
        } else {
            ((v + 0.055) / 1.055).powf(2.4)
        }
    };
    0.2126 * chan(rgb[0]) + 0.7152 * chan(rgb[1]) + 0.0722 * chan(rgb[2])
}

fn contrast(fg: Rgba, bg: [u8; 3]) -> f64 {
    let fg = composite(fg, bg);
    let (a, b) = (luminance(fg), luminance(bg));
    let (hi, lo) = if a >= b { (a, b) } else { (b, a) };
    (hi + 0.05) / (lo + 0.05)
}

fn mode_map(root: &serde_json::Value, mode: &str) -> BTreeMap<String, Rgba> {
    let obj = root["cssVars"][mode]
        .as_object()
        .unwrap_or_else(|| panic!("主题缺 cssVars.{mode}"));
    obj.iter()
        .map(|(k, v)| {
            (
                k.clone(),
                parse_hex(v.as_str().unwrap_or_else(|| panic!("{k} 应为颜色字符串"))),
            )
        })
        .collect()
}

#[test]
fn text_roles_meet_contrast_floors_on_their_surfaces() {
    let root: serde_json::Value =
        serde_json::from_str(envboard_ui::THEME_JSON).expect("主题 JSON 应可解析");
    let mut failures: Vec<String> = Vec::new();

    for mode in ["light", "dark"] {
        let colors = mode_map(&root, mode);
        let get = |key: &str| -> Rgba {
            *colors
                .get(key)
                .unwrap_or_else(|| panic!("{mode} 缺颜色键 {key}"))
        };
        let bg_rgb = get("background").rgb;
        let layer = composite(get("eb-layer"), bg_rgb);
        let page = composite(get("eb-page"), bg_rgb);
        // 弱底是八分透明面，实际垫层复合在 layer 上（alert/error_bar 的宿主面）。
        let weak = |key: &str| composite(get(key), layer);

        // (文字键, 垫面名, 垫面色, 下限)
        let mut pairs: Vec<(&str, &str, [u8; 3], f64)> = vec![
            ("foreground", "background", bg_rgb, 4.5),
            ("eb-text-primary", "eb-layer", layer, 4.5),
            ("eb-text-primary", "eb-page", page, 4.5),
            ("eb-text-secondary", "eb-layer", layer, 4.5),
            ("eb-text-secondary", "eb-page", page, 4.5),
            ("eb-text-tertiary", "eb-layer", layer, 4.5),
            ("eb-brand-ink", "eb-layer", layer, 4.5),
            ("eb-caution", "eb-layer", layer, 4.5),
            ("eb-critical", "eb-layer", layer, 4.5),
            ("eb-success", "eb-layer", layer, 4.5),
            ("eb-on-brand", "eb-brand", get("eb-brand").rgb, 4.5),
        ];
        // 弱底对同为 4.5（2026-12-17 修色后全体达标，见文件头）。
        pairs.extend([
            ("eb-text-tertiary", "eb-page", page, 4.5),
            (
                "eb-critical",
                "eb-critical-weak",
                weak("eb-critical-weak"),
                4.5,
            ),
            (
                "eb-caution",
                "eb-caution-weak",
                weak("eb-caution-weak"),
                4.5,
            ),
            ("eb-brand-ink", "eb-brand-weak", weak("eb-brand-weak"), 4.5),
            (
                "eb-success",
                "eb-success-weak",
                weak("eb-success-weak"),
                4.5,
            ),
            ("muted-foreground", "muted", get("muted").rgb, 4.5),
        ]);

        for (fg_key, surf_name, surf, floor) in pairs {
            let ratio = contrast(get(fg_key), surf);
            if ratio < floor {
                failures.push(format!(
                    "{mode}: {fg_key} on {surf_name} = {ratio:.2}（下限 {floor}）"
                ));
            }
        }
    }

    assert!(
        failures.is_empty(),
        "文字对比度低于 4.5 下限（修色须连同座席 golden 重拍验收）：\n{}",
        failures.join("\n")
    );
}
