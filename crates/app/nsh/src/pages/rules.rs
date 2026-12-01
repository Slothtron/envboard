use nsh_core::prelude::*;

use envboard_ui::forms::{self, ButtonVariant};
use envboard_ui::primitives as ui;
use envboard_ui::{font as f, metrics as m, tokens as t};

use crate::actions::{self, Ctx};
use crate::model::catalog::{RulesState, filtered_rules};

pub(super) fn rules_page(ctx: Ctx) -> impl IntoElement {
    let search = signal(String::new());
    if matches!(ctx.rules.get_untracked(), RulesState::Idle) {
        actions::refresh_rules(ctx);
    }

    let synthetic = crate::harness_flag("NG_GOLDEN");
    if synthetic && matches!(ctx.rules.get_untracked(), RulesState::Idle) {
        ctx.rules.set(RulesState::Ready(vec![
            "api-rewrite".to_owned(),
            "mock-json".to_owned(),
        ]));
    }

    view()
        .flex_col()
        .flex_1()
        .w_full()
        .h_full()
        .child(rules_toolbar(ctx, search))
        .child(
            view()
                .flex_1()
                .w_full()
                .overflow_hidden()
                .bg(t::layer)
                .child(rules_body(ctx, search)),
        )
        .child(rule_editor(ctx))
}

fn rules_toolbar(ctx: Ctx, search: Signal<String>) -> impl IntoElement {
    view()
        .h(px(m::BAR_H))
        .w_full()
        .px(px(16.0))
        .flex_row()
        .items_center()
        .border_b_1()
        .border_color(t::divider)
        .bg(t::page)
        .child(
            nsh_base::input()
                .placeholder("搜索规则集或引用环境")
                .value(search)
                .on_change(move |text: &str| search.set(text.to_owned()))
                .w(px(300.0))
                .h(px(m::CONTROL_H))
                .px(px(10.0))
                .border_1()
                .border_color(t::control_stroke)
                .rounded(px(m::RADIUS))
                .bg(t::control_fill)
                .text_size(px(f::CAPTION))
                .font_family(f::FONT_TEXT)
                .text_color(t::ink),
        )
        .child(ui::spacer(12.0))
        .child(forms::button(
            "导入规则集",
            ButtonVariant::Primary,
            move || ctx.rule_editor.get().is_some_and(|editor| editor.busy),
            move || actions::import_rule(ctx),
        ))
        .child(ui::spacer(8.0))
        .child(forms::button(
            "刷新",
            ButtonVariant::Text,
            move || false,
            move || actions::refresh_rules(ctx),
        ))
}

fn rules_body(ctx: Ctx, search: Signal<String>) -> AnyElement {
    match ctx.rules.get() {
        RulesState::Idle | RulesState::Loading => centered("正在读取规则库…"),
        RulesState::Failed(error) => centered(&format!(
            "规则库读取失败：{} · {}",
            error.code.as_str(),
            error.message
        )),
        RulesState::Ready(names) => {
            let items = filtered_rules(&names, &ctx.envs.get(), &search.get());
            if items.is_empty() {
                let hint = if search.get().trim().is_empty() {
                    "还没有规则集。点「导入规则集」添加 hosts 风格的规则。"
                } else {
                    "没有匹配的规则集，换个关键词试试。"
                };
                return centered(hint);
            }
            view()
                .flex_col()
                .w_full()
                .h_full()
                .children(
                    items
                        .into_iter()
                        .map(|item| rule_row(ctx, item))
                        .collect::<Vec<_>>(),
                )
                .into_element()
        }
    }
}

fn centered(message: &str) -> AnyElement {
    view()
        .flex_1()
        .w_full()
        .items_center()
        .justify_center()
        .child(
            text(message.to_owned())
                .text_size(px(f::CAPTION))
                .font_family(f::FONT_TEXT)
                .text_color(t::ink_secondary),
        )
        .into_element()
}

fn rule_row(ctx: Ctx, item: crate::model::catalog::RuleItem) -> impl IntoElement {
    let name = item.name.clone();
    let view_name = name.clone();
    let edit_name = name.clone();
    let delete_item = item.clone();
    let used = if item.references.is_empty() {
        "未被引用".to_owned()
    } else {
        format!("被引用：{}", item.references.join("、"))
    };
    view()
        .w_full()
        .min_h(px(m::ROW_H))
        .flex_row()
        .items_center()
        .gap(px(12.0))
        .px(px(16.0))
        .border_b_1()
        .border_color(t::divider)
        .child(
            text(name.clone())
                .text_size(px(f::CAPTION))
                .font_family(f::FONT_MONO)
                .text_color(t::ink),
        )
        .child(
            text(used)
                .flex_1()
                .text_size(px(f::CAPTION))
                .font_family(f::FONT_TEXT)
                .text_color(t::ink_tertiary),
        )
        .child(forms::button(
            "查看",
            ButtonVariant::Text,
            move || false,
            move || actions::open_rule(ctx, view_name.clone(), false),
        ))
        .child(forms::button(
            "编辑",
            ButtonVariant::Text,
            move || false,
            move || actions::open_rule(ctx, edit_name.clone(), true),
        ))
        .child(forms::button(
            "删除",
            ButtonVariant::Text,
            move || false,
            move || actions::ask_delete_rule(ctx, &delete_item),
        ))
}

fn rule_editor(ctx: Ctx) -> AnyElement {
    when(
        move || ctx.rule_editor.get().is_some(),
        move || {
            let editor = ctx.rule_editor.get().expect("rule editor is visible");
            let title = if editor.draft.editing {
                format!("编辑规则集 {}", editor.draft.name)
            } else if editor.draft.view_only {
                format!("规则集 {}", editor.draft.name)
            } else {
                "导入规则集".to_owned()
            };
            let view_only = editor.draft.view_only;
            let busy = editor.busy;
            let body = vec![
                forms::form_field(
                    "规则集名称",
                    forms::text_input(
                        move || {
                            ctx.rule_editor
                                .get()
                                .map(|e| e.draft.name)
                                .unwrap_or_default()
                        },
                        move |next: &str| {
                            ctx.rule_editor.update(|slot| {
                                if let Some(editor) = slot {
                                    editor.draft.name = next.to_owned();
                                }
                            });
                        },
                        "小写字母开头，限 a-z 0-9 _ -",
                    )
                    .readonly(editor.draft.editing || view_only),
                )
                .description("同名导入即覆盖；编辑态名称只读")
                .into_element(),
                forms::form_field(
                    "规则正文",
                    forms::multiline_input(
                        move || {
                            ctx.rule_editor
                                .get()
                                .map(|e| e.draft.text)
                                .unwrap_or_default()
                        },
                        move |next: &str| {
                            ctx.rule_editor.update(|slot| {
                                if let Some(editor) = slot {
                                    editor.draft.text = next.to_owned();
                                }
                            });
                        },
                        "每行一条：IP 域名 [域名…]",
                    )
                    .readonly(view_only),
                )
                .description("空行与 # 注释不计入条数；非法行会被跳过")
                .into_element(),
            ];
            let footer = vec![
                forms::button(
                    "关闭",
                    ButtonVariant::Secondary,
                    move || busy,
                    move || actions::close_rule(ctx),
                )
                .into_element(),
                forms::button(
                    "保存",
                    ButtonVariant::Primary,
                    move || busy || view_only,
                    move || actions::save_rule(ctx),
                )
                .into_element(),
            ];
            ui::dialog_shell(720.0, title, "hosts 风格规则；保存即热应用到绑定环境")(
                body, footer,
            )
        },
    )
    .into_element()
}
