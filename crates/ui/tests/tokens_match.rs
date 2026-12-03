//! 令牌对账：`tokens.rs` 里那 25 个角色名，主题 JSON 的浅/深两套都必须有。
//!
//! 这条测试守的是**最贵的错**：`tokens.rs` 里名字拼错一个字母，`theme().color()`
//! 解不出来、回退成透明 —— 界面上表现为一个洞，不表现为一个错误颜色，肉眼很难抓。
//! 解析器是 `serde_json`，不是 `nsh_base::Theme`：用被测代码的解析器做对账，
//! 主题解析坏了测试会一起坏。

use std::collections::BTreeSet;

use envboard_ui::tokens::ROLES;

const TOKENS: &str = include_str!("../src/tokens.rs");
const METRICS: &str = include_str!("../src/metrics.rs");
const SOURCES: [&str; 5] = [
    include_str!("../src/font.rs"),
    include_str!("../src/forms.rs"),
    include_str!("../src/metrics.rs"),
    include_str!("../src/primitives.rs"),
    include_str!("../src/tokens.rs"),
];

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

/// NSH 内置控件（输入框、滚动条、菜单等）用的组件层键，共 14 个。
const CONTROL_KEYS: [&str; 14] = [
    "background",
    "foreground",
    "card",
    "popover",
    "primary",
    "primary-foreground",
    "secondary",
    "muted",
    "muted-foreground",
    "accent-foreground",
    "destructive",
    "border",
    "input",
    "ring",
];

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
    }
    assert_eq!(seen.len(), 25, "语义角色是 25 个，改数量前先改设计系统 §2");
    assert_eq!(seen.len() + CONTROL_KEYS.len(), 39, "一套令牌是 39 键");
}

#[test]
fn each_appearance_has_exactly_39_keys() {
    let v = theme();
    for appearance in ["light", "dark"] {
        let map = set(&v, appearance);
        assert_eq!(
            map.len(),
            39,
            "{appearance} 应有 25 语义键 + 14 组件键 = 39，实为 {}",
            map.len()
        );
    }
}

#[test]
fn every_token_and_metric_reference_is_declared() {
    let token_fns = declared(TOKENS, "pub fn ");
    let metric_consts = declared(METRICS, "pub const ");
    assert_eq!(token_fns.len(), 25, "取色函数应有 25 个");
    assert!(!metric_consts.is_empty(), "metrics.rs 解析失效了");

    let mut bad_tokens = Vec::new();
    let mut bad_metrics = Vec::new();
    for src in SOURCES {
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
    // 圆角只有一个真值：`metrics::RADIUS`。主题 JSON 里若也写 radius，
    // 两份数就会漂，且 Godot 式的“改哪个才对”没人答得上来。
    let v = theme();
    let theme_block = v["cssVars"]["theme"].as_object();
    assert!(
        theme_block.is_none_or(|m| !m.contains_key("radius")),
        "cssVars.theme.radius 必须删掉：圆角只在 crates/ui/src/metrics.rs 里定义"
    );
}
