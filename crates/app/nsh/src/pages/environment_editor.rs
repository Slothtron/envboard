use nsh_core::prelude::*;

use envboard_ui::forms::{self, ButtonSize, ButtonVariant, SelectItem};
use envboard_ui::primitives as ui;
use envboard_ui::{font as f, metrics as m, tokens as t};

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
                let mut column = view()
                    .w_full()
                    .flex_col()
                    .gap(px(m::FIELD_GAP))
                    .child(ui::section_label("扩展能力（按执行序）"));
                if bound_capabilities.is_empty() {
                    column = column.child(
                        text("未绑定任何扩展能力")
                            .text_size(px(f::CAPTION))
                            .font_family(f::FONT_TEXT)
                            .text_color(t::ink_tertiary),
                    );
                } else {
                    for (index, bound) in bound_capabilities.iter().enumerate() {
                        column =
                            column.child(capability_bound_row(ctx, index, bound.clone(), busy));
                    }
                }
                column
                    .child(forms::select(
                        capability_add_items,
                        move || None::<SharedString>,
                        move |selected| {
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
                        },
                        "添加未绑定的能力实例…",
                        busy,
                    ))
                    .child(
                        text("数组序即执行序；保存时整体替换该绑定列表")
                            .text_size(px(f::CAPTION))
                            .font_family(f::FONT_TEXT)
                            .text_color(t::ink_tertiary),
                    )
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
            let mut name_field = forms::form_field(
                "环境名称",
                forms::invalid(
                    forms::text_input(
                        move || {
                            ctx.env_editor
                                .get()
                                .map(|editor| editor.draft.name)
                                .unwrap_or_default()
                        },
                        set_text(|draft, next| draft.name = next.to_owned(), ctx),
                        "例如 dev",
                    )
                    .readonly(locked || editing || busy),
                    move || {
                        ctx.env_editor
                            .get()
                            .is_some_and(|editor| editor.draft.name_error().is_some())
                    },
                ),
            );
            name_field = match editor.draft.name_error() {
                Some(msg) => name_field.error(msg),
                None => name_field.description("编辑态名称只读；新建后默认为停止态"),
            };
            let mut port_field = forms::form_field(
                "端口",
                forms::invalid(
                    forms::text_input(
                        move || {
                            ctx.env_editor
                                .get()
                                .map(|editor| editor.draft.listen_port)
                                .unwrap_or_default()
                        },
                        set_text(|draft, next| draft.listen_port = next.to_owned(), ctx),
                        "1..=65535",
                    )
                    .readonly(locked || busy || !editor.draft.auto_port),
                    move || {
                        ctx.env_editor
                            .get()
                            .is_some_and(|editor| editor.draft.port_error().is_some())
                    },
                ),
            );
            if let Some(msg) = editor.draft.port_error() {
                port_field = port_field.error(msg);
            }

            let body = vec![
                name_field.into_element(),
                forms::form_field(
                    "监听地址",
                    forms::text_input(
                        move || {
                            ctx.env_editor
                                .get()
                                .map(|editor| editor.draft.listen_host)
                                .unwrap_or_default()
                        },
                        set_text(|draft, next| draft.listen_host = next.to_owned(), ctx),
                        "127.0.0.1",
                    )
                    .readonly(locked || busy),
                )
                .into_element(),
                port_field.into_element(),
                forms::checkbox(
                    "自动分配端口",
                    move || {
                        ctx.env_editor
                            .get()
                            .is_some_and(|editor| editor.draft.auto_port)
                    },
                    move |on| {
                        ctx.env_editor.update(|slot| {
                            if let Some(editor) = slot {
                                editor.draft.auto_port = on;
                            }
                        });
                    },
                    editing || locked || busy,
                )
                .into_element(),
                forms::form_field(
                    "规则集",
                    forms::select(
                        rule_items,
                        move || {
                            ctx.env_editor
                                .get()
                                .and_then(|editor| editor.draft.rules)
                                .map(Into::into)
                        },
                        move |selected| {
                            let next = selected
                                .as_ref()
                                .and_then(|value| (!value.is_empty()).then(|| value.to_string()));
                            ctx.env_editor.update(|slot| {
                                if let Some(editor) = slot {
                                    editor.draft.rules = next;
                                }
                            });
                        },
                        "不绑定规则",
                        busy,
                    ),
                )
                .into_element(),
                forms::form_field(
                    "上游代理",
                    forms::select(
                        proxy_items,
                        move || {
                            ctx.env_editor
                                .get()
                                .and_then(|editor| editor.draft.upstream)
                                .map(Into::into)
                        },
                        move |selected| {
                            let next = selected
                                .as_ref()
                                .and_then(|value| (!value.is_empty()).then(|| value.to_string()));
                            ctx.env_editor.update(|slot| {
                                if let Some(editor) = slot {
                                    editor.draft.upstream = next;
                                }
                            });
                        },
                        "直连",
                        busy,
                    ),
                )
                .into_element(),
                capabilities_field,
                forms::form_field(
                    "描述",
                    forms::text_input(
                        move || {
                            ctx.env_editor
                                .get()
                                .map(|editor| editor.draft.description)
                                .unwrap_or_default()
                        },
                        set_text(|draft, next| draft.description = next.to_owned(), ctx),
                        "一句话说明用途",
                    ),
                )
                .into_element(),
                forms::form_field(
                    "insecure_hosts（每行一个完整域名）",
                    forms::multiline_input(
                        move || {
                            ctx.env_editor
                                .get()
                                .map(|editor| editor.draft.insecure_hosts)
                                .unwrap_or_default()
                        },
                        set_text(|draft, next| draft.insecure_hosts = next.to_owned(), ctx),
                        "api.example.com",
                    ),
                )
                .description("精确域名放宽上游校验；不接受通配符")
                .into_element(),
                forms::form_field(
                    "mitm_hosts（每行一个完整域名）",
                    forms::multiline_input(
                        move || {
                            ctx.env_editor
                                .get()
                                .map(|editor| editor.draft.mitm_hosts)
                                .unwrap_or_default()
                        },
                        set_text(|draft, next| draft.mitm_hosts = next.to_owned(), ctx),
                        "留空 = 全部解密",
                    ),
                )
                .description("名单外的 CONNECT 为盲隧道；留空表示解密全部 HTTPS")
                .into_element(),
                forms::checkbox(
                    "记录抓包",
                    move || {
                        ctx.env_editor
                            .get()
                            .is_some_and(|editor| editor.draft.capture)
                    },
                    move |on| {
                        ctx.env_editor.update(|slot| {
                            if let Some(editor) = slot {
                                editor.draft.capture = on;
                            }
                        });
                    },
                    busy,
                )
                .into_element(),
                forms::form_field(
                    "代理用户名",
                    forms::text_input(
                        move || {
                            ctx.env_editor
                                .get()
                                .map(|editor| editor.draft.proxy_user)
                                .unwrap_or_default()
                        },
                        set_text(|draft, next| draft.proxy_user = next.to_owned(), ctx),
                        "留空 = 保留现有配置",
                    )
                    .readonly(locked || busy),
                )
                .into_element(),
                forms::form_field(
                    "代理密码",
                    forms::masked_input(
                        move || {
                            ctx.env_editor
                                .get()
                                .map(|editor| editor.draft.proxy_password)
                                .unwrap_or_default()
                        },
                        set_text(|draft, next| draft.proxy_password = next.to_owned(), ctx),
                        "留空 = 保留现有配置",
                    )
                    .readonly(locked || busy),
                )
                .into_element(),
                forms::checkbox(
                    "清除现有鉴权",
                    move || {
                        ctx.env_editor
                            .get()
                            .is_some_and(|editor| editor.draft.clear_auth)
                    },
                    move |on| {
                        ctx.env_editor.update(|slot| {
                            if let Some(editor) = slot {
                                editor.draft.clear_auth = on;
                            }
                        });
                    },
                    locked || busy,
                )
                .into_element(),
            ];
            let footer = vec![
                forms::button(
                    "取消",
                    ButtonVariant::Secondary,
                    move || busy,
                    move || actions::close_env(ctx),
                )
                .into_element(),
                forms::button(
                    "保存",
                    ButtonVariant::Primary,
                    move || busy,
                    move || actions::save_env(ctx),
                )
                .into_element(),
            ];
            let shell = ui::dialog_shell(m::DIALOG_W_XL, title.clone(), note);
            nsh_base::dialog()
                .label(title)
                .animation(ModalAnimation::Fade)
                .on_cancel(move || actions::close_env(ctx))
                .child(shell(body, footer).into_element())
        },
    )
    .into_element()
}

fn set_text(
    apply: impl Fn(&mut crate::model::form::EnvDraft, &str) + Copy + 'static,
    ctx: Ctx,
) -> impl Fn(&str) + 'static {
    move |next: &str| {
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
        .h(px(m::CONTROL_H))
        .flex_row()
        .items_center()
        .gap(px(8.0))
        .child(
            view().flex_1().child(
                text(name)
                    .text_size(px(f::CAPTION))
                    .font_family(f::FONT_MONO)
                    .text_color(t::ink),
            ),
        )
        .child(ui::btn_icon(
            ui::IconKind::ChevronUp,
            ButtonVariant::Text,
            ButtonSize::Compact,
            move || busy || index == 0,
            false,
            move || move_capability(ctx, &up_name, -1),
        ))
        .child(ui::btn_icon(
            ui::IconKind::ChevronDown,
            ButtonVariant::Text,
            ButtonSize::Compact,
            move || {
                busy || index + 1
                    >= ctx
                        .env_editor
                        .get()
                        .map(|editor| editor.draft.capabilities.len())
                        .unwrap_or(0)
            },
            false,
            move || move_capability(ctx, &down_name, 1),
        ))
        .child(ui::btn_icon(
            ui::IconKind::X,
            ButtonVariant::Text,
            ButtonSize::Compact,
            move || busy,
            false,
            move || remove_capability(ctx, &remove_name),
        ))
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
