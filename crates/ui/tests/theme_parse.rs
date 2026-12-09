//! 主题文件必须被 NSH **整份**读懂。
//!
//! NSH 0.9 起，`Theme::from_json` 对不认识的主题键是**静默丢弃**（为的是新主题
//! 在旧运行时上仍能用），只有非 JSON 才报错。于是升级时若 shadcn/自定义令牌的
//! 形状变了，颜色会整片变透明，编译却毫无反应 —— 十张 golden 才会发现。
//! 这里把“没读懂的部分”也断言成空，把升级期的静默失败提前到 `cargo test`。

#[test]
fn theme_json_is_read_whole_and_covers_every_role() {
    let (theme, left_out) = nsh_base::Theme::from_json_lenient(envboard_ui::THEME_JSON)
        .expect("default.json 是合法 JSON");
    assert!(
        left_out.is_empty(),
        "主题里有 NSH 不认识的键（被静默丢弃）：{left_out:?}"
    );
    for role in envboard_ui::tokens::ROLES {
        assert!(
            theme.color(role).is_some(),
            "语义角色 {role} 没有解析出颜色"
        );
    }
}
