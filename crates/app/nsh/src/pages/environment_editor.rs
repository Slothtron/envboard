use nsh_core::prelude::*;

use nsh_longbridge::{
    ButtonVariant, FieldErrors, IconName, SelectItem, Size, button, checkbox, field,
    field_description, field_error, field_label, input, select, textarea,
};

use crate::actions::{self, Ctx};
use crate::model::Health;
use crate::model::catalog::{CapabilitiesState, ProxiesState, RulesState};

pub fn env_editor(ctx: Ctx) -> AnyElement {
    when(
        move || ctx.env_editor.get().is_some(),
        move || {
            let editor = ctx.env_editor.get().expect("env editor is visible");
            let editing = editor.draft.is_editing();
            let name = editor.draft.name.clone();
            let busy = editor.busy;
            let locked = ctx
                .envs
                .get()
                .iter()
                .find(|env| env.name == name)
                .is_some_and(|env| !matches!(env.health, Health::Stopped));

            let rule_items = {
                let mut items = vec![SelectItem::new("", "不绑定规则")];
                if let RulesState::Ready(names) = ctx.rules.get() {
                    items.extend(
                        names
                            .into_iter()
                            .map(|name| SelectItem::new(name.clone(), name)),
                    );
                }
                items
            };
            let proxy_items = {
                let mut items = vec![SelectItem::new("", "直连")];
                if let ProxiesState::Ready(proxies) = ctx.proxies.get() {
                    items.extend(
                        proxies
                            .into_iter()
                            .map(|proxy| SelectItem::new(proxy.name.clone(), proxy.name)),
                    );
                }
                items
            };
            // 扩展能力绑定：已绑定按序（↑↓ 移位、× 移除）；未绑定只列未绑定项，
            // 点选追加到末尾 = 执行序末尾。重复绑定由后端响亮拒绝，这里只做
            // 防呆（添加列表不列已绑定项），不维护第二份规则。
            let bound_capabilities = editor.draft.capabilities.clone();
            let available_capabilities: Vec<String> = match ctx.capabilities.get() {
                CapabilitiesState::Ready(items) => items
                    .into_iter()
                    .map(|item| item.name)
                    .filter(|name| !bound_capabilities.contains(name))
                    .collect(),
                _ => Vec::new(),
            };
            let capability_add_items: Vec<SelectItem> = available_capabilities
                .iter()
                .map(|name| SelectItem::new(name.clone(), name.clone()))
                .collect();
            // 绑定区不是单个 FormControl（是行列表 + 添加下拉）：用 section_label
            // + 说明文案自组一块，与 form_field 同一文字阶，仍走 ui 原语组合。
            let capabilities_field = {
                let mut column = field().child(field_label().child("扩展能力（按执行序）"));
                if bound_capabilities.is_empty() {
                    column = column.child(field_description().child("未绑定任何扩展能力"));
                } else {
                    for (index, bound) in bound_capabilities.iter().enumerate() {
                        column =
                            column.child(capability_bound_row(ctx, index, bound.clone(), busy));
                    }
                }
                column
                    .child(
                        select()
                            .items(capability_add_items)
                            .placeholder("添加未绑定的能力实例…")
                            .disabled(busy)
                            .accessibility_label("添加扩展能力")
                            .on_change(move |selected: &Option<SharedString>| {
                                let Some(name) = selected.as_ref() else {
                                    return;
                                };
                                let name = name.to_string();
                                ctx.env_editor.update(|slot| {
                                    if let Some(editor) = slot
                                        && !editor.draft.capabilities.contains(&name)
                                    {
                                        editor.draft.capabilities.push(name);
                                    }
                                });
                            }),
                    )
                    .child(field_description().child("数组序即执行序；保存时整体替换该绑定列表"))
                    .into_element()
            };

            let title = if editing {
                format!("编辑环境 {name}")
            } else {
                "新建环境".to_owned()
            };
            let note = if locked {
                "运行中的环境只能保存热字段；名称、监听与凭据需先停止"
            } else {
                "热字段即时生效；名称、监听与凭据字段保存后需重启实例"
            };

            // 字段级错误（F2）：判据在 model 的 name_error/port_error，这里只接线。
            let name_error = move || {
                ctx.env_editor
                    .get()
                    .and_then(|editor| editor.draft.name_error())
            };
            let name_field = field()
                .invalid(move || name_error().is_some())
                .child(field_label().child("环境名称"))
                .child(
                    input()
                        .value(move || {
                            Some(
                                ctx.env_editor
                                    .get()
                                    .map(|editor| editor.draft.name)
                                    .unwrap_or_default()
                                    .into(),
                            )
                        })
                        .on_change(set_text(|draft, next| draft.name = next.to_owned(), ctx))
                        .placeholder("例如 dev")
                        .readonly(locked || editing || busy)
                        .accessibility_label("环境名称"),
                )
                .child(field_description().child("编辑态名称只读；新建后默认为停止态"))
                .child(field_error().errors(move || FieldErrors::from_iter(name_error())));
            let port_error = move || {
                ctx.env_editor
                    .get()
                    .and_then(|editor| editor.draft.port_error())
            };
            let auto_port = editor.draft.auto_port;
            let port_field = field()
                .invalid(move || port_error().is_some())
                .child(field_label().child("端口"))
                .child(
                    input()
                        .value(move || {
                            Some(
                                ctx.env_editor
                                    .get()
                                    .map(|editor| editor.draft.listen_port)
                                    .unwrap_or_default()
                                    .into(),
                            )
                        })
                        .on_change(set_text(
                            |draft, next| draft.listen_port = next.to_owned(),
                            ctx,
                        ))
                        .placeholder("1..=65535")
                        .readonly(locked || busy || !auto_port)
                        .accessibility_label("端口"),
                )
                .child(field_error().errors(move || FieldErrors::from_iter(port_error())));

            let body = vec![
                name_field.into_element(),
                field()
                    .child(field_label().child("监听地址"))
                    .child(
                        input()
                            .value(move || {
                                Some(
                                    ctx.env_editor
                                        .get()
                                        .map(|editor| editor.draft.listen_host)
                                        .unwrap_or_default()
                                        .into(),
                                )
                            })
                            .on_change(set_text(
                                |draft, next| draft.listen_host = next.to_owned(),
                                ctx,
                            ))
                            .placeholder("127.0.0.1")
                            .readonly(locked || busy)
                            .accessibility_label("监听地址"),
                    )
                    .into_element(),
                port_field.into_element(),
                field()
                    .orientation(nsh_longbridge::FieldOrientation::Horizontal)
                    .child(
                        checkbox()
                            .checked(move || {
                                ctx.env_editor
                                    .get()
                                    .is_some_and(|editor| editor.draft.auto_port)
                            })
                            .disabled(editing || locked || busy)
                            .on_change(move |on: &bool| {
                                ctx.env_editor.update(|slot| {
                                    if let Some(editor) = slot {
                                        editor.draft.auto_port = *on;
                                    }
                                });
                            })
                            .child("自动分配端口"),
                    )
                    .into_element(),
                field()
                    .child(field_label().child("规则集"))
                    .child(
                        select()
                            .items(rule_items)
                            .value(move || {
                                ctx.env_editor
                                    .get()
                                    .and_then(|editor| editor.draft.rules)
                                    .map(Into::into)
                            })
                            .on_change(move |selected: &Option<SharedString>| {
                                let next = selected.as_ref().and_then(|value| {
                                    (!value.is_empty()).then(|| value.to_string())
                                });
                                ctx.env_editor.update(|slot| {
                                    if let Some(editor) = slot {
                                        editor.draft.rules = next;
                                    }
                                });
                            })
                            .placeholder("不绑定规则")
                            .disabled(busy)
                            .accessibility_label("规则集"),
                    )
                    .into_element(),
                field()
                    .child(field_label().child("上游代理"))
                    .child(
                        select()
                            .items(proxy_items)
                            .value(move || {
                                ctx.env_editor
                                    .get()
                                    .and_then(|editor| editor.draft.upstream)
                                    .map(Into::into)
                            })
                            .on_change(move |selected: &Option<SharedString>| {
                                let next = selected.as_ref().and_then(|value| {
                                    (!value.is_empty()).then(|| value.to_string())
                                });
                                ctx.env_editor.update(|slot| {
                                    if let Some(editor) = slot {
                                        editor.draft.upstream = next;
                                    }
                                });
                            })
                            .placeholder("直连")
                            .disabled(busy)
                            .accessibility_label("上游代理"),
                    )
                    .into_element(),
                capabilities_field,
                field()
                    .child(field_label().child("描述"))
                    .child(
                        input()
                            .value(move || {
                                Some(
                                    ctx.env_editor
                                        .get()
                                        .map(|editor| editor.draft.description)
                                        .unwrap_or_default()
                                        .into(),
                                )
                            })
                            .on_change(set_text(
                                |draft, next| draft.description = next.to_owned(),
                                ctx,
                            ))
                            .placeholder("一句话说明用途")
                            .accessibility_label("描述"),
                    )
                    .into_element(),
                field()
                    .child(field_label().child("insecure_hosts（每行一个完整域名）"))
                    .child(
                        textarea()
                            .value(move || {
                                Some(
                                    ctx.env_editor
                                        .get()
                                        .map(|editor| editor.draft.insecure_hosts)
                                        .unwrap_or_default()
                                        .into(),
                                )
                            })
                            .on_change(set_text(
                                |draft, next| draft.insecure_hosts = next.to_owned(),
                                ctx,
                            ))
                            .placeholder("api.example.com")
                            .accessibility_label("insecure_hosts"),
                    )
                    .child(field_description().child("精确域名放宽上游校验；不接受通配符"))
                    .into_element(),
                field()
                    .child(field_label().child("mitm_hosts（每行一个完整域名）"))
                    .child(
                        textarea()
                            .value(move || {
                                Some(
                                    ctx.env_editor
                                        .get()
                                        .map(|editor| editor.draft.mitm_hosts)
                                        .unwrap_or_default()
                                        .into(),
                                )
                            })
                            .on_change(set_text(
                                |draft, next| draft.mitm_hosts = next.to_owned(),
                                ctx,
                            ))
                            .placeholder("留空 = 全部解密")
                            .accessibility_label("mitm_hosts"),
                    )
                    .child(
                        field_description()
                            .child("名单外的 CONNECT 为盲隧道；留空表示解密全部 HTTPS"),
                    )
                    .into_element(),
                field()
                    .orientation(nsh_longbridge::FieldOrientation::Horizontal)
                    .child(
                        checkbox()
                            .checked(move || {
                                ctx.env_editor
                                    .get()
                                    .is_some_and(|editor| editor.draft.capture)
                            })
                            .disabled(busy)
                            .on_change(move |on: &bool| {
                                ctx.env_editor.update(|slot| {
                                    if let Some(editor) = slot {
                                        editor.draft.capture = *on;
                                    }
                                });
                            })
                            .child("记录抓包"),
                    )
                    .into_element(),
                field()
                    .child(field_label().child("代理用户名"))
                    .child(
                        input()
                            .value(move || {
                                Some(
                                    ctx.env_editor
                                        .get()
                                        .map(|editor| editor.draft.proxy_user)
                                        .unwrap_or_default()
                                        .into(),
                                )
                            })
                            .on_change(set_text(
                                |draft, next| draft.proxy_user = next.to_owned(),
                                ctx,
                            ))
                            .placeholder("留空 = 保留现有配置")
                            .readonly(locked || busy)
                            .accessibility_label("代理用户名"),
                    )
                    .into_element(),
                field()
                    .child(field_label().child("代理密码"))
                    .child(
                        input()
                            .value(move || {
                                Some(
                                    ctx.env_editor
                                        .get()
                                        .map(|editor| editor.draft.proxy_password)
                                        .unwrap_or_default()
                                        .into(),
                                )
                            })
                            .on_change(set_text(
                                |draft, next| draft.proxy_password = next.to_owned(),
                                ctx,
                            ))
                            .placeholder("留空 = 保留现有配置")
                            .masked(true)
                            .readonly(locked || busy)
                            .accessibility_label("代理密码"),
                    )
                    .into_element(),
                field()
                    .orientation(nsh_longbridge::FieldOrientation::Horizontal)
                    .child(
                        checkbox()
                            .checked(move || {
                                ctx.env_editor
                                    .get()
                                    .is_some_and(|editor| editor.draft.clear_auth)
                            })
                            .disabled(locked || busy)
                            .on_change(move |on: &bool| {
                                ctx.env_editor.update(|slot| {
                                    if let Some(editor) = slot {
                                        editor.draft.clear_auth = *on;
                                    }
                                });
                            })
                            .child("清除现有鉴权"),
                    )
                    .into_element(),
            ];
            nsh_longbridge::dialog()
                .open(move || Some(ctx.env_editor.get().is_some()))
                .on_open_change(move |event: &nsh_longbridge::DialogEvent| {
                    if let nsh_longbridge::DialogEvent::OpenChange(open, _) = event
                        && !open
                    {
                        actions::close_env(ctx);
                    }
                })
                .child(
                    nsh_longbridge::dialog_content()
                        .app_class(Some("w-[760px]".into()))
                        .child(
                            nsh_longbridge::dialog_header()
                                .child(nsh_longbridge::dialog_title().child(title))
                                .child(nsh_longbridge::dialog_description().child(note)),
                        )
                        // 长表单：正文自己滚，header 与 footer 不动。
                        .child(
                            nsh_longbridge::scroll_area()
                                .app_class(Some("flex-auto".into()))
                                .child(view().flex_col().gap(px(16.0)).children(body)),
                        )
                        .child(
                            nsh_longbridge::dialog_footer()
                                .child(
                                    button()
                                        .variant(ButtonVariant::Secondary)
                                        .loading(busy)
                                        .on_press(move |_: &_| actions::close_env(ctx))
                                        .child("取消"),
                                )
                                .child(
                                    button()
                                        .variant(ButtonVariant::Default)
                                        .loading(busy)
                                        .on_press(move |_: &_| actions::save_env(ctx))
                                        .child("保存"),
                                ),
                        ),
                )
        },
    )
    .into_element()
}

fn set_text(
    apply: impl Fn(&mut crate::model::form::EnvDraft, &str) + Copy + 'static,
    ctx: Ctx,
) -> impl Fn(&String) + 'static {
    move |next: &String| {
        ctx.env_editor.update(|slot| {
            if let Some(editor) = slot {
                apply(&mut editor.draft, next);
            }
        });
    }
}

/// 已绑定能力的一行：名 + ↑↓ 移位 + × 移除（边界按钮禁用态由位置判据决定）。
fn capability_bound_row(ctx: Ctx, index: usize, name: String, busy: bool) -> impl IntoElement {
    let up_name = name.clone();
    let down_name = name.clone();
    let remove_name = name.clone();
    view()
        .w_full()
        .flex_row()
        .items_center()
        .gap(px(8.0))
        .child(view().flex_1().child(envboard_ui::chrome::mono_text(name)))
        .child(
            button()
                .variant(ButtonVariant::Ghost)
                .size(Size::Sm)
                .icon_only(true)
                .icon(IconName::ChevronUp)
                .disabled(busy || index == 0)
                .accessibility_label("上移")
                .on_press(move |_: &_| move_capability(ctx, &up_name, -1)),
        )
        .child(
            button()
                .variant(ButtonVariant::Ghost)
                .size(Size::Sm)
                .icon_only(true)
                .icon(IconName::ChevronDown)
                .disabled(move || {
                    busy || index + 1
                        >= ctx
                            .env_editor
                            .get()
                            .map(|editor| editor.draft.capabilities.len())
                            .unwrap_or(0)
                })
                .accessibility_label("下移")
                .on_press(move |_: &_| move_capability(ctx, &down_name, 1)),
        )
        .child(
            button()
                .variant(ButtonVariant::Ghost)
                .size(Size::Sm)
                .icon_only(true)
                .icon(IconName::X)
                .disabled(busy)
                .accessibility_label("移除")
                .on_press(move |_: &_| remove_capability(ctx, &remove_name)),
        )
}

fn move_capability(ctx: Ctx, name: &str, delta: isize) {
    ctx.env_editor.update(|slot| {
        if let Some(editor) = slot {
            let Some(position) = editor
                .draft
                .capabilities
                .iter()
                .position(|item| item == name)
            else {
                return;
            };
            let target = position as isize + delta;
            if target < 0 || target as usize >= editor.draft.capabilities.len() {
                return;
            }
            editor.draft.capabilities.swap(position, target as usize);
        }
    });
}

fn remove_capability(ctx: Ctx, name: &str) {
    ctx.env_editor.update(|slot| {
        if let Some(editor) = slot {
            editor.draft.capabilities.retain(|item| item != name);
        }
    });
}
