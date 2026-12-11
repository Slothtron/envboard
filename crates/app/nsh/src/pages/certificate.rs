use nsh_core::prelude::*;

use envboard_ui::primitives as ui;
use envboard_ui::{font as f, metrics as m, tokens as t};

use crate::actions::{self, Ctx};
use crate::model;

// ---- 证书页 --------------------------------------------------------------
//
// M4：数据来自 `service::ca_snapshot()`（共享 CA 的信任探测 + 只读摘要）。
// 这一页只有两件事要说清：**系统信不信它**、**这张证书是什么**；没有“重新签发”
// 入口（轮换是命令行的事），也没有下载向导 —— 只把 PEM 在哪说清楚。
//
// 读证书是 Win32 探测，进页时放工作线程（`actions::refresh_ca`），不占渲染线程。

pub fn cert_page(ctx: Ctx) -> impl IntoElement {
    // 进页读一次。用 `get_untracked` 做守卫：这一句里写信号会触发重跑，
    // 不能同时又订阅（否则“读到 → 重跑 → 再读”会来回抖）。
    if ctx.ca.get_untracked().is_none() && !ctx.ca_missing.get_untracked() {
        actions::refresh_ca(ctx);
    }
    // 两个状态各自挂在一个 `when` 上：组件体里的 `.get()` 是**一次性读**，
    // 数据晚到（这里必然晚到 —— 证书存储探测在工作线程上）时必须靠闭包订阅，
    // 否则会停在“读到之前”的那一帧（踩过：状态条已显示指纹，页面还写着不可用）。
    let card = view()
        .w(px(880.0))
        .flex_col()
        .bg(t::card)
        .rounded(px(m::OVERLAY_RADIUS))
        .border_1()
        .border_color(t::card_stroke)
        .overflow_hidden()
        .child(
            view()
                .h(px(m::BAR_H))
                .w_full()
                .px(px(16.0))
                .flex_row()
                .items_center()
                .border_b_1()
                .border_color(t::divider)
                .child(
                    text("证书")
                        .text_size(px(f::SUBTITLE))
                        .font_family(f::FONT_DISPLAY)
                        .font_weight(f::W_SEMIBOLD)
                        .text_color(t::ink),
                )
                .child(ui::spacer(10.0))
                .child(
                    text("共享 CA · 当前用户信任库 · 免管理员")
                        .text_size(px(f::CAPTION))
                        .font_family(f::FONT_TEXT)
                        .text_color(t::ink_tertiary),
                )
                .child(view().flex_1())
                .child(ui::btn_subtle("重新读取", move || {
                    actions::refresh_ca(ctx)
                })),
        )
        .child(when(
            move || ctx.ca_missing.get() || ctx.ca.get().is_none(),
            move || cert_unavailable(ctx),
        ))
        .child(when(
            move || !ctx.ca_missing.get() && ctx.ca.get().is_some(),
            move || cert_detail(ctx),
        ));

    view()
        .flex_1()
        .w_full()
        .h_full()
        .flex_col()
        .items_center()
        .pt(px(24.0))
        .bg(t::page)
        // 证书页也要有自己的错误条：安装/卸载失败是**这一页**的操作失败，
        // 不能只飘在环境页上方（那里用户根本看不见）。
        .child(when(
            move || ctx.inline_notice().is_some(),
            move || {
                let (_, notice) = ctx.inline_notice().expect("error bar is visible");
                ui::error_bar(
                    move || notice.title,
                    notice.line(),
                    move || ctx.dismiss_inline(),
                )
            },
        ))
        .child(view().pt(px(10.0)).child(card))
}

/// 读不到 CA：一句实话 + 一个重试，不排一张空表。
fn cert_unavailable(ctx: Ctx) -> AnyElement {
    view()
        .flex_col()
        .p(px(20.0))
        .child(ui::alert(
            ui::Tone::Caution,
            "证书信息暂不可用",
            "读不到共享 CA：要么本宿主没有物化 CA（测试装配），要么系统证书存储探测失败。",
        ))
        .child(ui::vspacer(14.0))
        .child(
            view()
                .flex_row()
                .items_center()
                .child(ui::btn_subtle("重新读取", move || {
                    ctx.ca_missing.set(false);
                    actions::refresh_ca(ctx);
                })),
        )
        .into_element()
}

/// 证书详情。**只接 `ctx`，不接 `Ca` 值**：装完 / 卸完 `refresh_ca` 会把 `ctx.ca`
/// 换成新的，页面里每一处文案、每一条按钮都得跟着它走；把 `Ca` 当参数传进来的话，
/// 渲染出来的就是“动手之前”那一帧（M4 验收时踩过：装完仍写着未安装，
/// 连「卸载证书」都不出现）。所以这里的取字段一律是闭包，交给平台每帧求值。
fn cert_detail(ctx: Ctx) -> AnyElement {
    let head = move || {
        ctx.ca
            .get()
            .map(|c| c.headline())
            .unwrap_or(("证书信息暂不可用", ""))
    };
    let warning = move || ctx.ca.get().and_then(|c| c.detail.clone());
    let machine_installed = move || {
        ctx.ca
            .get()
            .map(|c| c.machine == model::Trust::Installed)
            .unwrap_or(false)
    };

    let mut body_col = view()
        .flex_col()
        .p(px(20.0))
        // 信任 / 不信任是两种语气，语气由 tone 决定（Tone 本身是值，所以挂两支）
        .child(when(
            move || {
                ctx.ca
                    .get()
                    .map(|c| c.tone() == ui::Tone::Success)
                    .unwrap_or(false)
            },
            move || ui::alert(ui::Tone::Success, move || head().0, move || head().1),
        ))
        .child(when(
            move || {
                !ctx.ca
                    .get()
                    .map(|c| c.tone() == ui::Tone::Success)
                    .unwrap_or(false)
            },
            move || ui::alert(ui::Tone::Caution, move || head().0, move || head().1),
        ))
        .child(ui::vspacer(14.0))
        .child(
            view()
                .flex_row()
                .items_center()
                .child(when(
                    move || ctx.ca.get().map(|c| c.can_install()).unwrap_or(false),
                    move || {
                        ui::btn_primary_busy_icon(
                            "安装证书",
                            ui::IconKind::Download,
                            move || ctx.ca_busy.get(),
                            move || actions::install_ca(ctx),
                        )
                    },
                ))
                .child(when(
                    move || !ctx.ca.get().map(|c| c.can_install()).unwrap_or(false),
                    move || {
                        text("已信任：不需要重复安装")
                            .text_size(px(f::CAPTION))
                            .font_family(f::FONT_TEXT)
                            .text_color(t::ink_secondary)
                    },
                ))
                .child(ui::spacer(8.0))
                .child(when(
                    move || ctx.ca.get().map(|c| c.can_uninstall()).unwrap_or(false),
                    move || {
                        ui::btn_text_icon(
                            "卸载证书",
                            t::critical,
                            ui::IconKind::Trash,
                            move || actions::ask_uninstall_ca(ctx),
                        )
                    },
                ))
                .child(ui::spacer(10.0))
                .child(
                    text("安装与卸载都只作用于当前用户 ROOT 存储（免管理员、可逆）。")
                        .text_size(px(f::CAPTION))
                        .font_family(f::FONT_TEXT)
                        .text_color(t::ink_tertiary),
                ),
        );

    // 探测给出的解释（例如“证书文件缺失”）就摆在按钮下面：有就写，没有不编。
    body_col = body_col.child(when(
        move || warning().is_some(),
        move || {
            text(move || warning().unwrap_or_default())
                .text_size(px(f::CAPTION))
                .font_family(f::FONT_TEXT)
                .text_color(t::ink_tertiary)
        },
    ));

    // 计算机存储里还有一份：说清“本版本只管理当前用户”，别让人以为没删干净。
    body_col = body_col.child(when(machine_installed, move || {
        ui::alert(
            ui::Tone::Caution,
            "计算机存储里也有一份",
            "本版本只管理当前用户存储，不代删计算机存储里的旧证书；需要时请在系统证书管理器里移除。",
        )
    }));

    body_col
        .child(ui::vspacer(18.0))
        .child(ui::divider())
        .child(ui::vspacer(14.0))
        .child(ui::section_label("证书信息"))
        .child(
            view()
                .flex_row()
                .child(view().flex_1().child(ui::kv(
                    "主体",
                    move || ctx.ca.get().map(|c| c.subject()).unwrap_or_else(dash),
                    false,
                )))
                .child(view().flex_1().child(ui::kv(
                    "签名算法",
                    move || field(ctx, |c| c.sig_alg.clone()),
                    false,
                ))),
        )
        .child(
            view()
                .flex_row()
                .child(view().flex_1().child(ui::kv(
                    "序列号",
                    move || field(ctx, |c| c.serial_hex.clone()),
                    true,
                )))
                .child(view().flex_1().child(ui::kv(
                    "有效期至",
                    move || field(ctx, |c| c.not_after.clone()),
                    false,
                ))),
        )
        .child(
            view()
                .flex_row()
                .child(view().flex_1().child(ui::kv(
                    "有效期起",
                    move || field(ctx, |c| c.not_before.clone()),
                    false,
                )))
                .child(view().flex_1().child(ui::kv(
                    "公钥",
                    move || field(ctx, |c| c.pubkey.clone()),
                    false,
                ))),
        )
        .child(ui::kv(
            "SHA-256 指纹",
            move || {
                ctx.ca
                    .get()
                    .map(|c| c.fingerprint.clone())
                    .unwrap_or_else(dash)
            },
            true,
        ))
        .child(ui::kv(
            "文件路径",
            move || {
                ctx.ca
                    .get()
                    .map(|c| c.cert_path.clone())
                    .unwrap_or_else(dash)
            },
            true,
        ))
        .child(ui::kv(
            "计算机存储",
            move || {
                ctx.ca
                    .get()
                    .map(|c| c.machine.label().to_owned())
                    .unwrap_or_else(dash)
            },
            false,
        ))
        .child(ui::vspacer(12.0))
        .child(
            text("其他设备：把这份 PEM 拷到目标机按系统提示安装并信任；本版本不提供下载与向导。")
                .text_size(px(f::CAPTION))
                .font_family(f::FONT_TEXT)
                .text_color(t::ink_tertiary),
        )
        .into_element()
}

/// 取一条可选字段，缺就写 `—`。闭包版：每次重解都读当前 `ctx.ca`。
fn field(ctx: Ctx, pick: impl Fn(&model::Ca) -> Option<String> + Copy + 'static) -> String {
    ctx.ca.get().and_then(|c| pick(&c)).unwrap_or_else(dash)
}

pub(super) fn dash() -> String {
    "—".to_owned()
}
