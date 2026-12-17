use nsh_core::prelude::*;

use envboard_ui::forms::{self, ButtonSize, ButtonVariant};
use envboard_ui::primitives as ui;
use envboard_ui::{font as f, metrics as m, tokens as t};

use crate::actions::{self, Ctx};
use crate::model::catalog::{RulesState, filtered_rules};

const COL_RULE_NAME: f32 = 240.0;
const COL_RULE_ACTION: f32 = 176.0;

pub fn rules_page(ctx: Ctx) -> impl IntoElement {
    let search = signal(String::new());
    // 样本数据由 shell 的 harness 播种点一次写入；这里只读信号。
    if matches!(ctx.rules.get_untracked(), RulesState::Idle) {
        actions::refresh_rules(ctx);
    }

    // 一级目的地：常规卡片骨架（不再嵌在环境页窗格里）。
    // 编辑器模态由 shell 的 modal_host 挂载。
    super::frame::page_frame(
        vec![rules_toolbar(ctx, search).into_element()],
        vec![rules_body(ctx, search).into_element()],
    )
}

fn rules_toolbar(ctx: Ctx, search: Signal<String>) -> impl IntoElement {
    view()
        .h(px(m::BAR_H))
        .w_full()
        .px(px(16.0))
        .flex_row()
        .items_center()
        .child(ui::search_input("搜索规则集或引用环境", search))
        .child(ui::spacer(12.0))
        .child(view().flex_1())
        .child(forms::button_with_icon_sized(
            "导入规则集",
            ButtonVariant::Primary,
            ButtonSize::Compact,
            t::on_brand,
            move || ctx.rule_editor.get().is_some_and(|editor| editor.busy),
            false,
            ui::IconKind::Plus,
            move || actions::import_rule(ctx),
        ))
        .child(ui::spacer(8.0))
        .child(forms::button_with_icon_sized(
            "刷新",
            ButtonVariant::Text,
            ButtonSize::Compact,
            t::ink_secondary,
            false,
            false,
            ui::IconKind::Refresh,
            move || actions::refresh_rules(ctx),
        ))
}

fn rules_body(ctx: Ctx, search: Signal<String>) -> AnyElement {
    match ctx.rules.get() {
        RulesState::Idle | RulesState::Loading => ui::centered_message("正在读取规则库…"),
        RulesState::Failed(error) => ui::centered_message(format!(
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
                return ui::empty_state(hint);
            }
            view()
                .flex_col()
                .w_full()
                .h_full()
                .children(
                    std::iter::once(rules_head().into_element())
                        .chain(
                            items
                                .into_iter()
                                .map(|item| rule_row(ctx, item).into_element()),
                        )
                        .collect::<Vec<_>>(),
                )
                .into_element()
        }
    }
}

/// 与环境页、抓包页同一套表头皮（`HEAD_H` + `page` 底 + 发丝线）；
/// 此前本页无列头，行内动作的语义要靠猜。
fn rules_head() -> impl IntoElement {
    view()
        .h(px(m::HEAD_H))
        .w_full()
        .flex_row()
        .items_center()
        .bg(t::page)
        .border_b_1()
        .border_color(t::divider)
        .px(px(16.0))
        .gap(px(12.0))
        .child(ui::head_cell("规则集", COL_RULE_NAME))
        .child(ui::head_cell_grow("引用环境"))
        .child(ui::head_cell("操作", COL_RULE_ACTION))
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
        .child(ui::mono_cell(name.clone(), COL_RULE_NAME))
        .child(
            view()
                .flex_1()
                .flex_row()
                .items_center()
                .pl(px(12.0))
                .child(
                    text(used)
                        .text_size(px(f::CAPTION))
                        .font_family(f::FONT_TEXT)
                        .text_color(t::ink_tertiary),
                ),
        )
        .child(
            view()
                .w(px(COL_RULE_ACTION))
                .flex_row()
                .items_center()
                .pl(px(6.0))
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
                .child(forms::button_with_ink(
                    "删除",
                    ButtonVariant::Text,
                    t::critical,
                    move || false,
                    move || actions::ask_delete_rule(ctx, &delete_item),
                )),
        )
}

pub fn rule_editor(ctx: Ctx) -> AnyElement {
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
            let shell = ui::dialog_shell(
                m::DIALOG_W_MD,
                title.clone(),
                "hosts 风格规则；保存即热应用到绑定环境",
            );
            nsh_base::dialog()
                .label(title)
                .animation(ModalAnimation::Fade)
                .on_cancel(move || actions::close_rule(ctx))
                .child(shell(body, footer).into_element())
        },
    )
    .into_element()
}
