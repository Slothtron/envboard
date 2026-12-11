use nsh_core::prelude::*;

use envboard_ui::primitives as ui;
use envboard_ui::{font as f, metrics as m, tokens as t};

use crate::actions::{self, Ctx};
use crate::model::{self, Env, Health};

use super::proxies::proxies_page;
use super::rules::rules_page;

// ---- 列宽 ----------------------------------------------------------------
//
// 归页面而不是设计系统：列宽是这张表的排版决定，换个页面就该换一组数。

const COL_STATUS: f32 = 150.0;
const COL_LISTEN: f32 = 190.0;
const COL_RULES: f32 = 120.0;
const COL_LAST: f32 = 150.0;
const COL_ACTION: f32 = 124.0;

// ---- 环境页 --------------------------------------------------------------

pub fn env_page(
    ctx: Ctx,
    filter: Signal<usize>,
    section: Signal<usize>,
    search: Signal<String>,
) -> impl IntoElement {
    // 子页签、工具条、行内错误条都在「顶部区」；三个子页共用一个内容窗格。
    // 根容器与窗格样式只在 `frame` 里定义一次，这里不重写。
    super::frame::page_frame(
        vec![
            sub_tabs(section).into_element(),
            when(
                move || section.get() == 0,
                move || toolbar(ctx, filter, search),
            )
            .into_element(),
            // 行内错误条只属于实例页；规则/代理子页的错误在各自内容区里显示，
            // 两处都画就是双显（治理批次 3）。
            when(
                move || section.get() == 0 && ctx.inline_notice().is_some(),
                move || {
                    let (_, notice) = ctx.inline_notice().expect("error bar is visible");
                    ui::error_bar(
                        move || notice.title,
                        notice.line(),
                        move || ctx.dismiss_inline(),
                    )
                },
            )
            .into_element(),
        ],
        vec![
            when(
                move || section.get() == 0,
                move || instance_table(ctx, filter, search),
            )
            .into_element(),
            when(move || section.get() == 1, move || rules_page(ctx)).into_element(),
            when(move || section.get() == 2, move || proxies_page(ctx)).into_element(),
        ],
    )
}

fn toolbar(ctx: Ctx, filter: Signal<usize>, search: Signal<String>) -> impl IntoElement {
    // 四个数从同一份数据现算，筛选片与状态条不会互相漂。
    let c = move || model::counts(&ctx.envs.get());
    // 工具条透明地坐在页面灰上（与分段条同一块顶部区），层级交给下方卡片，
    // 不再画满宽发丝线把顶部区切成三截。
    view()
        .h(px(m::BAR_H))
        .w_full()
        .px(px(16.0))
        .flex_row()
        .items_center()
        .child(ui::search_input("搜索环境、端口或规则", search))
        .child(ui::spacer(12.0))
        .child(ui::pill_live(
            "全部",
            move || c().total,
            move || filter.get() == 0,
            move || filter.set(0),
        ))
        .child(ui::spacer(4.0))
        .child(ui::pill_live(
            "运行中",
            move || c().running,
            move || filter.get() == 1,
            move || filter.set(1),
        ))
        .child(ui::spacer(4.0))
        .child(ui::pill_live(
            "已停止",
            move || c().stopped,
            move || filter.get() == 2,
            move || filter.set(2),
        ))
        .child(ui::spacer(4.0))
        .child(ui::pill_live(
            "需处理",
            move || c().attention,
            move || filter.get() == 3,
            move || filter.set(3),
        ))
        .child(view().flex_1())
        .child(ui::btn_subtle_icon(
            "刷新",
            ui::IconKind::Refresh,
            move || actions::refresh_now(ctx),
        ))
        .child(ui::spacer(6.0))
        .child(ui::btn_primary_icon(
            "新建环境",
            ui::IconKind::Plus,
            move || actions::new_env(ctx),
        ))
}

/// 页级分段（Lobe 规格 §3 三档导航之一）：与主导航的下划线分开。
/// 此前两级同为下划线页签，层级在视觉上分不出来。
fn sub_tabs(section: Signal<usize>) -> impl IntoElement {
    view()
        .h(px(m::TAB_H))
        .w_full()
        .px(px(16.0))
        .flex_row()
        .items_center()
        .child(
            view()
                .flex_row()
                .items_center()
                .gap(px(2.0))
                .p(px(2.0))
                .rounded(m::radius)
                .border_1()
                .border_color(t::control_stroke)
                .bg(t::control_fill)
                .child(ui::segmented_tab(
                    "实例",
                    move || section.get() == 0,
                    move || section.set(0),
                ))
                .child(ui::segmented_tab(
                    "规则",
                    move || section.get() == 1,
                    move || section.set(1),
                ))
                .child(ui::segmented_tab(
                    "上游代理",
                    move || section.get() == 2,
                    move || section.set(2),
                )),
        )
        .child(view().flex_1())
}

fn table_head() -> impl IntoElement {
    view()
        .h(px(m::HEAD_H))
        .w_full()
        .flex_row()
        .items_center()
        .bg(t::page)
        .border_b_1()
        .border_color(t::divider)
        .child(view().w(px(m::BAR_W)))
        .child(ui::head_cell_grow("环境"))
        .child(ui::head_cell("状态", COL_STATUS))
        .child(ui::head_cell("监听", COL_LISTEN))
        .child(ui::head_cell("规则", COL_RULES))
        // 这一列装的是 `health_reason`（`EnvView` 没有“最近活动”字段）：列头就叫
        // 「状态原因」，别写「最近活动」——名不副实的表头比缺一列更误导人。
        .child(ui::head_cell("状态原因", COL_LAST))
        .child(ui::head_cell("操作", COL_ACTION))
}

fn instance_table(ctx: Ctx, filter: Signal<usize>, search: Signal<String>) -> impl IntoElement {
    // 10k 行不能一次全造（G3 量过：全量铺开 1126 MB、首帧 2.2 s）。NSH 的
    // `list` 只造视口附近的行、滚动时把一个格挪给另一行，是旧 P2
    // 探针 71 MB 的同一套机制。
    //
    // 过滤结果先算一次（`computed`）：否则每一格每次取值都要把 10k 条过滤、
    // 克隆一遍，比不虚拟化还慢。
    let rows: Memo<Vec<Env>> =
        computed(move || model::filtered(&ctx.envs.get(), filter.get(), &search.get()));
    view()
        .flex_col()
        .flex_1()
        .w_full()
        .h_full()
        .child(table_head())
        .child(
            nsh_core::element::list(
                move || rows.with(|r| r.len()),
                move |at| env_row_at(at, rows, ctx),
            )
            .scrollbar(false)
            .estimated_item_size(px(m::ROW_H))
            .empty(empty_state(ctx, filter, search))
            .flex_1()
            .w_full(),
        )
}

/// 列表为空时不留一片空白：分清“一个环境都没有”和“这条筛选/搜索没有命中”。
fn empty_state(ctx: Ctx, filter: Signal<usize>, search: Signal<String>) -> impl IntoElement {
    view()
        .w_full()
        .h(px(120.0))
        .flex_col()
        .items_center()
        .justify_center()
        .child(
            text(move || {
                if ctx.envs.get().is_empty() {
                    if ctx.feedback.get().connection.is_some() {
                        // 宿主没起来时“空”是假的：别让一句“还没有环境”把人带偏。
                        "宿主尚未就绪，列表为空不是没有环境 —— 原因在上方错误条里。".to_owned()
                    } else {
                        "还没有环境：点右上角「新建环境」建第一个。".to_owned()
                    }
                } else if !search.get().trim().is_empty() {
                    format!("没有匹配「{}」的环境", search.get().trim())
                } else {
                    format!("「{}」筛选下没有环境", filter_name(filter.get()))
                }
            })
            .text_size(px(f::CAPTION))
            .font_family(f::FONT_TEXT)
            .text_color(t::ink_tertiary),
        )
        .child(ui::vspacer(8.0))
        .child(when(
            move || !ctx.envs.get().is_empty(),
            move || {
                ui::btn_subtle("清除筛选", move || {
                    filter.set(0);
                    search.set(String::new());
                })
            },
        ))
}

fn filter_name(filter: usize) -> &'static str {
    match filter {
        1 => "运行中",
        2 => "已停止",
        3 => "需处理",
        _ => "全部",
    }
}

/// 虚拟列表的一行：格子的**结构**造一次，行换了只重跑读 `at` 的绑定。
fn env_row_at(at: Position, rows: Memo<Vec<Env>>, ctx: Ctx) -> impl IntoElement {
    let health = move || {
        rows.with(|r| {
            r.get(at.index())
                .map(|e| e.health)
                .unwrap_or(Health::Failed)
        })
    };
    let name = move || {
        rows.with(|r| {
            r.get(at.index())
                .map(|e| e.name.clone())
                .unwrap_or_default()
        })
    };
    let cells = vec![
        ui::cell_grow(name).into_element(),
        model::status_cell_live_for(health, COL_STATUS).into_element(),
        ui::mono_cell(
            move || {
                rows.with(|r| {
                    r.get(at.index())
                        .map(|e| e.listen.clone())
                        .unwrap_or_default()
                })
            },
            COL_LISTEN,
        )
        .into_element(),
        ui::quiet_cell(
            move || {
                rows.with(|r| {
                    r.get(at.index())
                        .map(|e| e.rules.clone())
                        .unwrap_or_default()
                })
            },
            COL_RULES,
        )
        .into_element(),
        // `EnvView` 没有“最近活动”字段：不编时间，代之以健康原因（有就写，没有写 —）。
        ui::quiet_cell(
            move || {
                rows.with(|r| {
                    r.get(at.index())
                        .map(|e| e.reason.clone().unwrap_or_else(|| "—".to_owned()))
                        .unwrap_or_else(|| "—".to_owned())
                })
            },
            COL_LAST,
        )
        .into_element(),
        action_cell(at, rows, ctx).into_element(),
    ];
    let selected = ctx.selected;
    ui::row_shell(
        move || {
            let n = rows.with(|r| {
                r.get(at.index())
                    .map(|e| e.name.clone())
                    .unwrap_or_default()
            });
            selected.get().as_deref() == Some(n.as_str())
        },
        move || {
            actions::open_drawer(
                ctx,
                rows.with(|r| {
                    r.get(at.index())
                        .map(|e| e.name.clone())
                        .unwrap_or_default()
                }),
            )
        },
    )(cells)
}

fn action_cell(at: Position, rows: Memo<Vec<Env>>, ctx: Ctx) -> impl IntoElement {
    let health = move || {
        rows.with(|r| {
            r.get(at.index())
                .map(|e| e.health)
                .unwrap_or(Health::Failed)
        })
    };
    view()
        .w(px(COL_ACTION))
        .flex_row()
        .items_center()
        .pl(px(6.0))
        .child(ui::btn_text_busy(
            move || health().action().to_owned(),
            move || match health() {
                Health::Running => (t::ink_secondary)(),
                _ => (t::brand_ink)(),
            },
            move || {
                rows.with(|r| {
                    r.get(at.index())
                        .map(|e| ctx.busy_envs.get().contains(&e.name))
                        .unwrap_or(false)
                })
            },
            move || {
                actions::act(
                    ctx,
                    rows.with(|r| {
                        r.get(at.index())
                            .map(|e| e.name.clone())
                            .unwrap_or_default()
                    }),
                    health(),
                )
            },
        ))
        .child(ui::spacer(2.0))
        .child(ui::with_hint_on(
            ui::btn_text("⋯", t::ink_tertiary, move || {
                actions::open_drawer(
                    ctx,
                    rows.with(|r| {
                        r.get(at.index())
                            .map(|e| e.name.clone())
                            .unwrap_or_default()
                    }),
                )
            }),
            "查看详情",
        ))
        .child(ui::spacer(4.0))
}

// ---- 详情抽屉 ------------------------------------------------------------

/// 抽屉由 `shell` 在 `drawer.get()` 为真时才挂上；这里假定选中的环境还在，
/// 环境被删（或快照里没了）就什么也不画。
pub fn drawer(ctx: Ctx) -> impl IntoElement {
    let name = ctx.selected.get().unwrap_or_default();
    match ctx.envs.get().into_iter().find(|e| e.name == name) {
        Some(e) => drawer_inner(ctx, e).into_element(),
        None => view().into_element(),
    }
}

fn drawer_inner(ctx: Ctx, e: Env) -> impl IntoElement {
    let name = signal(e.name.clone());
    let open = ctx.drawer;
    // 浮卡式抽屉：四周留 `PAGE_GAP`，和内容卡片同一套间距语言，不再贴边满高。
    view()
        .absolute()
        .top(px(m::PAGE_GAP))
        .right(px(m::PAGE_GAP))
        .bottom(px(m::PAGE_GAP))
        .z_index(1)
        .w(px(m::DRAWER_W))
        .flex_col()
        .bg(t::layer)
        .border_1()
        .border_color(t::card_stroke)
        .rounded(px(m::OVERLAY_RADIUS))
        // 抽屉是浮层（规格 §2 的 Drawer 走 `shadow_md`）：此前与页面同色仅靠
        // 一条发丝线分隔，盖住的列表列看起来像被截断。
        .shadow_md()
        .shadow_color(t::shadow_tint())
        .overflow_hidden()
        .child(drawer_head(e.name.clone(), e.health, open))
        .child(
            view()
                .flex_1()
                .flex_col()
                .p(px(16.0))
                .child(drawer_body(&e)),
        )
        .child(drawer_footer(ctx, name))
}

fn drawer_head(name: String, health: Health, open: Signal<bool>) -> impl IntoElement {
    view()
        .h(px(m::BAR_H))
        .w_full()
        .pl(px(16.0))
        .pr(px(8.0))
        .flex_row()
        .items_center()
        .border_b_1()
        .border_color(t::divider)
        .child(
            text(name)
                .text_size(px(f::BODY))
                .font_family(f::FONT_TEXT)
                .font_weight(f::W_SEMIBOLD)
                .text_color(t::ink),
        )
        .child(ui::spacer(8.0))
        .child(model::status_cell_for(health, COL_STATUS))
        .child(view().flex_1())
        .child(ui::with_hint_on(
            ui::btn_text("✕", t::ink_secondary, move || open.set(false)),
            "关闭",
        ))
}

fn drawer_body(e: &Env) -> impl IntoElement {
    let mut body = view()
        .flex_col()
        .child(ui::section_label("环境"))
        .child(ui::kv("名称", e.name.clone(), false))
        .child(ui::kv("状态", e.health.label(), false))
        .child(ui::kv("监听", e.listen.clone(), true))
        .child(ui::kv(
            "上游",
            e.upstream.clone().unwrap_or_else(|| "直连".to_owned()),
            false,
        ));

    // 故障原因就是真数据里的 `health_reason`，没有就不编一条。
    if let Some(reason) = e.reason.clone() {
        body = body.child(ui::vspacer(10.0)).child(ui::alert(
            ui::Tone::Caution,
            e.health.label(),
            reason,
        ));
    }

    body.child(ui::vspacer(16.0))
        .child(ui::section_label("规则"))
        .child(ui::kv("规则集", e.rules.clone(), false))
        .child(ui::vspacer(10.0))
        .child(ui::section_label("代理地址"))
        .child(
            view()
                .w_full()
                .p(px(10.0))
                .rounded(m::radius)
                .border_1()
                .border_color(t::control_stroke)
                .bg(t::card)
                .child(
                    text(e.proxy_command.clone())
                        .text_size(px(f::CAPTION))
                        .font_family(f::FONT_MONO)
                        .text_color(t::ink_secondary),
                ),
        )
        .child(view().flex_1())
}

fn drawer_footer(ctx: Ctx, name: Signal<String>) -> impl IntoElement {
    let command = ctx
        .envs
        .get()
        .into_iter()
        .find(|e| Some(&e.name) == ctx.selected.get().as_ref())
        .map(|e| e.proxy_command)
        .unwrap_or_default();
    let command = signal(command);
    view()
        .h(px(m::BAR_H))
        .w_full()
        .px(px(16.0))
        .flex_row()
        .items_center()
        .border_t_1()
        .border_color(t::divider)
        .child(ui::btn_primary_icon(
            "复制地址",
            ui::IconKind::Copy,
            move || actions::copy_proxy(ctx, command.get()),
        ))
        .child(ui::spacer(8.0))
        .child(ui::btn_subtle("换个端口", move || {
            actions::reallocate_port(ctx, name.get())
        }))
        .child(ui::spacer(8.0))
        // 行菜单是抓包页的快捷入口：先选好环境，再切到顶层「抓包」页。
        .child(ui::btn_subtle("抓包日志", move || {
            ctx.capture_env.set(Some(name.get()));
            ctx.drawer.set(false);
            ctx.page.set(2);
        }))
        .child(view().flex_1())
        .child(ui::btn_subtle("编辑配置", move || {
            actions::open_env_editor(ctx, name.get())
        }))
        .child(ui::spacer(8.0))
        // 删除不直接做：先弹确认（全仓唯一不可逆的动作，也是唯一用胭脂填充的按钮）。
        .child(ui::btn_text("删除环境", t::critical, move || {
            actions::ask(ctx, actions::Confirm::delete_env(&name.get()))
        }))
}
