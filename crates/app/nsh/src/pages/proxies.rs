//! 上游代理页：表格 + 新建/编辑模态。凭据只进不出（列表只拿 `has_auth` 布尔）。

use nsh_core::prelude::*;
use nsh_longbridge::{
    ButtonVariant, FieldErrors, IconName, Size, button, checkbox, field, field_description,
    field_error, field_label, input, separator, table, table_body, table_cell, table_head,
    table_header, table_row,
};

use crate::actions::{self, Ctx};
use crate::model::catalog::{ProxiesState, filtered_proxies};

pub fn proxies_page(ctx: Ctx) -> impl IntoElement {
    let search = signal(String::new());
    if matches!(ctx.proxies.get_untracked(), ProxiesState::Idle) {
        actions::refresh_proxies(ctx);
    }

    super::frame::page_frame(
        vec![proxies_toolbar(ctx, search).into_element()],
        vec![proxies_body(ctx, search).into_element()],
    )
}

fn proxies_toolbar(ctx: Ctx, search: Signal<String>) -> impl IntoElement {
    use nsh_longbridge::Input;
    let field_ref = component_ref::<Input>();
    envboard_ui::chrome::toolbar(vec![
        input()
            .component_ref(&field_ref)
            .value(move || Some(search.get().into()))
            .on_change(move |value: &String| search.set(value.clone()))
            .placeholder("搜索代理名称、主机、端口或引用环境")
            .app_class(Some("w-[300px]".into()))
            .into_element(),
        view().flex_1().into_element(),
        button()
            .variant(ButtonVariant::Default)
            .icon(IconName::Plus)
            .loading(move || ctx.proxy_editor.get().is_some_and(|editor| editor.busy))
            .on_press(move |_: &_| actions::new_proxy(ctx))
            .child("新建上游代理")
            .into_element(),
        button()
            .variant(ButtonVariant::Ghost)
            .icon(IconName::LoaderCircle)
            .on_press(move |_: &_| actions::refresh_proxies(ctx))
            .child("刷新")
            .into_element(),
    ])
}

fn proxies_body(ctx: Ctx, search: Signal<String>) -> AnyElement {
    match ctx.proxies.get() {
        ProxiesState::Idle | ProxiesState::Loading => {
            envboard_ui::chrome::centered_message("正在读取上游代理…")
        }
        ProxiesState::Failed(error) => envboard_ui::chrome::centered_message(format!(
            "上游代理读取失败：{}",
            crate::wording::error_line(&error)
        )),
        ProxiesState::Ready(items) => {
            let items = filtered_proxies(&items, &search.get());
            if items.is_empty() {
                let hint = if search.get().trim().is_empty() {
                    "还没有上游代理。点「新建上游代理」添加第一条。"
                } else {
                    "没有匹配的上游代理，换个关键词试试。"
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
                                            .app_class(Some("w-[150px]".into()))
                                            .child("上游代理"),
                                    )
                                    .child(
                                        table_head()
                                            .app_class(Some("w-[210px]".into()))
                                            .child("地址"),
                                    )
                                    .child(
                                        table_head()
                                            .app_class(Some("w-[70px]".into()))
                                            .child("鉴权"),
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
                                    .map(|item| proxy_row(ctx, item).into_element())
                                    .collect::<Vec<_>>(),
                            ),
                        ),
                )
                .into_element()
        }
    }
}

fn proxy_row(ctx: Ctx, item: crate::model::catalog::ProxyItem) -> impl IntoElement {
    let name = item.name.clone();
    let edit_name = name.clone();
    let delete_item = item.clone();
    table_row()
        .child(table_cell().child(envboard_ui::chrome::mono_cell(name)))
        .child(table_cell().child(envboard_ui::chrome::mono_cell(item.endpoint())))
        .child(table_cell().child(envboard_ui::chrome::muted_cell(item.auth_label())))
        .child(table_cell().child(envboard_ui::chrome::muted_cell(item.references_label())))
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
                            .on_press(move |_: &_| actions::open_proxy(ctx, edit_name.clone()))
                            .child("编辑"),
                    )
                    .child(
                        button()
                            .variant(ButtonVariant::Ghost)
                            .size(Size::Sm)
                            .on_press(move |_: &_| actions::ask_delete_proxy(ctx, &delete_item))
                            .child("删除"),
                    ),
            ),
        )
}

pub fn proxy_editor(ctx: Ctx) -> AnyElement {
    when(
        move || ctx.proxy_editor.get().is_some(),
        move || {
            let editor = ctx.proxy_editor.get().expect("proxy editor is visible");
            let title = if editor.editing {
                format!("编辑上游代理 {}", editor.draft.name)
            } else {
                "新建上游代理".to_owned()
            };
            let editing = editor.editing;
            let has_auth = editor.has_auth;
            let busy = editor.busy;
            let credential_hint = if has_auth {
                "这个上游代理已配置鉴权：要么重新输入用户名和密码，要么勾选「清除现有鉴权」。"
            } else {
                "用户名与密码要么都填、要么都不填；都留空即不启用鉴权。"
            };

            let name_error = move || {
                ctx.proxy_editor
                    .get()
                    .and_then(|editor| editor.draft.name_error())
            };
            let port_error = move || {
                ctx.proxy_editor
                    .get()
                    .and_then(|editor| editor.draft.port_error())
            };
            let auth_error = move || {
                ctx.proxy_editor
                    .get()
                    .and_then(|editor| editor.draft.auth_pair_error())
            };

            let content = nsh_longbridge::dialog_content()
                .app_class(Some("w-[480px]".into()))
                .child(
                    nsh_longbridge::dialog_header()
                        .child(nsh_longbridge::dialog_title().child(title))
                        .child(
                            nsh_longbridge::dialog_description()
                                .child("密码保存后不再显示；保存成功后草稿即丢弃"),
                        ),
                )
                .child(
                    field()
                        .invalid(move || name_error().is_some())
                        .child(field_label().child("代理名称"))
                        .child(
                            input()
                                .value(move || {
                                    Some(
                                        ctx.proxy_editor
                                            .get()
                                            .map(|editor| editor.draft.name)
                                            .unwrap_or_default()
                                            .into(),
                                    )
                                })
                                .on_change(move |next: &String| {
                                    ctx.proxy_editor.update(|slot| {
                                        if let Some(editor) = slot {
                                            editor.draft.name = next.clone();
                                        }
                                    });
                                })
                                .placeholder("小写字母开头，限 a-z 0-9 _ -")
                                .readonly(editing || busy)
                                .accessibility_label("代理名称"),
                        )
                        .child(field_description().child("编辑态名称只读；新建后不可改名"))
                        .child(field_error().errors(move || FieldErrors::from_iter(name_error()))),
                )
                .child(
                    field().child(field_label().child("主机")).child(
                        input()
                            .value(move || {
                                Some(
                                    ctx.proxy_editor
                                        .get()
                                        .map(|editor| editor.draft.host)
                                        .unwrap_or_default()
                                        .into(),
                                )
                            })
                            .on_change(move |next: &String| {
                                ctx.proxy_editor.update(|slot| {
                                    if let Some(editor) = slot {
                                        editor.draft.host = next.clone();
                                    }
                                });
                            })
                            .placeholder("proxy.example.com 或 10.0.0.9")
                            .readonly(busy)
                            .accessibility_label("主机"),
                    ),
                )
                .child(
                    field()
                        .invalid(move || port_error().is_some())
                        .child(field_label().child("端口"))
                        .child(
                            input()
                                .value(move || {
                                    Some(
                                        ctx.proxy_editor
                                            .get()
                                            .map(|editor| editor.draft.port)
                                            .unwrap_or_default()
                                            .into(),
                                    )
                                })
                                .on_change(move |next: &String| {
                                    ctx.proxy_editor.update(|slot| {
                                        if let Some(editor) = slot {
                                            editor.draft.port = next.clone();
                                        }
                                    });
                                })
                                .placeholder("1-65535")
                                .readonly(busy)
                                .accessibility_label("端口"),
                        )
                        .child(field_error().errors(move || FieldErrors::from_iter(port_error()))),
                )
                .child(
                    field()
                        .invalid(move || auth_error().is_some())
                        .child(field_label().child("用户名"))
                        .child(
                            input()
                                .value(move || {
                                    Some(
                                        ctx.proxy_editor
                                            .get()
                                            .map(|editor| editor.draft.user)
                                            .unwrap_or_default()
                                            .into(),
                                    )
                                })
                                .on_change(move |next: &String| {
                                    ctx.proxy_editor.update(|slot| {
                                        if let Some(editor) = slot {
                                            editor.draft.user = next.clone();
                                        }
                                    });
                                })
                                .placeholder("不预填；留空表示不启用")
                                .readonly(busy)
                                .accessibility_label("用户名"),
                        ),
                )
                .child(
                    field()
                        .invalid(move || auth_error().is_some())
                        .child(field_label().child("密码"))
                        .child(
                            input()
                                .value(move || {
                                    Some(
                                        ctx.proxy_editor
                                            .get()
                                            .map(|editor| editor.draft.password)
                                            .unwrap_or_default()
                                            .into(),
                                    )
                                })
                                .on_change(move |next: &String| {
                                    ctx.proxy_editor.update(|slot| {
                                        if let Some(editor) = slot {
                                            editor.draft.password = next.clone();
                                        }
                                    });
                                })
                                .placeholder("不预填；留空表示不启用")
                                .masked(true)
                                .readonly(busy)
                                .accessibility_label("密码"),
                        )
                        .child(field_description().child(credential_hint))
                        .child(field_error().errors(move || FieldErrors::from_iter(auth_error()))),
                );

            let content = if has_auth {
                content.child(
                    field()
                        .orientation(nsh_longbridge::FieldOrientation::Horizontal)
                        .child(
                            checkbox()
                                .checked(move || {
                                    ctx.proxy_editor
                                        .get()
                                        .is_some_and(|editor| editor.draft.clear_auth)
                                })
                                .on_change(move |next: &bool| {
                                    ctx.proxy_editor.update(|slot| {
                                        if let Some(editor) = slot {
                                            editor.draft.clear_auth = *next;
                                        }
                                    });
                                })
                                .child("清除现有鉴权"),
                        )
                        .child(field_description().child(
                            "勾选后保存，凭据会被一并清空；不勾选则必须重新输入用户名和密码。",
                        )),
                )
            } else {
                content
            };

            nsh_longbridge::dialog()
                .open(move || Some(ctx.proxy_editor.get().is_some()))
                .on_open_change(move |event: &nsh_longbridge::DialogEvent| {
                    if let nsh_longbridge::DialogEvent::OpenChange(open, _) = event
                        && !open
                    {
                        actions::close_proxy(ctx);
                    }
                })
                .child(
                    content.child(separator()).child(
                        nsh_longbridge::dialog_footer()
                            .child(
                                button()
                                    .variant(ButtonVariant::Secondary)
                                    .loading(busy)
                                    .on_press(move |_: &_| actions::close_proxy(ctx))
                                    .child("关闭"),
                            )
                            .child(
                                button()
                                    .variant(ButtonVariant::Default)
                                    .loading(busy)
                                    .on_press(move |_: &_| actions::save_proxy(ctx))
                                    .child("保存"),
                            ),
                    ),
                )
        },
    )
    .into_element()
}
