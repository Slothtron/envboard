use nsh_core::prelude::*;

use envboard_ui::forms::{self, ButtonVariant, SelectItem};
use envboard_ui::primitives as ui;

use crate::actions::{self, Ctx};
use crate::model::Health;
use crate::model::catalog::{ProxiesState, RulesState};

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

            let body = vec![
                forms::form_field(
                    "环境名称",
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
                )
                .description("编辑态名称只读；新建后默认为停止态")
                .into_element(),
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
                forms::form_field(
                    "端口",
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
                )
                .into_element(),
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
            let shell = ui::dialog_shell(760.0, title.clone(), note);
            nsh_base::dialog()
                .label(title)
                .animation(ModalAnimation::None)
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
