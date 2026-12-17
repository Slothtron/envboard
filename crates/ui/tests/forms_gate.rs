//! 表单设计系统的结构守门：确保控件行为仍由 NSH 0.9.0 提供，
//! envboard 只负责 token 化样式，且对话框正文有唯一的滚动所有者。

const FORMS: &str = include_str!("../src/forms.rs");
const PRIMITIVES: &str = include_str!("../src/primitives.rs");
const PAGES: &str = include_str!("../../app/nsh/src/pages.rs");
const RULES: &str = include_str!("../../app/nsh/src/pages/rules.rs");
const PROXIES: &str = include_str!("../../app/nsh/src/pages/proxies.rs");

/// P2 才建的文件：存在即纳入断言，缺失不报错。
fn optional_source(name: &str) -> Option<&'static str> {
    let path = format!("{}/src/{name}", env!("CARGO_MANIFEST_DIR"));
    match std::fs::read_to_string(path) {
        Ok(src) => Some(Box::leak(src.into_boxed_str())),
        Err(_) => None,
    }
}

#[test]
fn button_and_search_input_have_one_definition() {
    for name in [
        "pub fn button<",
        "pub fn button_with_ink<",
        "pub fn search_input<",
    ] {
        assert!(FORMS.contains(name), "统一入口 `{name}` 必须从 forms 定义");
    }
    // primitives 只按旧名再导出，不许再藏一份样式定义。
    assert!(
        PRIMITIVES.contains("destructive_button as btn_destructive"),
        "primitives 应从 forms 再导出按钮语义名"
    );
    for forbidden in ["pub fn btn_primary", "pub fn btn_subtle", "pub fn btn_text"] {
        assert!(
            !PRIMITIVES.contains(forbidden),
            "`{forbidden}` 在 primitives 里重复定义了按钮样式"
        );
    }
    assert!(
        !PAGES.contains("fn search_input"),
        "页面不得再手写搜索框：统一用 envboard_ui::search_input"
    );
}

#[test]
fn empty_state_has_one_definition() {
    assert!(
        PRIMITIVES.contains("pub fn centered_message"),
        "居中说明/空态的样式应在 primitives 定义一次"
    );
    for src in [RULES, PROXIES] {
        assert!(
            !src.contains("fn centered("),
            "rules/proxies 不得各自再写一份居中说明"
        );
    }
}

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
    // 品牌语义已迁到 `t::brand*`；`accent` 组件键只归 shadcn 悬停语义，
    // Rust 侧不许再出现旧的 `t::accent*` 品牌调用。
    assert!(
        !FORMS.contains("t::accent"),
        "旧品牌角色 `t::accent*` 应改为 `t::brand*`"
    );
    assert!(
        !PRIMITIVES.contains("t::accent"),
        "旧品牌角色 `t::accent*` 应改为 `t::brand*`"
    );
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

#[test]
fn overlays_do_not_rewrite_native_behavior() {
    // 原生浮层的延迟、关闭路径、键盘行为都归 NSH；包装层只做样式，
    // 不得在 overlays.rs 里重写一套。文件 P2 才建，缺失时本条自动放行。
    if let Some(overlays) = optional_source("overlays.rs") {
        for forbidden in [
            "delay",
            "on_close",
            "on_key",
            "keyboard",
            "Escape",
            "on_esc",
            "set_timeout",
        ] {
            assert!(
                !overlays.contains(forbidden),
                "overlays.rs 不得重写原生浮层行为：发现 `{forbidden}`"
            );
        }
    }
}

#[test]
fn chips_and_rows_use_native_semantic_controls() {
    // EB-UI-GUIDES-01 阶段 1：片走原生单项 tab()（tab 角色 + selected
    // 读屏态 + Space/Return），行走原生 button(selected)；手搓
    // view().on_press 没有语义角色，是 P0-1 的修复对象。
    assert!(
        PRIMITIVES.contains("base_tab()") && PRIMITIVES.contains(".selected(is_sel)"),
        "筛选片/单选档必须走原生 tab() 并把选中态交给基座"
    );
    assert!(
        PRIMITIVES.contains(".accessibility_label(move || label_name.get())"),
        "片的读屏名必须与可见标签同源（accessibility_label 逐帧绑定）"
    );
    assert!(
        PRIMITIVES.contains("base_button()") && PRIMITIVES.contains(".selected(is_sel)"),
        "列表行必须走原生 button() 并把 selected 交给基座"
    );
    let row_shell = PRIMITIVES
        .split("pub fn row_shell")
        .nth(1)
        .unwrap_or_else(|| panic!("找不到 row_shell"));
    let row_shell = row_shell.split("// ----").next().unwrap_or(row_shell);
    assert!(
        row_shell.contains("base_button()")
            && !row_shell.contains("view()\n            .h(px(m::ROW_H))"),
        "row_shell 不得退回裸 view() 手搓行壳：选中行须由原生 button 持有"
    );
    assert!(
        !row_shell.contains("m::BAR_W"),
        "行选中条已删（selection 填充承载选中态），不得回潮"
    );
}

#[test]
fn sidebar_destinations_share_one_tabs_container() {
    // 六个一级目的地须同住共享祖先 tabs() 才有方向键 roving 与原生
    // indicator；导航项本体不得再自带单项容器（旧形态在阶段 1 删除）。
    assert!(
        PRIMITIVES.contains("pub fn sidebar_tabs") && PRIMITIVES.contains(".indicator_style("),
        "侧栏目的地容器 sidebar_tabs 必须以原生 indicator 承载选中态"
    );
    let item_core = PRIMITIVES
        .split("fn sidebar_item_core")
        .nth(1)
        .unwrap_or_else(|| panic!("找不到 sidebar_item_core"));
    let item_core = item_core
        .split("pub fn sidebar_item_live")
        .next()
        .unwrap_or(item_core);
    assert!(
        !item_core.contains("base_tabs()"),
        "导航项不得自带单项 tabs() 容器：容器由 sidebar_tabs 统一提供"
    );
    assert!(
        !item_core.contains("px(3.0)"),
        "导航项左侧 3pt 自绘条已删（选中态归 indicator pill），不得回潮"
    );
}

#[test]
fn button_size_axis_and_icon_button_have_one_definition() {
    // locus 采纳（见 .agents/design/ui-locus-adoption.md）：变体×尺寸正交，
    // 高与横内边距只许从 ButtonSize 尺寸表取；方形纯图标按钮与文字按钮共用
    // button_core，primitives 只按旧名再导出，不许再藏第二份定义。
    for name in [
        "pub enum ButtonSize",
        "pub fn button_sized<",
        "pub fn icon_button<",
        "let height = size.height(variant)",
        "size.pad_x(variant)",
    ] {
        assert!(
            FORMS.contains(name),
            "尺寸轴契约 `{name}` 必须从 forms 定义"
        );
    }
    assert!(
        PRIMITIVES.contains("icon_button as btn_icon"),
        "primitives 应按旧名导出纯图标按钮（btn_icon）"
    );
    for forbidden in [
        "pub fn icon_button",
        "pub fn btn_icon",
        "pub enum ButtonSize",
    ] {
        assert!(
            !PRIMITIVES.contains(forbidden),
            "`{forbidden}` 不得在 primitives 重复定义：尺寸轴与按钮样式只有 forms 一份"
        );
    }
}

#[test]
fn atoms_do_not_duplicate_button_styles() {
    // 按钮的唯一样式定义在 forms；atoms.rs 自建原子时不许再藏一份按钮皮肤。
    // 文件 P2 才建，缺失时本条自动放行。
    if let Some(atoms) = optional_source("atoms.rs") {
        for forbidden in ["pub fn button", "btn_primary", "btn_subtle", "btn_text"] {
            assert!(
                !atoms.contains(forbidden),
                "atoms.rs 不得重复定义按钮样式：发现 `{forbidden}`"
            );
        }
    }
}
