//! 实例页：搜索 + 筛选片 + 表格 + 详情抽屉。
//!
//! 表格走 nsh-longbridge 的 `data_table`：它自带虚拟化（只造视口附近的行）、
//! 行选中、键盘游标与滚动条，替掉了此前手搭的「表头 + `nsh_core::list`」。
//! 观感（行高、字阶、描边、选中色、空态）全部来自库的令牌。

use nsh_core::prelude::*;
use nsh_longbridge::{
    ButtonVariant, DataTableColumn, DataTableRows, IconName, Size, button, data_table, tooltip,
};

use crate::actions::{self, Ctx};
use crate::model::{self, Env, Health};

// ---- 列宽 ----------------------------------------------------------------
//
// 归页面而不是设计系统：列宽是这张表的排版决定。

const COL_STATUS: f32 = 150.0;
const COL_LISTEN: f32 = 190.0;
const COL_RULES: f32 = 120.0;
const COL_LAST: f32 = 180.0;
const COL_ACTION: f32 = 124.0;

fn column(key: &'static str, title: &'static str, width: f32) -> DataTableColumn {
    let mut c = DataTableColumn::default();
    c.key = key.into();
    c.title = Some(title.into());
    c.width = Some(nsh_core::geometry::px(width));
    c
}

// ---- 实例页 --------------------------------------------------------------

/// 一级目的地「实例」（侧栏）。
pub fn instances_page(ctx: Ctx, filter: Signal<usize>, search: Signal<String>) -> impl IntoElement {
    super::frame::page_frame(
        vec![
            toolbar(ctx, filter, search).into_element(),
            when(
                move || ctx.inline_notice().is_some(),
                move || {
                    let (_, notice) = ctx.inline_notice().expect("error bar is visible");
                    envboard_ui::chrome::error_bar(notice.title, notice.line(), move || {
                        ctx.dismiss_inline()
                    })
                },
            )
            .into_element(),
        ],
        vec![instance_table(ctx, filter, search).into_element()],
    )
}

fn toolbar(ctx: Ctx, filter: Signal<usize>, search: Signal<String>) -> impl IntoElement {
    use nsh_longbridge::{Input, input, toggle_group, toggle_group_item};

    let c = move || model::counts(&ctx.envs.get());
    let search_field = component_ref::<Input>();

    envboard_ui::chrome::toolbar(vec![
        input()
            .component_ref(&search_field)
            .value(move || Some(search.get().into()))
            .on_change(move |value: &String| search.set(value.clone()))
            .placeholder("搜索环境、端口或规则")
            .app_class(Some("w-[300px]".into()))
            .into_element(),
        toggle_group()
            .value(move || Some(vec![format!("{}|{}", filter.get(), c().total).into()]))
            .on_change(move |values: &Vec<SharedString>| {
                if let Some(first) = values.first()
                    && let Some(id) = first.split('|').next()
                    && let Ok(n) = id.parse::<usize>()
                {
                    filter.set(n);
                }
            })
            .child(
                toggle_group_item()
                    .value(format!("0|{}", c().total))
                    .child(format!("全部 {}", c().total)),
            )
            .child(
                toggle_group_item()
                    .value("1|0")
                    .child(format!("运行中 {}", c().running)),
            )
            .child(
                toggle_group_item()
                    .value("2|0")
                    .child(format!("已停止 {}", c().stopped)),
            )
            .child(
                toggle_group_item()
                    .value("3|0")
                    .child(format!("需处理 {}", c().attention)),
            )
            .into_element(),
        view().flex_1().into_element(),
        button()
            .variant(ButtonVariant::Outline)
            .icon(IconName::LoaderCircle)
            .on_press(move |_: &_| actions::refresh_now(ctx))
            .child("刷新")
            .into_element(),
        button()
            .variant(ButtonVariant::Default)
            .icon(IconName::Plus)
            .element_ref(&ctx.new_env_ref)
            .on_press(move |_: &_| actions::new_env(ctx))
            .child("新建环境")
            .into_element(),
    ])
}

fn instance_table(ctx: Ctx, filter: Signal<usize>, search: Signal<String>) -> impl IntoElement {
    // 过滤结果先算一次（`computed`）：否则每一格每次取值都要把 10k 条过滤、
    // 克隆一遍。`data_table` 只对可见的行调 `render_cell`，所以行数与过滤
    // 成本都与视口大小无关。
    let rows: Memo<Vec<Env>> =
        computed(move || model::filtered(&ctx.envs.get(), filter.get(), &search.get()));

    let columns = vec![
        column("name", "环境", 0.0),
        column("status", "状态", COL_STATUS),
        column("listen", "监听", COL_LISTEN),
        column("rules", "规则", COL_RULES),
        column("reason", "状态原因", COL_LAST),
        column("action", "操作", COL_ACTION),
    ];

    // 第一列吃剩余宽度：给一个 `grow` 让它撑开，其余列固定。
    let mut columns = columns;
    if let Some(first) = columns.first_mut() {
        first.grow = Some(1.0);
        first.width = None;
    }

    let empty = computed(move || {
        if ctx.envs.get().is_empty() {
            if ctx.feedback.get().connection.is_some() {
                "代理引擎尚未就绪，列表为空不代表没有环境 —— 原因见上方错误条。".to_owned()
            } else {
                "还没有环境：点右上角「新建环境」建第一个。".to_owned()
            }
        } else if !search.get().trim().is_empty() {
            format!("没有匹配「{}」的环境", search.get().trim())
        } else {
            format!("「{}」筛选下没有环境", filter_name(filter.get()))
        }
    });

    data_table()
        .app_class(Some("h-full w-full".into()))
        .size(Size::Lg)
        .accessibility_label("环境列表")
        .columns(columns)
        .row_height(px(36.0))
        .header_height(px(32.0))
        .data(move || rows_table(rows))
        .empty(nsh_longbridge::empty().child(
            nsh_longbridge::empty_header().child(nsh_longbridge::empty_title().child(empty.get())),
        ))
        .on_row_press(move |press: &nsh_longbridge::DataTablePress| {
            let name = rows.with(|r| {
                r.get(press.row as usize)
                    .map(|e| e.name.clone())
                    .unwrap_or_default()
            });
            actions::open_drawer(ctx, name);
        })
        .render_cell(move |cell: &nsh_longbridge::DataTableCell| {
            let index = cell.row as usize;
            let key = cell.key.as_str();
            let env_at = move || rows.with(|r| r.get(index).cloned());
            match key {
                "status" => {
                    let health = env_at().map(|e| e.health).unwrap_or(Health::Failed);
                    envboard_ui::chrome::cell_wrap(model::status_badge(health))
                }
                "listen" => envboard_ui::chrome::mono_cell(cell.text.clone()),
                "rules" => envboard_ui::chrome::muted_cell(cell.text.clone()),
                "action" => action_cell(ctx, env_at()),
                _ => envboard_ui::chrome::body_cell(cell.text.clone()),
            }
        })
        .into_element()
}

fn rows_table(rows: Memo<Vec<Env>>) -> DataTableRows {
    rows.with(|list| {
        let mut table = DataTableRows::new(list.len());
        table = table.texts("name", list.iter().map(|e| e.name.as_str()));
        table = table.texts("status", list.iter().map(|e| e.health.label()));
        table = table.texts("listen", list.iter().map(|e| e.listen.as_str()));
        table = table.texts("rules", list.iter().map(|e| e.rules.as_str()));
        table = table.texts(
            "reason",
            list.iter().map(|e| e.reason.as_deref().unwrap_or("—")),
        );
        table
    })
}

fn filter_name(filter: usize) -> &'static str {
    match filter {
        1 => "运行中",
        2 => "已停止",
        3 => "需处理",
        _ => "全部",
    }
}

fn action_cell(ctx: Ctx, env: Option<Env>) -> AnyElement {
    let Some(env) = env else {
        return view().into_element();
    };
    let name = env.name.clone();
    let busy = ctx.busy_envs.get().contains(&name);
    let health = env.health;
    let name_for_act = name.clone();
    let name_for_menu = name.clone();
    view()
        .flex_row()
        .items_center()
        .gap(px(4.0))
        .child(
            button()
                .variant(ButtonVariant::Ghost)
                .size(Size::Sm)
                .loading(busy)
                .on_press(move |_: &_| actions::act(ctx, name_for_act.clone(), health))
                .child(health.action()),
        )
        .child(
            tooltip().child("查看详情").child(
                button()
                    .variant(ButtonVariant::Ghost)
                    .size(Size::Sm)
                    .icon_only(true)
                    .icon(IconName::Ellipsis)
                    .accessibility_label("查看详情")
                    .on_press(move |_: &_| actions::open_drawer(ctx, name_for_menu.clone())),
            ),
        )
        .into_element()
}

// ---- 详情抽屉 ------------------------------------------------------------

/// 抽屉由 `shell` 在 `drawer.get()` 为真时才挂上。
pub fn drawer(ctx: Ctx) -> impl IntoElement {
    let name = ctx.selected.get().unwrap_or_default();
    match ctx.envs.get().into_iter().find(|e| e.name == name) {
        Some(e) => drawer_inner(ctx, e).into_element(),
        None => view().into_element(),
    }
}

fn drawer_inner(ctx: Ctx, e: Env) -> impl IntoElement {
    use nsh_longbridge::{
        AlertVariant, alert, alert_description, alert_title, description_details, description_item,
        description_list, description_term, separator,
    };

    let name = signal(e.name.clone());
    let open = ctx.drawer;
    let health = e.health;
    let running = health == Health::Running;
    let reason = e.reason.clone();
    let body_env = e.clone();

    let body = description_list()
        .child(
            description_item()
                .child(description_term().child("名称"))
                .child(description_details().child(body_env.name.clone())),
        )
        .child(
            description_item()
                .child(description_term().child("状态"))
                .child(description_details().child(model::status_badge(health))),
        )
        .child(
            description_item()
                .child(description_term().child("监听"))
                .child(description_details().child(body_env.listen.clone())),
        )
        .child(
            description_item()
                .child(description_term().child("上游代理"))
                .child(
                    description_details().child(
                        body_env
                            .upstream
                            .clone()
                            .unwrap_or_else(|| "直连".to_owned()),
                    ),
                ),
        )
        .child(
            description_item()
                .child(description_term().child("规则集"))
                .child(description_details().child(body_env.rules.clone())),
        );

    let body = if let Some(reason) = reason {
        body.child(
            alert()
                .variant(AlertVariant::Warning)
                .child(alert_title().child(health.label()))
                .child(alert_description().child(reason)),
        )
    } else {
        body
    };

    let body = body.child(separator()).child(
        description_item()
            .child(description_term().child("代理命令"))
            .child(description_details().child(envboard_ui::chrome::mono_text(
                body_env.proxy_command.clone(),
            ))),
    );

    let command = e.proxy_command;
    let name_for_port = name;
    let name_for_capture = name;
    let name_for_edit = name;
    let name_for_delete = name;

    view()
        .absolute()
        .top(px(envboard_ui::layout::PAGE_GAP))
        .right(px(envboard_ui::layout::PAGE_GAP))
        .bottom(px(envboard_ui::layout::PAGE_GAP))
        .z_index(1)
        .w(px(envboard_ui::layout::DRAWER_W))
        .flex_col()
        // 抽屉是浮层：不透明面 + 一圈描边 + 投影，否则下面的列表会透上来。
        .rounded(envboard_ui::chrome::radius_lg())
        .border_1()
        .border_color(envboard_ui::chrome::divider())
        .bg(envboard_ui::chrome::layer_bg())
        .shadow_lg()
        .shadow_color(envboard_ui::chrome::shadow_color())
        .overflow_hidden()
        .child(
            // 抽屉头
            view()
                .flex_row()
                .items_center()
                .gap(px(8.0))
                .p(px(16.0))
                .child(envboard_ui::chrome::title_text(e.name.clone()))
                .child(model::status_badge(health))
                .child(view().flex_1())
                .child(
                    tooltip().child("关闭").child(
                        button()
                            .variant(ButtonVariant::Ghost)
                            .size(Size::Sm)
                            .icon_only(true)
                            .icon(IconName::X)
                            .accessibility_label("关闭")
                            .on_press(move |_: &_| open.set(false)),
                    ),
                ),
        )
        .child(
            nsh_longbridge::scroll_area()
                .flex_1()
                .child(view().p(px(16.0)).flex_col().gap(px(12.0)).child(body)),
        )
        .child(separator())
        .child(
            // 抽屉脚
            view()
                .flex_row()
                .items_center()
                .gap(px(8.0))
                .p(px(16.0))
                .child(
                    button()
                        .variant(ButtonVariant::Default)
                        .size(Size::Sm)
                        .icon(IconName::Copy)
                        .on_press(move |_: &_| actions::copy_proxy(ctx, command.clone()))
                        .child("复制代理命令"),
                )
                .child(
                    // 运行中换端口会被后端拒绝（端口是环境的对外身份，须显式停机）。
                    // 这里直接禁用 + 说明原因，比让用户点一下再看报错好。
                    tooltip()
                        .child(if running {
                            "先停止实例，再换端口"
                        } else {
                            "在端口区间内换一个空闲端口"
                        })
                        .child(
                            button()
                                .variant(ButtonVariant::Outline)
                                .size(Size::Sm)
                                .disabled(running)
                                .on_press(move |_: &_| {
                                    actions::reallocate_port(ctx, name_for_port.get())
                                })
                                .child("换个端口"),
                        ),
                )
                .child(
                    button()
                        .variant(ButtonVariant::Outline)
                        .size(Size::Sm)
                        .on_press(move |_: &_| {
                            ctx.capture_env.set(Some(name_for_capture.get()));
                            ctx.drawer.set(false);
                            actions::go_route(ctx, crate::model::Route::Capture);
                        })
                        .child("抓包记录"),
                )
                .child(view().flex_1())
                .child(
                    button()
                        .variant(ButtonVariant::Ghost)
                        .size(Size::Sm)
                        .on_press(move |_: &_| actions::open_env_editor(ctx, name_for_edit.get()))
                        .child("编辑配置"),
                )
                .child(
                    button()
                        .variant(ButtonVariant::Ghost)
                        .size(Size::Sm)
                        .on_press(move |_: &_| {
                            actions::ask(ctx, actions::Confirm::delete_env(&name_for_delete.get()))
                        })
                        .child("删除环境"),
                ),
        )
        .into_element()
}
