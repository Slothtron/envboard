//! 骨架与模态的结构守门（治理批次 3+4）。
//!
//! 这些不变量靠肉眼在跨页签时才会暴露（某一页少一条圆角、某一页的编辑器没有
//! Esc），所以钉在源码上：页面只组合唯一骨架，模态只走唯一挂载点，反馈只走
//! 唯一出口。改故意反例后这条测试必须红，否则守门本身失效。

const FRAME: &str = include_str!("../src/pages/frame.rs");
const ENV: &str = include_str!("../src/pages/environment.rs");
const ENV_EDITOR: &str = include_str!("../src/pages/environment_editor.rs");
const CAPTURE: &str = include_str!("../src/pages/capture.rs");
const PROXIES: &str = include_str!("../src/pages/proxies.rs");
const RULES: &str = include_str!("../src/pages/rules.rs");
const SHELL: &str = include_str!("../src/shell.rs");
const FEEDBACK: &str = include_str!("../src/feedback.rs");
const ACTIONS: &str = include_str!("../src/actions.rs");

#[test]
fn every_full_page_uses_the_one_frame() {
    assert!(FRAME.contains("pub(super) fn page_frame("));
    assert!(FRAME.contains("pub(super) fn page_frame_relative("));
    // 四个完整页面都走骨架；证书页是居中说明页，两套布局不能混。
    for (name, src) in [
        ("environment", ENV),
        ("capture", CAPTURE),
        ("proxies", PROXIES),
        ("rules", RULES),
    ] {
        assert!(
            src.contains("super::frame::page_frame"),
            "{name} 没有走 `pages/frame.rs` 的唯一骨架"
        );
        assert!(
            !src.contains(".h_full()\n        .flex_col()"),
            "{name} 自己又画了根容器：骨架只能有一处"
        );
    }
}

#[test]
fn modal_host_mounts_all_five_dialogs() {
    assert!(
        SHELL.contains("fn modal_host(cx: Ctx) -> Vec<AnyElement>"),
        "五个模态必须由 shell 的 modal_host 统一挂载"
    );
    for dialog in [
        "pages::settings_dialog(cx)",
        "pages::confirm_dialog(cx)",
        "pages::env_editor(cx)",
        "pages::rule_editor(cx)",
        "pages::proxy_editor(cx)",
    ] {
        assert!(SHELL.contains(dialog), "modal_host 漏了 `{dialog}`");
    }
    // 编辑器不能再挂回各自子页：那会让两个子页签共用同一份模态时出现两套。
    for (name, src) in [("proxies", PROXIES), ("rules", RULES)] {
        assert!(
            !src.contains("proxy_editor(ctx))") && !src.contains("rule_editor(ctx))"),
            "{name} 还在页面里挂载编辑器模态"
        );
    }
    // 三个编辑器都套了 nsh-longbridge 的 dialog，Esc / 焦点隔离才一致。
    for src in [ENV_EDITOR, RULES, PROXIES] {
        assert!(
            src.contains("nsh_longbridge::dialog()"),
            "编辑器缺少 nsh_longbridge::dialog() 的原生行为"
        );
    }
}

#[test]
fn feedback_has_one_selection_exit() {
    assert!(
        FEEDBACK.contains("pub fn active(&self, route: Route)"),
        "反馈选择必须按 Route 判，不再用布尔猜页面"
    );
    assert!(
        !ACTIONS.contains("inline_notice(&self, on_cert_page: bool)"),
        "Ctx 上不得再留 `inline_notice(bool)` 分叉"
    );
    assert!(
        ACTIONS.contains("pub fn inline_notice(&self)"),
        "页面行内条与状态条只能经 Ctx 的唯一出口取反馈"
    );
    for src in [ENV, CAPTURE] {
        assert!(
            !src.contains("inline_notice(false)") && !src.contains("inline_notice(true)"),
            "页面不得再自己传布尔选反馈"
        );
    }
}

#[test]
fn rules_and_proxies_are_top_level_routes() {
    // EB-UI-SIDEBAR-01：规则/代理与实例、抓包、证书平级，由 shell 按 Route
    // 分发，不再经环境页的子页签中转；编辑器模态仍只走 modal_host。
    assert!(
        SHELL.contains("move || route.get() == Route::Rules")
            && SHELL.contains("move || pages::rules_page(cx)"),
        "规则必须是侧栏一级目的地"
    );
    assert!(
        SHELL.contains("move || route.get() == Route::Proxies")
            && SHELL.contains("move || pages::proxies_page(cx)"),
        "上游代理必须是侧栏一级目的地"
    );
    assert!(
        !ENV.contains("section.get()"),
        "实例页不得再按子页签分发规则/代理"
    );
    assert!(
        SHELL.contains("move || route.get() == Route::Capture")
            && SHELL.contains("move || pages::capture::page(cx)"),
        "抓包必须是一级目的地，不再由 capture_env 决定显隐"
    );
}
