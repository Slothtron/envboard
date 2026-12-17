//! 上游代理目录：名称 / host:port / 鉴权布尔 / 引用环境，新建、编辑与删除。
//!
//! 凭据只进不出：列表只拿 `ProxyItem` 的 `has_auth` 布尔，编辑框的用户名与密码
//! 从不预填，提交后草稿即丢弃。删除由服务端按引用关系裁决，页面只负责确认与
//! 把 conflict 原样落进页面错误通道。

use nsh_core::prelude::*;

use envboard_ui::forms::{self, ButtonSize, ButtonVariant};
use envboard_ui::primitives as ui;
use envboard_ui::{font as f, metrics as m, tokens as t};

use crate::actions::{self, Ctx};
use crate::model::catalog::{ProxiesState, filtered_proxies};

const COL_PROXY_NAME: f32 = 150.0;
const COL_PROXY_ENDPOINT: f32 = 210.0;
const COL_PROXY_AUTH: f32 = 70.0;
const COL_PROXY_ACTION: f32 = 110.0;

pub fn proxies_page(ctx: Ctx) -> impl IntoElement {
    let search = signal(String::new());
    // 样本数据由 shell 的 harness 播种点一次写入；这里只读信号。
    if matches!(ctx.proxies.get_untracked(), ProxiesState::Idle) {
        actions::refresh_proxies(ctx);
    }

    // 一级目的地：常规卡片骨架（不再嵌在环境页窗格里）。
    // 编辑器模态由 shell 的 modal_host 挂载。
    super::frame::page_frame(
        vec![proxies_toolbar(ctx, search).into_element()],
        vec![proxies_body(ctx, search).into_element()],
    )
}

fn proxies_toolbar(ctx: Ctx, search: Signal<String>) -> impl IntoElement {
    view()
        .h(px(m::BAR_H))
        .w_full()
        .px(px(16.0))
        .flex_row()
        .items_center()
        .child(ui::search_input(
            "搜索代理名称、主机、端口或引用环境",
            search,
        ))
        .child(ui::spacer(12.0))
        .child(view().flex_1())
        .child(forms::button_with_icon_sized(
            "新建代理",
            ButtonVariant::Primary,
            ButtonSize::Compact,
            t::on_brand,
            move || ctx.proxy_editor.get().is_some_and(|editor| editor.busy),
            false,
            ui::IconKind::Plus,
            move || actions::new_proxy(ctx),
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
            move || actions::refresh_proxies(ctx),
        ))
}

fn proxies_body(ctx: Ctx, search: Signal<String>) -> AnyElement {
    match ctx.proxies.get() {
        ProxiesState::Idle | ProxiesState::Loading => ui::centered_message("正在读取上游代理…"),
        ProxiesState::Failed(error) => ui::centered_message(format!(
            "代理目录读取失败：{} · {}",
            error.code.as_str(),
            error.message
        )),
        ProxiesState::Ready(items) => {
            let items = filtered_proxies(&items, &search.get());
            if items.is_empty() {
                let hint = if search.get().trim().is_empty() {
                    "还没有上游代理。点「新建代理」添加第一条。"
                } else {
                    "没有匹配的代理，换个关键词试试。"
                };
                return ui::empty_state(hint);
            }
            view()
                .flex_col()
                .w_full()
                .h_full()
                .children(
                    std::iter::once(proxies_head().into_element())
                        .chain(
                            items
                                .into_iter()
                                .map(|item| proxy_row(ctx, item).into_element()),
                        )
                        .collect::<Vec<_>>(),
                )
                .into_element()
        }
    }
}

/// 与环境页、抓包页同一套表头皮（`HEAD_H` + `page` 底 + 发丝线）；
/// 此前本页无列头，「已鉴权」列的含义要靠读行内容猜。
fn proxies_head() -> impl IntoElement {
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
        .child(ui::head_cell("代理", COL_PROXY_NAME))
        .child(ui::head_cell("地址", COL_PROXY_ENDPOINT))
        .child(ui::head_cell("鉴权", COL_PROXY_AUTH))
        .child(ui::head_cell_grow("引用环境"))
        .child(ui::head_cell("操作", COL_PROXY_ACTION))
}

fn proxy_row(ctx: Ctx, item: crate::model::catalog::ProxyItem) -> impl IntoElement {
    let name = item.name.clone();
    let edit_name = name.clone();
    let delete_item = item.clone();
    view()
        .w_full()
        .min_h(px(m::ROW_H))
        .flex_row()
        .items_center()
        .gap(px(12.0))
        .px(px(16.0))
        .border_b_1()
        .border_color(t::divider)
        .child(ui::mono_cell(name, COL_PROXY_NAME))
        .child(
            view()
                .w(px(COL_PROXY_ENDPOINT))
                .flex_row()
                .items_center()
                .pl(px(12.0))
                .child(
                    text(item.endpoint())
                        .text_size(px(f::CAPTION))
                        .font_family(f::FONT_MONO)
                        .text_color(t::ink_secondary),
                ),
        )
        .child(
            view()
                .w(px(COL_PROXY_AUTH))
                .flex_row()
                .items_center()
                .pl(px(12.0))
                .child(
                    text(item.auth_label())
                        .text_size(px(f::CAPTION))
                        .font_family(f::FONT_TEXT)
                        .text_color(t::ink_secondary),
                ),
        )
        .child(
            view()
                .flex_1()
                .flex_row()
                .items_center()
                .pl(px(12.0))
                .child(
                    text(item.references_label())
                        .text_size(px(f::CAPTION))
                        .font_family(f::FONT_TEXT)
                        .text_color(t::ink_tertiary),
                ),
        )
        .child(
            view()
                .w(px(COL_PROXY_ACTION))
                .flex_row()
                .items_center()
                .pl(px(6.0))
                .child(forms::button(
                    "编辑",
                    ButtonVariant::Text,
                    move || false,
                    move || actions::open_proxy(ctx, edit_name.clone()),
                ))
                .child(forms::button_with_ink(
                    "删除",
                    ButtonVariant::Text,
                    t::critical,
                    move || false,
                    move || actions::ask_delete_proxy(ctx, &delete_item),
                )),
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
                "该代理已配置鉴权：留空且未勾选「清除鉴权」时无法保存。"
            } else {
                "用户名与密码必须同时填写；留空即不启用鉴权。"
            };
            // 字段级错误（F2）：判据在 ProxyDraft 的 *_error 方法，这里只接线。
            let mut name_field = forms::form_field(
                "代理名称",
                forms::invalid(
                    forms::text_input(
                        move || {
                            ctx.proxy_editor
                                .get()
                                .map(|editor| editor.draft.name)
                                .unwrap_or_default()
                        },
                        move |next: &str| {
                            ctx.proxy_editor.update(|slot| {
                                if let Some(editor) = slot {
                                    editor.draft.name = next.to_owned();
                                }
                            });
                        },
                        "小写字母开头，限 a-z 0-9 _ -",
                    )
                    .readonly(editing || busy),
                    move || {
                        ctx.proxy_editor
                            .get()
                            .is_some_and(|editor| editor.draft.name_error().is_some())
                    },
                ),
            );
            name_field = match editor.draft.name_error() {
                Some(msg) => name_field.error(msg),
                None => name_field.description("编辑态名称只读；新建后不可改名"),
            };
            let mut port_field = forms::form_field(
                "端口",
                forms::invalid(
                    forms::text_input(
                        move || {
                            ctx.proxy_editor
                                .get()
                                .map(|editor| editor.draft.port)
                                .unwrap_or_default()
                        },
                        move |next: &str| {
                            ctx.proxy_editor.update(|slot| {
                                if let Some(editor) = slot {
                                    editor.draft.port = next.to_owned();
                                }
                            });
                        },
                        "1..=65535",
                    )
                    .readonly(busy),
                    move || {
                        ctx.proxy_editor
                            .get()
                            .is_some_and(|editor| editor.draft.port_error().is_some())
                    },
                ),
            );
            if let Some(msg) = editor.draft.port_error() {
                port_field = port_field.error(msg);
            }
            let auth_invalid = move || {
                ctx.proxy_editor
                    .get()
                    .is_some_and(|editor| editor.draft.auth_pair_error().is_some())
            };
            let user_field = forms::form_field(
                "用户名",
                forms::invalid(
                    forms::text_input(
                        move || {
                            ctx.proxy_editor
                                .get()
                                .map(|editor| editor.draft.user)
                                .unwrap_or_default()
                        },
                        move |next: &str| {
                            ctx.proxy_editor.update(|slot| {
                                if let Some(editor) = slot {
                                    editor.draft.user = next.to_owned();
                                }
                            });
                        },
                        "不预填；留空表示不启用",
                    )
                    .readonly(busy),
                    auth_invalid,
                ),
            );
            let mut password_field = forms::form_field(
                "密码",
                forms::invalid(
                    forms::masked_input(
                        move || {
                            ctx.proxy_editor
                                .get()
                                .map(|editor| editor.draft.password)
                                .unwrap_or_default()
                        },
                        move |next: &str| {
                            ctx.proxy_editor.update(|slot| {
                                if let Some(editor) = slot {
                                    editor.draft.password = next.to_owned();
                                }
                            });
                        },
                        "不预填；留空表示不启用",
                    )
                    .readonly(busy),
                    auth_invalid,
                ),
            );
            password_field = match editor.draft.auth_pair_error() {
                Some(msg) => password_field.error(msg),
                None => password_field.description(credential_hint),
            };
            let mut body: Vec<AnyElement> = vec![
                name_field.into_element(),
                forms::form_field(
                    "主机",
                    forms::text_input(
                        move || {
                            ctx.proxy_editor
                                .get()
                                .map(|editor| editor.draft.host)
                                .unwrap_or_default()
                        },
                        move |next: &str| {
                            ctx.proxy_editor.update(|slot| {
                                if let Some(editor) = slot {
                                    editor.draft.host = next.to_owned();
                                }
                            });
                        },
                        "proxy.example.com 或 10.0.0.9",
                    )
                    .readonly(busy),
                )
                .into_element(),
                port_field.into_element(),
                user_field.into_element(),
                password_field.into_element(),
            ];
            if has_auth {
                body.push(
                    view()
                        .w_full()
                        .flex_col()
                        .gap(px(m::FIELD_GAP))
                        .child(forms::checkbox(
                            "清除现有鉴权",
                            move || {
                                ctx.proxy_editor
                                    .get()
                                    .is_some_and(|editor| editor.draft.clear_auth)
                            },
                            move |next: bool| {
                                ctx.proxy_editor.update(|slot| {
                                    if let Some(editor) = slot {
                                        editor.draft.clear_auth = next;
                                    }
                                });
                            },
                            busy,
                        ))
                        .child(
                            text(
                                "勾选后保存，凭据会被一并清空；不勾选则必须重新输入用户名和密码。",
                            )
                            .text_size(px(f::CAPTION))
                            .font_family(f::FONT_TEXT)
                            .text_color(t::ink_tertiary),
                        )
                        .into_element(),
                );
            }
            let footer = vec![
                forms::button(
                    "关闭",
                    ButtonVariant::Secondary,
                    move || busy,
                    move || actions::close_proxy(ctx),
                )
                .into_element(),
                forms::button(
                    "保存",
                    ButtonVariant::Primary,
                    move || busy,
                    move || actions::save_proxy(ctx),
                )
                .into_element(),
            ];
            let shell = ui::dialog_shell(
                m::DIALOG_W,
                title.clone(),
                "凭据只进不出；保存成功后草稿即丢弃",
            );
            nsh_base::dialog()
                .label(title)
                .animation(ModalAnimation::Fade)
                .on_cancel(move || actions::close_proxy(ctx))
                .child(shell(body, footer).into_element())
        },
    )
    .into_element()
}
