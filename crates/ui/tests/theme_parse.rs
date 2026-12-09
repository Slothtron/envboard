//! 主题文件必须被 NSH **整份**读懂。
//!
//! NSH 0.9 起，`Theme::from_json` 对不认识的主题键是**静默丢弃**（为的是新主题
//! 在旧运行时上仍能用），只有非 JSON 才报错。于是升级时若 shadcn/自定义令牌的
//! 形状变了，颜色会整片变透明，编译却毫无反应 —— 十张 golden 才会发现。
//! 这里把“没读懂的部分”也断言成空，把升级期的静默失败提前到 `cargo test`。

use serde_json::Value;

/// M3 补齐的三个前景键：缺失时原生浮层 / 卡片 / 次级按钮会回落 shadcn neutral。
const FOREGROUND_KEYS: [&str; 3] = [
    "card-foreground",
    "popover-foreground",
    "secondary-foreground",
];

/// 本期不接 plot / 侧栏类组件，这些键保持缺失、允许回落默认主题；显式列入
/// 白名单，免得后人误以为是漏配，也防止误把它们写进主题却无人使用。
const FALLBACK_ALLOWED: [&str; 13] = [
    "chart-1",
    "chart-2",
    "chart-3",
    "chart-4",
    "chart-5",
    "sidebar",
    "sidebar-foreground",
    "sidebar-primary",
    "sidebar-primary-foreground",
    "sidebar-accent",
    "sidebar-accent-foreground",
    "sidebar-border",
    "sidebar-ring",
];

fn raw() -> Value {
    serde_json::from_str(envboard_ui::THEME_JSON).expect("default.json 是合法 JSON")
}

fn appearance_map<'a>(value: &'a Value, name: &str) -> &'a serde_json::Map<String, Value> {
    value["cssVars"][name]
        .as_object()
        .unwrap_or_else(|| panic!("cssVars.{name} 缺失"))
}

#[test]
fn theme_json_is_read_whole_and_covers_every_role() {
    let (theme, left_out) = nsh_base::Theme::from_json_lenient(envboard_ui::THEME_JSON)
        .expect("default.json 是合法 JSON");
    assert!(
        left_out.is_empty(),
        "主题里有 NSH 不认识的键（被静默丢弃）：{left_out:?}"
    );
    for role in envboard_ui::tokens::ROLES {
        // `selection` 是唯一保留原名的自有角色（nsh-base 按名读取，理由见
        // `tokens::selection`），但它和其余 32 个 `eb-*` 角色一样必须可取色。
        assert!(
            theme.color(role).is_some(),
            "语义角色 {role} 没有解析出颜色"
        );
    }
}

#[test]
fn foreground_keys_and_radius_are_present_in_both_appearances() {
    let value = raw();
    for appearance in ["light", "dark"] {
        let map = appearance_map(&value, appearance);
        for key in FOREGROUND_KEYS {
            assert!(
                map.contains_key(key),
                "{appearance} 缺前景键 `{key}`：原生浮层 / 卡片 / 次级按钮会回落 shadcn neutral"
            );
        }
    }
    let theme_block = value["cssVars"]["theme"]
        .as_object()
        .expect("cssVars.theme 段必须存在");
    assert!(
        theme_block.contains_key("radius"),
        "cssVars.theme.radius 必须存在：圆角唯一真值收在主题里，缺失会回落 shadcn 10px"
    );
}

#[test]
fn fallback_whitelist_keys_are_left_unset_by_design() {
    let value = raw();
    for appearance in ["light", "dark"] {
        let map = appearance_map(&value, appearance);
        for key in FALLBACK_ALLOWED {
            assert!(
                !map.contains_key(key),
                "`{key}` 在本期回落白名单内，不应写进主题（接对应组件时再补）"
            );
        }
    }
}

#[test]
fn theme_has_33_roles_and_51_keys_per_appearance() {
    let value = raw();
    assert_eq!(envboard_ui::tokens::ROLES.len(), 33);
    for appearance in ["light", "dark"] {
        let map = appearance_map(&value, appearance);
        assert_eq!(
            map.len(),
            51,
            "{appearance} 应每套 51 键，实为 {}",
            map.len()
        );
    }
}
