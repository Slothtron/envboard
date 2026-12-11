//! 令牌对账：`tokens.rs` 里那 33 个角色名，主题 JSON 的浅/深两套都必须有。
//!
//! 这条测试守的是**最贵的错**：`tokens.rs` 里名字拼错一个字母，`theme().color()`
//! 解不出来、回退成透明 —— 界面上表现为一个洞，不表现为一个错误颜色，肉眼很难抓。
//! 解析器是 `serde_json`，不是 `nsh_base::Theme`：用被测代码的解析器做对账，
//! 主题解析坏了测试会一起坏。

use std::collections::BTreeSet;

use envboard_ui::tokens::ROLES;

const TOKENS: &str = include_str!("../src/tokens.rs");
const METRICS: &str = include_str!("../src/metrics.rs");

/// P0 已落地的源码文件；`atoms.rs` / `overlays.rs` 是 P2 才建的，存在即纳入
/// 扫描，缺失不报错（不然门禁会被两个还不存在的文件拖红）。
fn optional_source(name: &'static str) -> Option<&'static str> {
    let path = format!("{}/src/{name}", env!("CARGO_MANIFEST_DIR"));
    match std::fs::read_to_string(path) {
        Ok(src) => Some(Box::leak(src.into_boxed_str())),
        Err(_) => None,
    }
}

fn sources() -> Vec<&'static str> {
    let mut out = vec![
        include_str!("../src/font.rs"),
        include_str!("../src/forms.rs"),
        include_str!("../src/metrics.rs"),
        include_str!("../src/primitives.rs"),
        include_str!("../src/tokens.rs"),
    ];
    out.extend(
        [optional_source("atoms.rs"), optional_source("overlays.rs")]
            .into_iter()
            .flatten(),
    );
    out
}

/// 从 `t::name` / `m::name` 里取出被引用名字；不启用正则依赖，扫字节即可。
fn refs(src: &str, prefix: &str) -> BTreeSet<String> {
    let bytes = src.as_bytes();
    let mut out = BTreeSet::new();
    let mut i = 0;
    while i + prefix.len() < bytes.len() {
        let boundary = i == 0 || !(bytes[i - 1].is_ascii_alphanumeric() || bytes[i - 1] == b'_');
        if boundary && &bytes[i..i + prefix.len()] == prefix.as_bytes() {
            let start = i + prefix.len();
            let mut end = start;
            while end < bytes.len() && (bytes[end].is_ascii_alphanumeric() || bytes[end] == b'_') {
                end += 1;
            }
            if end > start {
                out.insert(src[start..end].to_owned());
            }
            i = end;
        } else {
            i += 1;
        }
    }
    out
}

fn declared(src: &str, keyword: &str) -> BTreeSet<String> {
    src.lines()
        .filter_map(|line| {
            let rest = line.trim().strip_prefix(keyword)?;
            let name = rest.split(['(', ':']).next()?.trim();
            (!name.is_empty()).then(|| name.to_owned())
        })
        .collect()
}

/// NSH 内置控件（输入框、滚动条、菜单等）用的组件层键，共 18 个；名称与
/// EB-DESIGN-004 §4 完全一致，原生组件靠字段名直读，不许改名。
const CONTROL_KEYS: [&str; 18] = [
    "background",
    "foreground",
    "card",
    "card-foreground",
    "popover",
    "popover-foreground",
    "primary",
    "primary-foreground",
    "secondary",
    "secondary-foreground",
    "muted",
    "muted-foreground",
    "accent",
    "accent-foreground",
    "destructive",
    "border",
    "input",
    "ring",
];

/// Rust 侧允许保留的圆角常量白名单：`OVERLAY_RADIUS` 是 Modal / Drawer 的 8px
/// 显式覆盖（唯一允许偏离主题真值的地方）。控件圆角只认主题真值，
/// 经 `tokens::radius()` 取（原 P0 遗留常量 `RADIUS` 已删）。
const RADIUS_WHITELIST: [&str; 1] = ["OVERLAY_RADIUS"];

/// 唯一保留原名的自有角色：nsh-base `Theme::selection()` 按名字读 `selection`
/// 键（`nsh-base-0.9.0/src/theme.rs:259`，缺失回落 `primary` 22%），原生选择
/// 高亮直调它（`diff/view.rs:375`、`editor/view.rs:1198`）。改名会让原生选择
/// 高亮静默回落，是产品可见变化；其余自有角色一律 `eb-` 前缀。
const LEGACY_ROLES: [&str; 1] = ["selection"];

fn theme() -> serde_json::Value {
    serde_json::from_str(envboard_ui::THEME_JSON).expect("主题 JSON 可解析")
}

fn set<'a>(
    v: &'a serde_json::Value,
    appearance: &str,
) -> &'a serde_json::Map<String, serde_json::Value> {
    v["cssVars"][appearance]
        .as_object()
        .unwrap_or_else(|| panic!("cssVars.{appearance} 缺失"))
}

#[test]
fn every_semantic_role_exists_in_both_appearances() {
    let v = theme();
    for appearance in ["light", "dark"] {
        let map = set(&v, appearance);
        for role in ROLES {
            assert!(
                map.contains_key(role),
                "{appearance} 缺语义键 `{role}`（拼错的名字会解成透明，界面上只会是个洞）"
            );
        }
    }
}

#[test]
fn every_component_key_exists_in_both_appearances() {
    let v = theme();
    for appearance in ["light", "dark"] {
        let map = set(&v, appearance);
        for key in CONTROL_KEYS {
            assert!(
                map.contains_key(key),
                "{appearance} 缺组件键 `{key}`（NSH 的输入框与滚动条会退回默认色）"
            );
        }
    }
}

#[test]
fn role_list_is_the_whole_set_and_has_no_duplicates() {
    let mut seen = BTreeSet::new();
    for role in ROLES {
        assert!(seen.insert(role), "角色 `{role}` 出现了两次");
        assert!(
            role.starts_with("eb-") || LEGACY_ROLES.contains(&role),
            "语义角色 `{role}` 必须带 `eb-` 前缀，或列入 LEGACY_ROLES 例外（见 selection 证据）"
        );
    }
    assert_eq!(seen.len(), 33, "语义角色是 33 个，改数量前先改设计系统 §2");
    assert_eq!(seen.len() + CONTROL_KEYS.len(), 51, "一套令牌是 51 键");
}

#[test]
fn each_appearance_has_exactly_51_keys() {
    let v = theme();
    for appearance in ["light", "dark"] {
        let map = set(&v, appearance);
        assert_eq!(
            map.len(),
            51,
            "{appearance} 应有 33 语义键 + 18 组件键 = 51，实为 {}",
            map.len()
        );
    }
}

#[test]
fn every_token_and_metric_reference_is_declared() {
    let token_fns = declared(TOKENS, "pub fn ");
    // 度量侧除了常量还有 `radius()` 这一个取口函数（值在主题里、不在 Rust 侧）：
    // 两类声明都算已声明，`m::radius` 引用才能被对账。
    let metric_consts: BTreeSet<String> = declared(METRICS, "pub const ")
        .union(&declared(METRICS, "pub fn "))
        .cloned()
        .collect();
    assert_eq!(token_fns.len(), 33, "取色函数应有 33 个");
    assert!(!metric_consts.is_empty(), "metrics.rs 解析失效了");

    let mut bad_tokens = Vec::new();
    let mut bad_metrics = Vec::new();
    for src in sources() {
        for name in refs(src, "t::") {
            if !token_fns.contains(&name) {
                bad_tokens.push(name);
            }
        }
        for name in refs(src, "m::") {
            if !metric_consts.contains(&name) {
                bad_metrics.push(name);
            }
        }
    }
    assert!(bad_tokens.is_empty(), "未声明的取色函数：{bad_tokens:?}");
    assert!(bad_metrics.is_empty(), "未声明的度量常量：{bad_metrics:?}");
}

#[test]
fn radius_has_exactly_one_source_of_truth() {
    // 圆角唯一真值在主题：`cssVars.theme.radius`（0.5rem = 8px，浅深共用）。
    // B 档视觉重构（2026-12-11）把控件圆角从 6px 放到 8px、窗格/模态覆盖放到
    // 12px（OVERLAY_RADIUS）；改这个数要连同覆盖档一起重评（见 metrics.rs）。
    // Rust 侧只允许白名单里的显式偏离常量，不得再定义第二份圆角真值。
    let v = theme();
    let theme_block = v["cssVars"]["theme"]
        .as_object()
        .unwrap_or_else(|| panic!("cssVars.theme 段必须存在：圆角真值收在主题里"));
    let radius = theme_block
        .get("radius")
        .unwrap_or_else(|| panic!("cssVars.theme.radius 必须存在，是圆角唯一真值"));
    assert_eq!(
        radius.as_str(),
        Some("0.5rem"),
        "主题 radius 必须是 8px（0.5rem），改数值前先改设计系统 §5 并重评 OVERLAY_RADIUS"
    );

    for constant in metric_const_names(METRICS) {
        if constant.contains("RADIUS") && !RADIUS_WHITELIST.contains(&constant.as_str()) {
            panic!(
                "Rust 侧圆角常量 `{constant}` 不在白名单 {RADIUS_WHITELIST:?}：\
                 圆角真值只认主题 `cssVars.theme.radius`，需要 12px 覆盖请走 OVERLAY_RADIUS"
            );
        }
    }
}

/// 取出 metrics.rs 里全部 `pub const NAME` 的常量名。
fn metric_const_names(src: &str) -> Vec<String> {
    declared(src, "pub const ")
        .into_iter()
        .map(|name| name.split(['(', ':']).next().unwrap_or(&name).to_owned())
        .collect()
}
