//! 设置与删除确认两个模态。
//!
//! 壳与内容全部交给 nsh-longbridge：`dialog()` + `dialog_content()` 负责遮罩、
//! 焦点隔离、Esc 与关闭路径，本文件只摆内容。

use nsh_core::prelude::*;
use nsh_longbridge::{
    AlertVariant, ButtonVariant, alert, alert_description, alert_title, button,
    description_details, description_item, description_list, description_term, dialog,
    dialog_content, dialog_description, dialog_footer, dialog_header, dialog_title, field,
    field_description, field_label, separator, toggle_group, toggle_group_item,
};

use crate::actions::{self, Ctx};
use crate::prefs::ThemeChoice;
use crate::service;

use super::certificate::dash;

// ---- 设置框（模态）-------------------------------------------------------

/// 设置：只放用户真会改的东西——外观三档、关窗行为、关于。
/// 一改就落盘（`ui.json`），与桌面形态共用同一份偏好文件。
pub fn settings_dialog(ctx: Ctx) -> impl IntoElement {
    let close = move || {
        ctx.settings.set(false);
        // 动作关闭（完成）时原生焦点不一定回触发器，显式落回侧栏「设置」项；
        // Esc 取消走同一条路，与原生恢复目标一致。
        ctx.settings_ref.focus();
    };
    let core = service::core_version()
        .map(|(name, version)| format!("{name} {version}"))
        .unwrap_or_else(dash);

    dialog()
        .open(move || Some(ctx.settings.get()))
        .on_open_change(move |event: &nsh_longbridge::DialogEvent| {
            if let nsh_longbridge::DialogEvent::OpenChange(open, _) = event
                && !open
            {
                close();
            }
        })
        .child(
            dialog_content()
                .app_class(Some("w-[480px]".into()))
                .child(
                    dialog_header()
                        .child(dialog_title().child("设置"))
                        .child(dialog_description().child("改动立即生效")),
                )
                .child(
                    field()
                        .child(field_label().child("外观"))
                        .child(
                            toggle_group()
                                .value(move || Some(vec![ctx.theme.get().label().into()]))
                                .on_change(move |values: &Vec<SharedString>| {
                                    let Some(first) = values.first() else {
                                        return;
                                    };
                                    let choice = match first.as_str() {
                                        "深色" => ThemeChoice::Dark,
                                        "跟随系统" => ThemeChoice::System,
                                        _ => ThemeChoice::Light,
                                    };
                                    actions::set_theme(ctx, choice);
                                })
                                .child(
                                    toggle_group_item()
                                        .value(ThemeChoice::Light.label())
                                        .child(ThemeChoice::Light.label()),
                                )
                                .child(
                                    toggle_group_item()
                                        .value(ThemeChoice::Dark.label())
                                        .child(ThemeChoice::Dark.label()),
                                )
                                .child(
                                    toggle_group_item()
                                        .value(ThemeChoice::System.label())
                                        .child(ThemeChoice::System.label()),
                                ),
                        )
                        .child(field_description().child("跟随系统 = 使用系统的浅色/深色设置。")),
                )
                .child(
                    field()
                        .child(field_label().child("关窗行为"))
                        .child(
                            toggle_group()
                                .value(move || {
                                    Some(vec![if ctx.close_to_tray.get() {
                                        "常驻托盘".into()
                                    } else {
                                        "关窗即退".into()
                                    }])
                                })
                                .on_change(move |values: &Vec<SharedString>| {
                                    let Some(first) = values.first() else {
                                        return;
                                    };
                                    actions::set_close_to_tray(ctx, first.as_str() == "常驻托盘");
                                })
                                .child(toggle_group_item().value("常驻托盘").child("常驻托盘"))
                                .child(toggle_group_item().value("关窗即退").child("关窗即退")),
                        )
                        .child(field_description().child(
                            "常驻 = 关窗只藏起窗口，代理与抓包继续跑；关窗即退 = 直接退出。",
                        )),
                )
                .child(separator())
                .child(
                    description_list()
                        .child(
                            description_item()
                                .child(description_term().child("版本"))
                                .child(
                                    description_details()
                                        .child(env!("CARGO_PKG_VERSION").to_string()),
                                ),
                        )
                        .child(
                            description_item()
                                .child(description_term().child("代理引擎"))
                                .child(description_details().child(core)),
                        )
                        .child(
                            description_item()
                                .child(description_term().child("证书目录"))
                                .child(
                                    description_details().child(
                                        service::ca_dir()
                                            .map(|dir| dir.display().to_string())
                                            .unwrap_or_else(dash),
                                    ),
                                ),
                        ),
                )
                .child(
                    dialog_footer().child(
                        button()
                            .variant(ButtonVariant::Default)
                            .on_press(move |_: &_| close())
                            .child("完成"),
                    ),
                ),
        )
}

// ---- 确认框（模态）-------------------------------------------------------

/// 确认框：只有删除环境走这里（不可逆）。
/// 可逆动作的确认用默认按钮，不印"不可撤销"。
pub fn confirm_dialog(ctx: Ctx) -> AnyElement {
    let Some(confirm) = ctx.confirm.get() else {
        return view().into_element();
    };
    let cancel = move || actions::cancel_confirm(ctx);
    let go = move || actions::run_confirm(ctx);
    let irreversible = confirm.irreversible;

    // 不可逆的说明只留一处：下面那条 destructive 告警已经说了「不可撤销」，
    // 副标题再写一遍就是同一件事说三次。可逆动作没有告警，副标题才有存在价值。
    let subtitle = (!irreversible).then(|| confirm.note.clone());

    let mut header = dialog_header().child(dialog_title().child(confirm.title.clone()));
    if let Some(subtitle) = subtitle {
        header = header.child(dialog_description().child(subtitle));
    }

    let content = dialog_content()
        .app_class(Some("w-[420px]".into()))
        .child(header)
        .child(envboard_ui::chrome::body_text(confirm.body.clone()));

    let content = if irreversible {
        content.child(
            alert()
                .variant(AlertVariant::Destructive)
                .child(alert_title().child("此操作不可撤销"))
                .child(alert_description().child("确认后会立即生效。")),
        )
    } else {
        content
    };

    dialog()
        .open(move || Some(ctx.confirm.get().is_some()))
        .on_open_change(move |event: &nsh_longbridge::DialogEvent| {
            if let nsh_longbridge::DialogEvent::OpenChange(open, _) = event
                && !open
            {
                cancel();
            }
        })
        .child(
            content.child(
                dialog_footer()
                    .child(
                        button()
                            .variant(ButtonVariant::Secondary)
                            .on_press(move |_: &_| cancel())
                            .child("取消"),
                    )
                    .child(
                        button()
                            .variant(if irreversible {
                                ButtonVariant::Destructive
                            } else {
                                ButtonVariant::Default
                            })
                            .on_press(move |_: &_| go())
                            .child(confirm.confirm_label.clone()),
                    ),
            ),
        )
        .into_element()
}
