//! 证书页：共享 CA 的信任状态与只读摘要。
//!
//! 只回答两件事：系统信不信它、这张证书是什么。没有"重新签发"入口。
//! 观感全部来自 nsh-longbridge 的 `alert` / `description_list` / `card` / `button`。

use nsh_core::prelude::*;
use nsh_longbridge::{
    AlertVariant, ButtonVariant, IconName, alert, alert_description, alert_title, button, card,
    card_content, card_title, description_details, description_item, description_list,
    description_term, separator,
};

use crate::actions::{self, Ctx};
use crate::model;

pub fn cert_page(ctx: Ctx) -> impl IntoElement {
    if ctx.ca.get_untracked().is_none() && !ctx.ca_missing.get_untracked() {
        actions::refresh_ca(ctx);
    }

    let card = card()
        .app_class(Some("w-[880px]".into()))
        .child(
            // 头一行：标题 + 说明在左，动作在右（不用卡片的 grid，避免动作被折行）。
            view()
                .flex_row()
                .items_start()
                .gap(px(12.0))
                .p(px(24.0))
                .child(
                    view()
                        .flex_col()
                        .gap(px(4.0))
                        .flex_1()
                        .child(card_title().child("证书"))
                        .child(envboard_ui::chrome::muted_text(
                            "共享 CA · 当前用户信任库 · 免管理员",
                        )),
                )
                .child(
                    button()
                        .variant(ButtonVariant::Outline)
                        .on_press(move |_: &_| actions::refresh_ca(ctx))
                        .child("重新读取"),
                ),
        )
        .child(
            card_content()
                .child(when(
                    move || ctx.ca_missing.get() || ctx.ca.get().is_none(),
                    move || cert_unavailable(ctx),
                ))
                .child(when(
                    move || !ctx.ca_missing.get() && ctx.ca.get().is_some(),
                    move || cert_detail(ctx),
                )),
        );

    view()
        .flex_1()
        .w_full()
        .h_full()
        .flex_col()
        .items_center()
        .pt(px(24.0))
        .child(when(
            move || ctx.inline_notice().is_some(),
            move || {
                let (_, notice) = ctx.inline_notice().expect("error bar is visible");
                envboard_ui::chrome::error_bar(notice.title, notice.line(), move || {
                    ctx.dismiss_inline()
                })
            },
        ))
        .child(view().pt(px(10.0)).child(card))
}

/// 读不到 CA：一句实话 + 一个重试。
fn cert_unavailable(ctx: Ctx) -> AnyElement {
    view()
        .flex_col()
        .gap(px(12.0))
        .p(px(20.0))
        .child(
            alert()
                .variant(AlertVariant::Warning)
                .child(alert_title().child("证书信息暂不可用"))
                .child(alert_description().child(
                    "读不到共享 CA：要么本宿主没有物化 CA（测试装配），要么系统证书存储探测失败。",
                )),
        )
        .child(
            button()
                .variant(ButtonVariant::Outline)
                .on_press(move |_: &_| {
                    ctx.ca_missing.set(false);
                    actions::refresh_ca(ctx);
                })
                .child("重新读取"),
        )
        .into_element()
}

/// 证书详情。**只接 `ctx`**：装完 / 卸完 `refresh_ca` 会把 `ctx.ca` 换成新的，
/// 所以字段一律闭包取值，交给平台每帧求值。
fn cert_detail(ctx: Ctx) -> AnyElement {
    let head = move || {
        ctx.ca
            .get()
            .map(|c| c.headline())
            .unwrap_or(("证书信息暂不可用", ""))
    };
    let trusted = move || {
        ctx.ca
            .get()
            .map(|c| c.tone() == nsh_longbridge::BadgeVariant::Success)
            .unwrap_or(false)
    };
    let warning = move || ctx.ca.get().and_then(|c| c.detail.clone());
    let machine_installed = move || {
        ctx.ca
            .get()
            .map(|c| c.machine == model::Trust::Installed)
            .unwrap_or(false)
    };

    let body = description_list()
        .child(
            description_item()
                .child(description_term().child("主体"))
                .child(description_details().child(text(move || {
                    ctx.ca.get().map(|c| c.subject()).unwrap_or_else(dash)
                }))),
        )
        .child(
            description_item()
                .child(description_term().child("签名算法"))
                .child(
                    description_details().child(text(move || field(ctx, |c| c.sig_alg.clone()))),
                ),
        )
        .child(
            description_item()
                .child(description_term().child("序列号"))
                .child(
                    description_details().child(envboard_ui::chrome::mono_text(field(ctx, |c| {
                        c.serial_hex.clone()
                    }))),
                ),
        )
        .child(
            description_item()
                .child(description_term().child("有效期起"))
                .child(
                    description_details().child(text(move || field(ctx, |c| c.not_before.clone()))),
                ),
        )
        .child(
            description_item()
                .child(description_term().child("有效期至"))
                .child(
                    description_details().child(text(move || field(ctx, |c| c.not_after.clone()))),
                ),
        )
        .child(
            description_item()
                .child(description_term().child("公钥"))
                .child(description_details().child(text(move || field(ctx, |c| c.pubkey.clone())))),
        )
        .child(
            description_item()
                .child(description_term().child("SHA-256 指纹"))
                .child(
                    description_details().child(envboard_ui::chrome::mono_text(
                        ctx.ca
                            .get()
                            .map(|c| c.fingerprint.clone())
                            .unwrap_or_else(dash),
                    )),
                ),
        )
        .child(
            description_item()
                .child(description_term().child("文件路径"))
                .child(
                    description_details().child(envboard_ui::chrome::mono_text(
                        ctx.ca
                            .get()
                            .map(|c| c.cert_path.clone())
                            .unwrap_or_else(dash),
                    )),
                ),
        )
        .child(
            description_item()
                .child(description_term().child("计算机存储"))
                .child(description_details().child(text(move || {
                    ctx.ca
                        .get()
                        .map(|c| c.machine.label().to_owned())
                        .unwrap_or_else(dash)
                }))),
        );

    view()
        .flex_col()
        .gap(px(12.0))
        .p(px(20.0))
        .child(
            alert()
                .variant(move || {
                    if trusted() {
                        AlertVariant::Success
                    } else {
                        AlertVariant::Warning
                    }
                })
                .child(alert_title().child(text(move || head().0)))
                .child(alert_description().child(text(move || head().1))),
        )
        .child(
            view()
                .flex_row()
                .items_center()
                .gap(px(8.0))
                .child(when(
                    move || ctx.ca.get().map(|c| c.can_install()).unwrap_or(false),
                    move || {
                        button()
                            .variant(ButtonVariant::Default)
                            .icon(IconName::Download)
                            .loading(move || ctx.ca_busy.get())
                            .on_press(move |_: &_| actions::install_ca(ctx))
                            .child("安装证书")
                    },
                ))
                .child(when(
                    move || !ctx.ca.get().map(|c| c.can_install()).unwrap_or(false),
                    move || envboard_ui::chrome::muted_text("已信任：不需要重复安装"),
                ))
                .child(when(
                    move || ctx.ca.get().map(|c| c.can_uninstall()).unwrap_or(false),
                    move || {
                        button()
                            .variant(ButtonVariant::Ghost)
                            .icon(IconName::Trash2)
                            .on_press(move |_: &_| actions::ask_uninstall_ca(ctx))
                            .child("卸载证书")
                    },
                )),
        )
        .child(envboard_ui::chrome::muted_text(
            "安装与卸载都只作用于当前用户 ROOT 存储（免管理员、可逆）。",
        ))
        .child(when(move || warning().is_some(), move || {
            envboard_ui::chrome::muted_text(warning().unwrap_or_default())
        }))
        .child(when(machine_installed, move || {
            alert()
                .variant(AlertVariant::Warning)
                .child(alert_title().child("计算机存储里也有一份"))
                .child(alert_description().child(
                    "本版本只管理当前用户存储，不代删计算机存储里的旧证书；需要时请在系统证书管理器里移除。",
                ))
        }))
        .child(separator())
        .child(envboard_ui::chrome::section_label("证书信息"))
        .child(body)
        .child(envboard_ui::chrome::muted_text(
            "其他设备：把这份 PEM 拷到目标机按系统提示安装并信任；本版本不提供下载与向导。",
        ))
        .into_element()
}

/// 取一条可选字段，缺就写 `—`。
fn field(ctx: Ctx, pick: impl Fn(&model::Ca) -> Option<String> + Copy + 'static) -> String {
    ctx.ca.get().and_then(|c| pick(&c)).unwrap_or_else(dash)
}

pub(super) fn dash() -> String {
    "—".to_owned()
}
