//! 规则页：搜索 + 表格 + 导入/编辑/查看模态。
//!
//! 表格走 nsh-longbridge 的 `table`：行由应用按数据现建（行数只有几十条），
//! 观感（行高、描边、表头底色、字阶）全部来自库的令牌。

use nsh_core::prelude::*;
use nsh_longbridge::{
    ButtonVariant, FieldErrors, IconName, Size, button, field, field_description, field_error,
    field_label, input, separator, table, table_body, table_cell, table_head, table_header,
    table_row, textarea,
};

use crate::actions::{self, Ctx};
use crate::model::catalog::{RulesState, filtered_rules};

pub fn rules_page(ctx: Ctx) -> impl IntoElement {
    let search = signal(String::new());
    if matches!(ctx.rules.get_untracked(), RulesState::Idle) {
        actions::refresh_rules(ctx);
    }

    super::frame::page_frame(
        vec![rules_toolbar(ctx, search).into_element()],
        vec![rules_body(ctx, search).into_element()],
    )
}

fn rules_toolbar(ctx: Ctx, search: Signal<String>) -> impl IntoElement {
    use nsh_longbridge::Input;
    let field_ref = component_ref::<Input>();
    envboard_ui::chrome::toolbar(vec![
        input()
            .component_ref(&field_ref)
            .value(move || Some(search.get().into()))
            .on_change(move |value: &String| search.set(value.clone()))
            .placeholder("搜索规则集或引用环境")
            .app_class(Some("w-[300px]".into()))
            .into_element(),
        view().flex_1().into_element(),
        button()
            .variant(ButtonVariant::Default)
            .icon(IconName::Plus)
            .loading(move || ctx.rule_editor.get().is_some_and(|editor| editor.busy))
            .on_press(move |_: &_| actions::import_rule(ctx))
            .child("导入规则集")
            .into_element(),
        button()
            .variant(ButtonVariant::Ghost)
            .icon(IconName::LoaderCircle)
            .on_press(move |_: &_| actions::refresh_rules(ctx))
            .child("刷新")
            .into_element(),
    ])
}

fn rules_body(ctx: Ctx, search: Signal<String>) -> AnyElement {
    match ctx.rules.get() {
        RulesState::Idle | RulesState::Loading => {
            envboard_ui::chrome::centered_message("正在读取规则库…")
        }
        RulesState::Failed(error) => envboard_ui::chrome::centered_message(format!(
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
                return envboard_ui::chrome::empty_state(hint);
            }
            view()
                .w_full()
                .p(px(16.0))
                .child(
                    table()
                        .child(
                            table_header().child(
                                table_row()
                                    .child(
                                        table_head()
                                            .app_class(Some("w-[240px]".into()))
                                            .child("规则集"),
                                    )
                                    .child(table_head().child("引用环境"))
                                    .child(
                                        table_head()
                                            .app_class(Some("w-[176px]".into()))
                                            .child("操作"),
                                    ),
                            ),
                        )
                        .child(
                            table_body().children(
                                items
                                    .into_iter()
                                    .map(|item| rule_row(ctx, item).into_element())
                                    .collect::<Vec<_>>(),
                            ),
                        ),
                )
                .into_element()
        }
    }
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
    table_row()
        .child(table_cell().child(envboard_ui::chrome::mono_cell(name)))
        .child(table_cell().child(envboard_ui::chrome::muted_cell(used)))
        .child(
            table_cell().child(
                view()
                    .flex_row()
                    .items_center()
                    .gap(px(4.0))
                    .child(
                        button()
                            .variant(ButtonVariant::Ghost)
                            .size(Size::Sm)
                            .on_press(move |_: &_| {
                                actions::open_rule(ctx, view_name.clone(), false)
                            })
                            .child("查看"),
                    )
                    .child(
                        button()
                            .variant(ButtonVariant::Ghost)
                            .size(Size::Sm)
                            .on_press(move |_: &_| actions::open_rule(ctx, edit_name.clone(), true))
                            .child("编辑"),
                    )
                    .child(
                        button()
                            .variant(ButtonVariant::Ghost)
                            .size(Size::Sm)
                            .on_press(move |_: &_| actions::ask_delete_rule(ctx, &delete_item))
                            .child("删除"),
                    ),
            ),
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
            let editing = editor.draft.editing;
            let name_error = move || {
                ctx.rule_editor.with(|slot| {
                    slot.as_ref()
                        .map(|e| {
                            e.draft.name.is_empty()
                                || !e.draft.name.starts_with(|c: char| c.is_ascii_lowercase())
                        })
                        .unwrap_or(false)
                })
            };

            nsh_longbridge::dialog()
                .open(move || Some(ctx.rule_editor.get().is_some()))
                .on_open_change(move |event: &nsh_longbridge::DialogEvent| {
                    if let nsh_longbridge::DialogEvent::OpenChange(open, _) = event
                        && !open
                    {
                        actions::close_rule(ctx);
                    }
                })
                .child(
                    nsh_longbridge::dialog_content()
                        .app_class(Some("w-[720px]".into()))
                        .child(
                            nsh_longbridge::dialog_header()
                                .child(nsh_longbridge::dialog_title().child(title))
                                .child(
                                    nsh_longbridge::dialog_description()
                                        .child("hosts 风格规则；保存即热应用到绑定环境"),
                                ),
                        )
                        .child(
                            field()
                                .invalid(name_error)
                                .child(field_label().child("规则集名称"))
                                .child(
                                    input()
                                        .value(move || {
                                            Some(
                                                ctx.rule_editor
                                                    .get()
                                                    .map(|e| e.draft.name)
                                                    .unwrap_or_default()
                                                    .into(),
                                            )
                                        })
                                        .on_change(move |next: &String| {
                                            ctx.rule_editor.update(|slot| {
                                                if let Some(editor) = slot {
                                                    editor.draft.name = next.clone();
                                                }
                                            });
                                        })
                                        .placeholder("小写字母开头，限 a-z 0-9 _ -")
                                        .readonly(editing || view_only)
                                        .accessibility_label("规则集名称"),
                                )
                                .child(field_description().child("同名导入即覆盖；编辑态名称只读"))
                                .child(field_error().errors(move || {
                                    FieldErrors::from_iter(
                                        name_error()
                                            .then_some("名称须小写字母开头，限 a-z 0-9 _ -"),
                                    )
                                })),
                        )
                        .child(
                            field()
                                .child(field_label().child("规则正文"))
                                .child(
                                    textarea()
                                        .value(move || {
                                            Some(
                                                ctx.rule_editor
                                                    .get()
                                                    .map(|e| e.draft.text)
                                                    .unwrap_or_default()
                                                    .into(),
                                            )
                                        })
                                        .on_change(move |next: &String| {
                                            ctx.rule_editor.update(|slot| {
                                                if let Some(editor) = slot {
                                                    editor.draft.text = next.clone();
                                                }
                                            });
                                        })
                                        .placeholder("每行一条：IP 域名 [域名…]")
                                        .readonly(view_only)
                                        .accessibility_label("规则正文"),
                                )
                                .child(
                                    field_description()
                                        .child("空行与 # 注释不计入条数；非法行会被跳过"),
                                ),
                        )
                        .child(separator())
                        .child(
                            nsh_longbridge::dialog_footer()
                                .child(
                                    button()
                                        .variant(ButtonVariant::Secondary)
                                        .loading(busy)
                                        .on_press(move |_: &_| actions::close_rule(ctx))
                                        .child("关闭"),
                                )
                                .child(
                                    button()
                                        .variant(ButtonVariant::Default)
                                        .disabled(busy || view_only)
                                        .on_press(move |_: &_| actions::save_rule(ctx))
                                        .child("保存"),
                                ),
                        ),
                )
        },
    )
    .into_element()
}
