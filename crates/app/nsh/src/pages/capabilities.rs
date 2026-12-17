//! 扩展能力实例目录：表格 + 新建/编辑模态。凭据只进不出。

use nsh_core::prelude::*;
use nsh_longbridge::{
    ButtonVariant, IconName, SelectItem, Size, button, field, field_description, field_label,
    input, select, separator, switch, table, table_body, table_cell, table_head, table_header,
    table_row, textarea,
};

use crate::actions::{self, Ctx};
use crate::model::catalog::{CapabilitiesState, CapabilityItem, CapabilityKindsState};

pub fn capabilities_page(ctx: Ctx) -> impl IntoElement {
    if matches!(ctx.capabilities.get_untracked(), CapabilitiesState::Idle) {
        actions::refresh_capabilities(ctx);
    }

    super::frame::page_frame(
        vec![capabilities_toolbar(ctx).into_element()],
        vec![capabilities_body(ctx).into_element()],
    )
}

fn capabilities_toolbar(ctx: Ctx) -> impl IntoElement {
    let kinds_empty = matches!(
        ctx.capability_kinds.get(),
        CapabilityKindsState::Ready(ref kinds) if kinds.is_empty()
    );
    envboard_ui::chrome::toolbar(vec![
        view().flex_1().into_element(),
        button()
            .variant(ButtonVariant::Default)
            .icon(IconName::Plus)
            .disabled(move || {
                kinds_empty
                    || ctx
                        .capability_editor
                        .get()
                        .is_some_and(|editor| editor.busy)
            })
            .on_press(move |_: &_| actions::new_capability(ctx))
            .child("新建能力实例")
            .into_element(),
        button()
            .variant(ButtonVariant::Ghost)
            .icon(IconName::LoaderCircle)
            .on_press(move |_: &_| actions::refresh_capabilities(ctx))
            .child("刷新")
            .into_element(),
    ])
}

fn capabilities_body(ctx: Ctx) -> AnyElement {
    match ctx.capabilities.get() {
        CapabilitiesState::Idle | CapabilitiesState::Loading => {
            envboard_ui::chrome::centered_message("正在读取扩展能力实例…")
        }
        CapabilitiesState::Failed(error) => envboard_ui::chrome::centered_message(format!(
            "能力实例目录读取失败：{} · {}",
            error.code.as_str(),
            error.message
        )),
        CapabilitiesState::Ready(items) => {
            if items.is_empty() {
                return envboard_ui::chrome::empty_state(
                    "还没有扩展能力实例。点「新建能力实例」添加第一条。",
                );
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
                                            .app_class(Some("w-[150px]".into()))
                                            .child("实例"),
                                    )
                                    .child(
                                        table_head()
                                            .app_class(Some("w-[100px]".into()))
                                            .child("kind"),
                                    )
                                    .child(
                                        table_head()
                                            .app_class(Some("w-[160px]".into()))
                                            .child("锚点"),
                                    )
                                    .child(
                                        table_head()
                                            .app_class(Some("w-[80px]".into()))
                                            .child("错误策略"),
                                    )
                                    .child(
                                        table_head()
                                            .app_class(Some("w-[70px]".into()))
                                            .child("启用"),
                                    )
                                    .child(
                                        table_head()
                                            .app_class(Some("w-[90px]".into()))
                                            .child("预算"),
                                    )
                                    .child(
                                        table_head()
                                            .app_class(Some("w-[70px]".into()))
                                            .child("凭据"),
                                    )
                                    .child(table_head().child("引用环境"))
                                    .child(
                                        table_head()
                                            .app_class(Some("w-[110px]".into()))
                                            .child("操作"),
                                    ),
                            ),
                        )
                        .child(
                            table_body().children(
                                items
                                    .into_iter()
                                    .map(|item| capability_row(ctx, item).into_element())
                                    .collect::<Vec<_>>(),
                            ),
                        ),
                )
                .into_element()
        }
    }
}

fn capability_row(ctx: Ctx, item: CapabilityItem) -> impl IntoElement {
    let name = item.name.clone();
    let edit_name = name.clone();
    let delete_item = item.clone();
    let kind = item.kind.clone();
    let anchor = item.anchor_label().to_owned();
    let on_error = item.on_error.clone();
    let enabled = item.enabled_label().to_owned();
    let budget = item.budget_label().to_owned();
    let secrets = item.secrets_label().to_owned();
    let references = item.references_label().to_owned();
    table_row()
        .child(table_cell().child(envboard_ui::chrome::mono_cell(name)))
        .child(table_cell().child(envboard_ui::chrome::muted_cell(kind)))
        .child(table_cell().child(envboard_ui::chrome::muted_cell(anchor)))
        .child(table_cell().child(envboard_ui::chrome::muted_cell(on_error)))
        .child(table_cell().child(envboard_ui::chrome::muted_cell(enabled)))
        .child(table_cell().child(envboard_ui::chrome::muted_cell(budget)))
        .child(table_cell().child(envboard_ui::chrome::muted_cell(secrets)))
        .child(table_cell().child(envboard_ui::chrome::muted_cell(references)))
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
                            .on_press(move |_: &_| actions::open_capability(ctx, edit_name.clone()))
                            .child("编辑"),
                    )
                    .child(
                        button()
                            .variant(ButtonVariant::Ghost)
                            .size(Size::Sm)
                            .on_press(move |_: &_| {
                                actions::ask_delete_capability(ctx, &delete_item)
                            })
                            .child("删除"),
                    ),
            ),
        )
}

pub fn capability_editor(ctx: Ctx) -> AnyElement {
    when(
        move || ctx.capability_editor.get().is_some(),
        move || {
            let editor = ctx
                .capability_editor
                .get()
                .expect("capability editor is visible");
            let editing = editor.draft.editing();
            let has_secrets = editor.draft.has_secrets();
            let busy = editor.busy;
            let title = if editing {
                format!("编辑扩展能力实例 {}", editor.draft.name)
            } else {
                "新建扩展能力实例".to_owned()
            };
            let (kind_items, kinds_ready) = match ctx.capability_kinds.get() {
                CapabilityKindsState::Ready(kinds) => (
                    kinds
                        .iter()
                        .map(|k| SelectItem::new(k.clone(), k.clone()))
                        .collect::<Vec<_>>(),
                    !kinds.is_empty(),
                ),
                _ => (Vec::new(), false),
            };
            let anchor_items = vec![
                SelectItem::new("pre_target", "pre_target（目标前）"),
                SelectItem::new("pre_body", "pre_body（请求体前）"),
                SelectItem::new("post_body", "post_body（请求体后）"),
            ];
            let policy_items = vec![
                SelectItem::new("fail", "fail（整条失败）"),
                SelectItem::new("skip", "skip（跳过本步）"),
            ];
            let kind_hint = if kinds_ready {
                "仅已在宿主注册的 kind 可新建；改名 = 新条目，编辑态名称只读"
            } else {
                "当前无可用 kind（宿主尚未注册任何真实能力类型）"
            };
            let credential_hint = if has_secrets {
                "留空 = 清空已有凭据（put 整体覆盖）；如需保留请重新输入 ak 与 sk"
            } else {
                "ak / sk 只进不出，不回填；留空即不设置凭据。必填项由所选 kind 校验"
            };
            let config_hint = if editing {
                "每行一个 key=value（空行忽略）。视图不回显 config：留空保存 = 清空配置"
            } else {
                "每行一个 key=value（空行忽略）；如 header=x-signature"
            };

            let content = nsh_longbridge::dialog_content()
                .app_class(Some("w-[480px]".into()))
                .child(
                    nsh_longbridge::dialog_header()
                        .child(nsh_longbridge::dialog_title().child(title))
                        .child(
                            nsh_longbridge::dialog_description()
                                .child("凭据只进不出；保存成功后草稿即丢弃"),
                        ),
                )
                .child(
                    field()
                        .child(field_label().child("实例名称"))
                        .child(
                            input()
                                .value(move || {
                                    Some(
                                        ctx.capability_editor
                                            .get()
                                            .map(|editor| editor.draft.name)
                                            .unwrap_or_default()
                                            .into(),
                                    )
                                })
                                .on_change(move |next: &String| {
                                    ctx.capability_editor.update(|slot| {
                                        if let Some(editor) = slot {
                                            editor.draft.name = next.clone();
                                        }
                                    });
                                })
                                .placeholder("小写字母开头，限 a-z 0-9 _ -")
                                .readonly(editing || busy)
                                .accessibility_label("实例名称"),
                        )
                        .child(field_description().child("编辑态名称只读；改名 = 新建一条")),
                )
                .child(
                    field()
                        .child(field_label().child("能力类型（kind）"))
                        .child(
                            select()
                                .items(kind_items)
                                .value(move || {
                                    ctx.capability_editor
                                        .get()
                                        .map(|editor| editor.draft.kind)
                                        .filter(|value| !value.is_empty())
                                        .map(Into::into)
                                })
                                .on_change(move |selected: &Option<SharedString>| {
                                    let next = selected
                                        .as_ref()
                                        .map(|value| value.to_string())
                                        .unwrap_or_default();
                                    ctx.capability_editor.update(|slot| {
                                        if let Some(editor) = slot {
                                            editor.draft.kind = next;
                                        }
                                    });
                                })
                                .placeholder("选择一种已注册的 kind")
                                .disabled(busy || !kinds_ready)
                                .accessibility_label("能力类型"),
                        )
                        .child(field_description().child(kind_hint)),
                )
                .child(
                    field().child(field_label().child("锚点")).child(
                        select()
                            .items(anchor_items)
                            .value(move || {
                                ctx.capability_editor
                                    .get()
                                    .map(|editor| editor.draft.anchor)
                                    .filter(|value| !value.is_empty())
                                    .map(Into::into)
                            })
                            .on_change(move |selected: &Option<SharedString>| {
                                let next = selected
                                    .as_ref()
                                    .map(|value| value.to_string())
                                    .unwrap_or_default();
                                ctx.capability_editor.update(|slot| {
                                    if let Some(editor) = slot {
                                        editor.draft.anchor = next;
                                    }
                                });
                            })
                            .placeholder("post_body（请求体后）")
                            .disabled(busy)
                            .accessibility_label("锚点"),
                    ),
                )
                .child(
                    field().child(field_label().child("错误策略")).child(
                        select()
                            .items(policy_items)
                            .value(move || {
                                ctx.capability_editor
                                    .get()
                                    .map(|editor| editor.draft.on_error)
                                    .filter(|value| !value.is_empty())
                                    .map(Into::into)
                            })
                            .on_change(move |selected: &Option<SharedString>| {
                                let next = selected
                                    .as_ref()
                                    .map(|value| value.to_string())
                                    .unwrap_or_default();
                                ctx.capability_editor.update(|slot| {
                                    if let Some(editor) = slot {
                                        editor.draft.on_error = next;
                                    }
                                });
                            })
                            .placeholder("fail（整条失败）")
                            .disabled(busy)
                            .accessibility_label("错误策略"),
                    ),
                )
                .child(
                    field()
                        .orientation(nsh_longbridge::FieldOrientation::Horizontal)
                        .child(
                            switch()
                                .checked(move || {
                                    ctx.capability_editor
                                        .get()
                                        .is_some_and(|editor| editor.draft.enabled)
                                })
                                .on_change(move |next: &bool| {
                                    ctx.capability_editor.update(|slot| {
                                        if let Some(editor) = slot {
                                            editor.draft.enabled = *next;
                                        }
                                    });
                                })
                                .child("启用"),
                        ),
                )
                .child(
                    field()
                        .child(field_label().child("预算（budget_ms，可选）"))
                        .child(
                            input()
                                .value(move || {
                                    Some(
                                        ctx.capability_editor
                                            .get()
                                            .map(|editor| editor.draft.budget_ms)
                                            .unwrap_or_default()
                                            .into(),
                                    )
                                })
                                .on_change(move |next: &String| {
                                    ctx.capability_editor.update(|slot| {
                                        if let Some(editor) = slot {
                                            editor.draft.budget_ms = next.clone();
                                        }
                                    });
                                })
                                .placeholder("留空 = 无限制（1..=60000 毫秒）")
                                .readonly(busy)
                                .accessibility_label("预算"),
                        ),
                )
                .child(
                    field()
                        .child(field_label().child("配置（config，每行 key=value）"))
                        .child(
                            textarea()
                                .value(move || {
                                    Some(
                                        ctx.capability_editor
                                            .get()
                                            .map(|editor| editor.draft.config_text)
                                            .unwrap_or_default()
                                            .into(),
                                    )
                                })
                                .on_change(move |next: &String| {
                                    ctx.capability_editor.update(|slot| {
                                        if let Some(editor) = slot {
                                            editor.draft.config_text = next.clone();
                                        }
                                    });
                                })
                                .placeholder("header=authorization")
                                .readonly(busy)
                                .accessibility_label("配置"),
                        )
                        .child(field_description().child(config_hint)),
                )
                .child(
                    field()
                        .child(field_label().child("访问密钥 ak（写-only）"))
                        .child(
                            input()
                                .value(move || {
                                    Some(
                                        ctx.capability_editor
                                            .get()
                                            .map(|editor| editor.draft.ak)
                                            .unwrap_or_default()
                                            .into(),
                                    )
                                })
                                .on_change(move |next: &String| {
                                    ctx.capability_editor.update(|slot| {
                                        if let Some(editor) = slot {
                                            editor.draft.ak = next.clone();
                                        }
                                    });
                                })
                                .placeholder("不回填；留空按整体覆盖语义处理")
                                .masked(true)
                                .readonly(busy)
                                .accessibility_label("访问密钥 ak"),
                        ),
                )
                .child(
                    field()
                        .child(field_label().child("签名密钥 sk（写-only）"))
                        .child(
                            input()
                                .value(move || {
                                    Some(
                                        ctx.capability_editor
                                            .get()
                                            .map(|editor| editor.draft.sk)
                                            .unwrap_or_default()
                                            .into(),
                                    )
                                })
                                .on_change(move |next: &String| {
                                    ctx.capability_editor.update(|slot| {
                                        if let Some(editor) = slot {
                                            editor.draft.sk = next.clone();
                                        }
                                    });
                                })
                                .placeholder("不回填；留空按整体覆盖语义处理")
                                .masked(true)
                                .readonly(busy)
                                .accessibility_label("签名密钥 sk"),
                        )
                        .child(field_description().child(credential_hint)),
                );

            nsh_longbridge::dialog()
                .open(move || Some(ctx.capability_editor.get().is_some()))
                .on_open_change(move |event: &nsh_longbridge::DialogEvent| {
                    if let nsh_longbridge::DialogEvent::OpenChange(open, _) = event
                        && !open
                    {
                        actions::close_capability(ctx);
                    }
                })
                .child(
                    content.child(separator()).child(
                        nsh_longbridge::dialog_footer()
                            .child(
                                button()
                                    .variant(ButtonVariant::Secondary)
                                    .loading(busy)
                                    .on_press(move |_: &_| actions::close_capability(ctx))
                                    .child("关闭"),
                            )
                            .child(
                                button()
                                    .variant(ButtonVariant::Default)
                                    .loading(busy)
                                    .disabled(!editing && !kinds_ready)
                                    .on_press(move |_: &_| actions::save_capability(ctx))
                                    .child("保存"),
                            ),
                    ),
                )
        },
    )
    .into_element()
}
