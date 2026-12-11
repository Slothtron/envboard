use nsh_core::prelude::*;

use envboard_ui::primitives as ui;
use envboard_ui::{font as f, metrics as m, tokens as t};

use crate::actions::{self, Ctx};
use crate::prefs::ThemeChoice;
use crate::service;

use super::certificate::dash;

// ---- 设置框（模态）-------------------------------------------------------
//
// 模态与抽屉的分界只有一条：抽屉是浮层（无遮罩、点外不关），模态是平台级
// 对话框（焦点隔离、Esc 关、遮罩由设计系统画）。平台那层没有长相，所以这里
// 只负责**内容**，壳在 `ui::dialog_shell`。

/// 设置：**只放用户真会改的东西**——外观三档、关窗行为、关于。
/// 主题与关窗行为一改就落盘（`ui.json`），与桌面形态共用同一份偏好文件，换框架不换偏好。
pub fn settings_dialog(ctx: Ctx) -> impl IntoElement {
    let shell = ui::dialog_shell(m::DIALOG_W_LG, "设置", "改动立即生效");
    let close = move || ctx.settings.set(false);
    let core = service::core_version()
        .map(|(name, version)| format!("{name} {version}"))
        .unwrap_or_else(dash);

    let body: Vec<AnyElement> =
        vec![
        ui::section_label("外观").into_element(),
        view()
            .flex_row()
            .items_center()
            .child(ui::choice_live(
                ThemeChoice::Light.label(),
                move || ctx.theme.get() == ThemeChoice::Light,
                move || actions::set_theme(ctx, ThemeChoice::Light),
            ))
            .child(ui::spacer(6.0))
            .child(ui::choice_live(
                ThemeChoice::Dark.label(),
                move || ctx.theme.get() == ThemeChoice::Dark,
                move || actions::set_theme(ctx, ThemeChoice::Dark),
            ))
            .child(ui::spacer(6.0))
            .child(ui::choice_live(
                ThemeChoice::System.label(),
                move || ctx.theme.get() == ThemeChoice::System,
                move || actions::set_theme(ctx, ThemeChoice::System),
            ))
            .into_element(),
        ui::vspacer(8.0).into_element(),
        text("跟随系统 = 用 Windows 的浅/深设置；三档换的都是同一套令牌，只有色值在换。")
            .text_size(px(f::CAPTION))
            .font_family(f::FONT_TEXT)
            .text_color(t::ink_tertiary)
            .into_element(),
        ui::vspacer(16.0).into_element(),
        ui::divider().into_element(),
        ui::vspacer(14.0).into_element(),
        ui::section_label("行为").into_element(),
        view()
            .flex_row()
            .items_center()
            .child(ui::choice_live(
                "常驻托盘",
                move || ctx.close_to_tray.get(),
                move || actions::set_close_to_tray(ctx, true),
            ))
            .child(ui::spacer(6.0))
            .child(ui::choice_live(
                "关窗即退",
                move || !ctx.close_to_tray.get(),
                move || actions::set_close_to_tray(ctx, false),
            ))
            .into_element(),
        ui::vspacer(8.0).into_element(),
        text("常驻 = 关窗只藏起窗口，代理与抓包继续跑，点托盘图标唤回；关窗即退 = 回到没有托盘时。")
            .text_size(px(f::CAPTION))
            .font_family(f::FONT_TEXT)
            .text_color(t::ink_tertiary)
            .into_element(),
        ui::vspacer(16.0).into_element(),
        ui::divider().into_element(),
        ui::vspacer(14.0).into_element(),
        ui::section_label("关于").into_element(),
        ui::kv("版本", format!("{} · NSH 0.9.0", env!("CARGO_PKG_VERSION")), false)
            .into_element(),
        ui::kv("内核", core, false).into_element(),
        ui::kv(
            "CA 目录",
            service::ca_dir()
                .map(|dir| dir.display().to_string())
                .unwrap_or_else(dash),
            true,
        )
        .into_element(),
        ui::kv("界面偏好", "状态目录\\ui.json（与桌面形态共用）".to_owned(), false).into_element(),
    ];

    let footer: Vec<AnyElement> = vec![ui::btn_primary("完成", close).into_element()];

    nsh_base::dialog()
        .label("设置")
        // 进场淡入（`Fade`）：桌面对话框不该像手机 sheet 那样从底下滑上来，
        // 故不用默认的 `Slide`；golden 拍摄有 settle 等待，入基线的是结束帧。
        .animation(ModalAnimation::Fade)
        .on_cancel(close)
        .child(shell(body, footer))
}

// ---- 确认框（模态）-------------------------------------------------------

/// 确认框：**只有删除环境走这里**（不可逆）。
///
/// 可逆动作（卸载证书）也有确认，但确认键不是胭脂、也不印“不可撤销”——
/// 胭脂的面积全仓只留给那一次真正的删除（设计语言 §3）。
pub fn confirm_dialog(ctx: Ctx) -> AnyElement {
    let Some(confirm) = ctx.confirm.get() else {
        return view().into_element();
    };
    let shell = ui::dialog_shell(m::DIALOG_W, confirm.title.clone(), confirm.note.clone());
    let cancel = move || actions::cancel_confirm(ctx);
    let go = move || actions::run_confirm(ctx);

    let mut body: Vec<AnyElement> = vec![
        text(confirm.body.clone())
            .text_size(px(f::BODY))
            .font_family(f::FONT_TEXT)
            .text_color(t::ink_secondary)
            .into_element(),
    ];
    if confirm.irreversible {
        body.push(ui::vspacer(8.0).into_element());
        body.push(
            text("此操作不可撤销：删掉的环境不会自己回来。")
                .text_size(px(f::CAPTION))
                .font_family(f::FONT_TEXT)
                .text_color(t::critical)
                .into_element(),
        );
    }

    let footer: Vec<AnyElement> = if confirm.irreversible {
        vec![
            ui::btn_subtle("取消", cancel).into_element(),
            ui::spacer(8.0).into_element(),
            ui::btn_destructive(confirm.confirm_label.clone(), go).into_element(),
        ]
    } else {
        vec![
            ui::btn_subtle("取消", cancel).into_element(),
            ui::spacer(8.0).into_element(),
            ui::btn_primary(confirm.confirm_label.clone(), go).into_element(),
        ]
    };

    nsh_base::dialog()
        .label(confirm.title.clone())
        .animation(ModalAnimation::Fade)
        .on_cancel(cancel)
        .child(shell(body, footer))
        .into_element()
}
