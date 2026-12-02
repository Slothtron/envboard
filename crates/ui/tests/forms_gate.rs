//! 表单设计系统的结构守门：确保控件行为仍由 NSH 0.6.1 提供，
//! envboard 只负责 token 化样式，且对话框正文有唯一的滚动所有者。

const FORMS: &str = include_str!("../src/forms.rs");
const PRIMITIVES: &str = include_str!("../src/primitives.rs");

#[test]
fn form_controls_reuse_nsh_native_input_modes() {
    assert!(
        FORMS.contains(".multiline(true)"),
        "多行输入必须复用 NSH 原生 multiline，不能自己拼 Edit"
    );
    assert!(
        FORMS.contains(".masked(true)"),
        "凭据输入必须复用 NSH 原生 masked，不能只在视觉上遮挡"
    );
    assert!(
        FORMS.contains("max_length"),
        "统一输入框必须保留 NSH max_length 的链式入口"
    );
}

#[test]
fn form_controls_keep_nsh_behavior_and_token_states() {
    for constructor in [
        "base_button()",
        "base_checkbox()",
        "base_select()",
        "base_switch()",
    ] {
        assert!(
            FORMS.contains(constructor),
            "控件 `{constructor}` 不能退回成裸 view，否则会失去键盘与读屏行为"
        );
    }
    assert!(FORMS.contains(".focus_visible(focus_ring)"));
    assert!(FORMS.contains(".disabled_style("));
    assert!(FORMS.contains("t::ink_disabled"));
}

#[test]
fn dialog_body_is_the_only_scroll_owner_and_is_height_limited() {
    assert!(
        PRIMITIVES.contains(".max_h(px(m::DIALOG_BODY_MAX_H))"),
        "对话框正文必须使用统一最大高度令牌"
    );
    let body = PRIMITIVES
        .split("pub fn dialog_shell")
        .nth(1)
        .unwrap_or_else(|| panic!("找不到 dialog_shell"));
    assert!(body.contains("scroll()"), "对话框正文必须是 NSH scroll");
    assert_eq!(
        body.matches(".flex_shrink_0()").count(),
        2,
        "对话框头部与脚部必须固定，只有正文让出高度"
    );
    // 正文按内容高度撑开，不能用 flex_1 + min_h(0)：卡片没有确定高度，
    // flex_1 会分到 0，正文整块塌掉（设置框/编辑器只剩标题栏和按钮行）。
    let scroll_body = body
        .split("scroll()")
        .nth(1)
        .unwrap_or_else(|| panic!("找不到 dialog_shell 的 scroll 正文"));
    let scroll_body = scroll_body.split(".child(").next().unwrap_or(scroll_body);
    assert!(
        !scroll_body.contains(".flex_1()"),
        "对话框正文不能 flex_1，否则在无确定高度的卡片里塌成零高"
    );
    assert!(
        !scroll_body.contains(".min_h(px(0.0))"),
        "对话框正文不能 min_h(0)，否则允许自己塌成零高"
    );
}
