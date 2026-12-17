//! envboard 的壳：标题栏、左侧导航、六个一级页面、一条全局状态条、一条轻提示。
//!
//! 空间与度量的分工照 `docs/envboard-设计系统.md`：标题栏 40、侧栏 200、
//! 行 36、表头 32、控件 32、抽屉 480、状态条 28。颜色一律经
//! `tokens.rs`（→ `crates/ui/themes/default.json`），页面里没有 hex；
//! 状态条的计数一律经 `model`，不手写“8 环境 · 3 运行”这种会漂的字符串。
//!
//! M3：`envs` 是一个信号，初值来自 `AdminService::snapshot()`；B1 起循环挂在
//! `env_sync` 那棵受 `live::visible()` 门控的子树里，可见时 800ms 兜底一拍、
//! 隐藏时整个卸载。写操作自己刷一次（`actions`），所以点完立刻变，不靠下一拍。
//! `NG_GOLDEN=1` 时不启宿主、用 `model::fixture()`——golden 要的是**像素**，不是账本内容。

use nsh_core::desktop::{Backdrop, TitleBarOptions, TitleBarStyle, WindowAttributes};
use nsh_core::element::ImageSrc;
use nsh_core::element::desktop;
use nsh_core::prelude::*;

use nsh_longbridge::ButtonVariant;
use nsh_longbridge::{IconName, Size as ControlSize, button, tooltip};

use envboard_ui::chrome;
use envboard_ui::layout as m;

use crate::actions::{self, Ctx};
use crate::brand;
use crate::feedback::{Channel, Feedback};
use crate::live;
use crate::model::{self, Env, Route};
use crate::pages;
use crate::prefs::{self, ThemeChoice};
use crate::service;

/// 测试口径一律走 `envboard_nsh::harness_*`：默认构建（发布物）里这些变量无效，
/// 只连真宿主、只渲染真数据。
fn flag(name: &str) -> bool {
    crate::harness_flag(name)
}

fn dark() -> bool {
    flag("NG_DARK")
}

/// golden 走 fixture：不启宿主、不碰真状态目录，基线只反映像素。
fn fixture_mode() -> bool {
    flag("NG_GOLDEN")
}

/// 压力口径（G3）：`NG_STRESS=10000` 让首帧直接铺 10k 行（同 `fixture` 的前八条）。
/// 与 golden 一样不启宿主 —— 量的是列表渲染，不是账本写入。
fn stress_rows() -> usize {
    crate::harness_var("NG_STRESS")
        .and_then(|v| v.parse().ok())
        .unwrap_or(0)
}

/// `NG_PAGE=env|instances|rules|proxies|upstream|capabilities|cert|capture`（`env` 为旧口径别名）。
/// `NG_CAPTURE=1` 等价于 `NG_PAGE=capture`（抓包基线自己一个开关）。
fn route_from_env() -> Route {
    match crate::harness_var("NG_PAGE").unwrap_or_default().as_str() {
        "rules" => Route::Rules,
        "proxies" | "upstream" => Route::Proxies,
        "capabilities" => Route::Capabilities,
        "cert" => Route::Certificate,
        "capture" => Route::Capture,
        _ => Route::Instances,
    }
}

fn capture_from_env() -> bool {
    flag("NG_CAPTURE") || crate::harness_var("NG_PAGE").as_deref() == Some("capture")
}

fn selected_from_env(envs: &[Env]) -> Option<String> {
    match crate::harness_var("NG_SELECTED") {
        Some(v) if !v.is_empty() => return Some(v),
        _ => {}
    }
    // 旧口径是“选中第 3 行”，现在行随数据变，改成按名字选：proxy-c 是 fixture 里
    // 那个不健康的环境，抽屉基线就是它。
    envs.get(2).map(|e| e.name.clone())
}

fn drawer_from_env() -> bool {
    flag("NG_DRAWER")
}

/// 主题初值：`NG_DARK=1`（golden 深色用例）→ 夜黛；没有宿主（golden/压力）→ 跟随系统；
/// 有宿主就读用户的 `ui.json`。
fn initial_theme(synthetic: bool) -> ThemeChoice {
    if dark() {
        return ThemeChoice::Dark;
    }
    if synthetic {
        return ThemeChoice::System;
    }
    service::ui_prefs_file()
        .and_then(prefs::theme)
        .unwrap_or(ThemeChoice::System)
}

// 内核版本只在设置「关于」页显示：标题栏不再常驻叙述实现细节。

/// 一次轮询：快照（账本代次 + 全量）。代次没变就不动信号 —— 800ms 一拍的
/// `Signal::set` 会白跑一轮 diff，列表虽然一样也会闪一下。
/// 失败只写读取槽（状态条会跟着变）；成功只清读取槽，不动写入或页面错误。
fn poll_once(cx: Ctx, generation: &std::cell::Cell<u64>, first: bool) {
    apply_snapshot(cx, generation, service::snapshot(), first);
}

fn poll_snapshot(
    cx: Ctx,
    generation: &std::cell::Cell<u64>,
    snapshot: Result<(u64, Vec<envboard_protocol::EnvView>), envboard_engine::Error>,
) {
    apply_snapshot(cx, generation, snapshot, false);
}

fn apply_snapshot(
    cx: Ctx,
    generation: &std::cell::Cell<u64>,
    snapshot: Result<(u64, Vec<envboard_protocol::EnvView>), envboard_engine::Error>,
    first: bool,
) {
    match snapshot {
        Ok((cursor, views)) => {
            // 代次没变也是读成功：必须清读取错误，但不能清写入或页面错误。
            cx.feedback.update(|feedback| feedback.clear(Channel::Read));
            if !first && cursor == generation.get() {
                return;
            }
            generation.set(cursor);
            let envs: Vec<Env> = views.into_iter().map(Env::from_view).collect();
            // 抽屉选中的环境被删了：顺手关掉，不留一个空抽屉。
            if let Some(sel) = cx.selected.get()
                && !envs.iter().any(|e| e.name == sel)
            {
                cx.drawer.set(false);
                cx.selected.set(None);
            }
            cx.envs.set(envs);
        }
        Err(error) => {
            cx.feedback
                .update(|feedback| feedback.set(Channel::Read, "数据面读取失败", error));
        }
    }
}

#[component]
pub fn App() -> impl IntoElement {
    let fixture = fixture_mode();
    let stress = stress_rows();
    let synthetic = fixture || stress > 0;
    let initial: Vec<Env> = if synthetic {
        model::fixture_n(if stress > 0 { stress } else { 8 })
    } else {
        Vec::new()
    };
    let envs = signal(initial.clone());
    let route = signal(route_from_env());
    let filter = signal(0usize);
    let search = signal(String::new());
    // 抓包子页：默认关；`NG_CAPTURE`/`NG_PAGE=capture` 时直接落在第一个环境上
    // （golden 与截图不用点到入口才有内容可拍）。
    let capture_env = signal(if capture_from_env() {
        initial.first().map(|env| env.name.clone())
    } else {
        None
    });
    let selected = signal(if synthetic {
        selected_from_env(&envs.get())
    } else {
        None
    });
    let drawer = signal(drawer_from_env());
    let busy_envs = signal(Vec::<String>::new());
    let ca_busy = signal(false);
    let feedback = signal(Feedback::default());
    let toast = signal(None::<String>);
    let ca = signal(None::<model::Ca>);
    let ca_missing = signal(false);
    let settings = signal(flag("NG_SETTINGS"));
    let confirm = signal(None::<actions::Confirm>);
    let rules = signal(model::catalog::RulesState::Idle);
    let rule_editor = signal(None::<model::catalog::RuleEditor>);
    let proxies = signal(model::catalog::ProxiesState::Idle);
    let proxy_editor = signal(None::<model::catalog::ProxyEditor>);
    let env_editor = signal(None::<model::form::EnvEditor>);
    let capabilities = signal(model::catalog::CapabilitiesState::Idle);
    let capability_editor = signal(None::<model::catalog::CapabilityEditor>);
    let capability_kinds = signal(model::catalog::CapabilityKindsState::Idle);
    // 主题的初值：`NG_DARK` 优先（golden 的深色用例），否则读用户偏好，
    // 都没有就跟随系统 —— 与桌面形态同一份 `ui.json`、同一套回退。
    let theme = signal(initial_theme(synthetic));
    // 「关闭窗口时退出程序」：默认常驻（方案 §6.1 第 6 条）。有宿主时读用户的
    // `ui.json`；没有宿主（golden / 压力）时不碰文件，取默认。
    let close_to_tray = signal(if synthetic {
        true
    } else {
        service::ui_prefs_file()
            .and_then(prefs::close_to_tray)
            .unwrap_or(true)
    });
    // 侧栏收起态：golden/压力一律展开（基线口径稳定）；有宿主时读 `ui.json`。
    let sidebar_collapsed = signal(if synthetic {
        false
    } else {
        service::ui_prefs_file()
            .and_then(prefs::sidebar_collapsed)
            .unwrap_or(false)
    });

    let cx = Ctx {
        route,
        sidebar_collapsed,
        envs,
        busy_envs,
        ca_busy,
        feedback,
        toast,
        selected,
        drawer,
        ca,
        ca_missing,
        settings,
        confirm,
        theme,
        capture_env,
        close_to_tray,
        rules,
        rule_editor,
        proxies,
        proxy_editor,
        env_editor,
        capabilities,
        capability_editor,
        capability_kinds,
    };

    // 落地的外观：偏好是“跟随系统”时交给平台自己判，别在这里猜系统是深是浅。
    set_color_scheme(theme.get().appearance());

    // harness 只有一个播种入口：所有 NG_* 的样本数据都在 App 起来之前一次写进 Ctx，
    // 页面函数只读信号，不再自己判 `NG_GOLDEN` 再 set（治理批次 3）。
    if flag("NG_GOLDEN") || flag("NG_PLAIN") {
        // 没有宿主也要有证书页：样本值 + 直接置位，截图与 golden 才稳定。
        ca.set(Some(model::fixture_ca()));
        if !matches!(
            proxies.get_untracked(),
            model::catalog::ProxiesState::Ready(_)
        ) {
            proxies.set(model::catalog::ProxiesState::Ready(
                model::catalog::fixture_proxies(),
            ));
        }
        if !matches!(
            capabilities.get_untracked(),
            model::catalog::CapabilitiesState::Ready(_)
        ) {
            capabilities.set(model::catalog::CapabilitiesState::Ready(Vec::new()));
        }
        if !matches!(
            capability_kinds.get_untracked(),
            model::catalog::CapabilityKindsState::Ready(_)
        ) {
            capability_kinds.set(model::catalog::CapabilityKindsState::Ready(vec![
                "signer".to_owned(),
            ]));
        }
    }
    if flag("NG_GOLDEN") && !matches!(rules.get_untracked(), model::catalog::RulesState::Ready(_)) {
        rules.set(model::catalog::RulesState::Ready(vec![
            "api-rewrite".to_owned(),
            "mock-json".to_owned(),
        ]));
    }

    if flag("NG_CONFIRM") {
        // 截图/基线用：直接把删除确认框摆出来（删的是样本里那个不健康的环境）。
        confirm.set(Some(actions::Confirm::delete_env("proxy-c")));
    }
    if flag("NG_ENV_EDITOR") {
        // 截图/基线用：直接把新建环境编辑器摆出来（空白新建草稿）。
        env_editor.set(Some(model::form::EnvEditor::new(
            model::form::EnvDraft::new(),
        )));
    }
    if flag("NG_PROXY_EDITOR") {
        // 截图/基线用：直接把新建上游代理编辑器摆出来（空白新建草稿）。
        proxy_editor.set(Some(model::catalog::ProxyEditor::new(
            model::form::ProxyDraft::new(),
            false,
            false,
        )));
    }

    if !synthetic && !crate::main_started() && service::service().is_none() {
        // 打包路径（`nsh package` 的 Windows 运行器直接 `Root::of::<App>()`，
        // 不经过 `main.rs`）下补进程级启动：日志 → 单实例 preflight → 起宿主。
        // cargo 直跑时 `main.rs` 已做过并 mark，整段跳过。失败语义与 `main.rs`
        // 一致：次实例/旧版占锁以退出码结束，宿主错误记到 boot_error 落下方错误槽。
        if let Err(code) = crate::start_packaged_process() {
            std::process::exit(i32::from(code));
        }
    }

    if !synthetic {
        // 没有宿主时界面不许假装“已连接”：把启动失败的那句话直接放进错误槽。
        if service::service().is_none() {
            let line = service::boot_error().unwrap_or("宿主未启动");
            feedback.update(|feedback| {
                feedback.set(
                    Channel::Connection,
                    "宿主启动失败",
                    envboard_engine::Error::internal_error(line),
                );
            });
        }
    }

    // B1：环境快照的循环不再挂在 `App()` 上，而是挂进 `env_sync` 那棵受可见性
    // 门控的子树（见下面的 `when(live::visible, ...)`）。隐藏时子树卸载，
    // `spawn` 随 owner 结束、定时器被 `TimerKey` 取回 —— 隐藏态零唤醒。
    let live_data = !synthetic && service::service().is_some();

    // T1（P6）托盘探针优先：它要测的是「托盘行为能不能成立」，与产品托盘
    // 同时挂会各挂一份图标。只在 `NG_TRAY_PROBE=1` 的 harness 构建里生效。
    #[cfg(feature = "harness")]
    let probe = crate::tray_probe::enabled();
    #[cfg(not(feature = "harness"))]
    let probe = false;
    if probe {
        #[cfg(feature = "harness")]
        crate::tray_probe::install();
    } else {
        // T2：产品托盘（关窗即隐藏、单击唤出、菜单计数、tooltip）。
        crate::tray::install();
    }

    // N2（方案 §5.2）：二次启动的激活请求由等待线程**推**给界面（B3 起不再轮询），
    // 界面把窗口拉到前台。产品代码，不在 harness 后面 —— 否则发布物里「双击唤出」
    // 就只剩 N1 的「请自己找窗口」。
    crate::single_instance::install();

    // NSH 0.7+ 窗口模型 v2：app host 不可见，可见窗口由这里声明。
    // 标题栏 / Mica / 阴影 / 关窗接管 / 尺寸全随窗口声明（main.rs 不再传 main_window）。
    let mut title_bar_opts = TitleBarOptions::default();
    title_bar_opts.style = TitleBarStyle::Hidden;
    title_bar_opts.height = Some(px(40.0));
    let mut attributes = WindowAttributes::default();
    attributes.title_bar = Some(title_bar_opts);
    // golden / 抓真数据帧时不启用 Mica、不带投影 —— 抓图逐像素稳定。
    let plain = flag("NG_GOLDEN") || flag("NG_PLAIN");
    attributes.backdrop = Some(if plain {
        Backdrop::None
    } else {
        Backdrop::Window
    });
    attributes.shadow = Some(!plain);
    // `attributes!` 的字段是「有没有提供」再套一层 Option，双 Some。
    attributes.min_size = Some(Some(Size {
        width: Points(1120.0),
        height: Points(720.0),
    }));
    // 关窗由应用接管：默认藏进托盘，设置里关常驻时由 tray 走正常退出。
    attributes.close_on_press = Some(false);

    desktop::window()
        .id("main")
        .title(brand::WINDOW_TITLE.to_owned())
        .default_size(Size {
            width: Points(1280.0),
            height: Points(840.0),
        })
        .attributes(attributes)
        .on_close_press(move |reason| crate::tray::handle_close_press(cx, reason))
        .content(move || {
            // 渲染时拿到可见窗口 handle，供托盘 / 单实例 / 退出路径使用。
            crate::winref::set(desktop::current_window());
            view()
                .flex_1()
                .w_full()
                .h_full()
                .flex_col()
                // The window declares Mica (`backdrop: Window`), so the page fill is
                // translucent: 缟 at 0.80, 乌黑 at 0.80.
                .bg(chrome::page_bg)
                .overflow_hidden()
                // B1：只在窗口真的可见时挂载的「活体」子树。它不画任何东西（0×0、脱离
                // 流），只承载环境快照循环；隐藏即卸载，循环与定时器一起消失。
                .child(when(
                    move || live_data && live::visible(),
                    move || env_sync(cx),
                ))
                .child(title_bar(cx))
                // 主体横排：侧栏（单级导航）+ 内容列。抽屉/详情定位在内容列内，
                // inset 相对内容列（卡片边沿）计算，与旧整窗定位等价。
                .child(
                    view()
                        .flex_1()
                        .w_full()
                        .flex_row()
                        .overflow_hidden()
                        .child(sidebar_nav(cx))
                        .child(
                            view()
                                .flex_1()
                                .relative()
                                .overflow_hidden()
                                .child(when(
                                    move || route.get() == Route::Instances,
                                    move || pages::instances_page(cx, filter, search),
                                ))
                                .child(when(
                                    move || route.get() == Route::Rules,
                                    move || pages::rules_page(cx),
                                ))
                                .child(when(
                                    move || route.get() == Route::Proxies,
                                    move || pages::proxies_page(cx),
                                ))
                                .child(when(
                                    move || route.get() == Route::Capabilities,
                                    move || pages::capabilities_page(cx),
                                ))
                                .child(when(
                                    move || route.get() == Route::Capture,
                                    move || pages::capture::page(cx),
                                ))
                                .child(when(
                                    move || route.get() == Route::Certificate,
                                    move || pages::cert_page(cx),
                                ))
                                .child(when(
                                    move || route.get() == Route::Instances && cx.drawer.get(),
                                    move || pages::drawer(cx),
                                ))
                                // 轻提示：成功路径的一句话，浮在内容之上、状态条之上，3.2 秒自己走。
                                .child(when(
                                    move || cx.toast.get().is_some(),
                                    move || toast_pill(cx.toast.get().unwrap_or_default()),
                                )),
                        ),
                )
                .child(status_bar(cx))
                // 六个模态走同一个挂载点；返回的是兄弟节点，不套 wrapper，
                // 遮罩才盖得住状态条（见 `modal_host`）。
                .children(modal_host(cx))
        })
}

/// 模态唯一挂载点（治理批次 2）：设置、确认、四个编辑器全是平台原生 dialog
/// （焦点隔离、Esc 走各自的 `on_cancel`），外观由 `ui::dialog_shell` 画。
/// 六个 `when` 必须挂在根容器的最后一层，遮罩才盖得住状态条。
fn modal_host(cx: Ctx) -> Vec<AnyElement> {
    vec![
        when(
            move || cx.settings.get(),
            move || pages::settings_dialog(cx),
        )
        .into_element(),
        when(
            move || cx.confirm.get().is_some(),
            move || pages::confirm_dialog(cx),
        )
        .into_element(),
        when(
            move || cx.env_editor.get().is_some(),
            move || pages::env_editor(cx),
        )
        .into_element(),
        when(
            move || cx.rule_editor.get().is_some(),
            move || pages::rule_editor(cx),
        )
        .into_element(),
        when(
            move || cx.proxy_editor.get().is_some(),
            move || pages::proxy_editor(cx),
        )
        .into_element(),
        when(
            move || cx.capability_editor.get().is_some(),
            move || pages::capability_editor(cx),
        )
        .into_element(),
    ]
}

/// 环境快照的「活体」循环（B1，EB-DESIGN-006 §6.1）。
///
/// 只在 `live::visible()` 为真时被 `when` 挂载。挂载即同步读一次 —— 从托盘唤回
/// 的第一帧就是新鲜数据，不等下一拍；之后按可见态兜底拍轮询，代次没变不动信号。
///
/// 卸载（隐藏 / 最小化 / 锁屏 / 切虚拟桌面）时 owner 结束，`spawn` 取消，
/// NSH 把这条 `timer` 从队列里取回。**所以这里不需要任何「暂停」代码。**
fn env_sync(cx: Ctx) -> impl IntoElement {
    let generation = std::cell::Cell::new(0u64);
    poll_once(cx, &generation, true);
    spawn(async move {
        loop {
            timer(std::time::Duration::from_millis(live::SNAPSHOT_FALLBACK_MS)).await;
            match background(async { service::snapshot() }).await {
                Ok(snap) => poll_snapshot(cx, &generation, snap),
                Err(error) => cx.feedback.update(|feedback| {
                    feedback.set(
                        Channel::Read,
                        "数据面读取失败",
                        envboard_engine::Error::internal_error(format!("轮询任务失败：{error}")),
                    );
                }),
            }
        }
    });
    // 不占位、不参与布局：它只是个承载循环的挂载点。
    view().absolute().w(px(0.0)).h(px(0.0))
}

fn toast_pill(message: String) -> impl IntoElement {
    view()
        .absolute()
        .bottom(px(14.0))
        .left(px(0.0))
        .right(px(0.0))
        .flex_row()
        .justify_center()
        .child(
            view()
                .px(px(14.0))
                .py(px(6.0))
                .flex_row()
                .items_center()
                .rounded(chrome::radius_lg())
                .border_1()
                .border_color(chrome::divider)
                .bg(chrome::layer_bg)
                .child(text(message).text_size(px(chrome::TEXT_SM_PT))),
        )
}

// ---- 标题栏 --------------------------------------------------------------
//
// 平台接管窗框（`title_bar: Hidden`, `height: 40`），三个 caption 按钮由
// Windows 画在这条的右端，所以这里只留 138 pt 的位并让其余可拖。

/// 品牌记号：直接用应用图标本身（32×32 RGBA 上采样到 16 pt），不是另画的替形。
/// 与任务栏、Alt-Tab 看到的是同一枚图，换图标只换 `brand`。
fn brand_mark() -> impl IntoElement {
    let src = ImageSrc::rgba(brand::MARK_PX, brand::MARK_PX, brand::MARK_RGBA)
        .size(Size::new(px(20.0), px(20.0)));
    image(src).w(px(20.0)).h(px(20.0)).rounded(px(4.0))
}

fn title_bar(cx: Ctx) -> impl IntoElement {
    view()
        .h(px(m::TITLE_BAR_H))
        .w_full()
        .flex_row()
        .items_center()
        .window_drag(true)
        .relative()
        .pl(px(14.0))
        .child(brand_mark())
        .child(chrome::spacer(10.0))
        .child(
            text(brand::NAME)
                .text_size(px(chrome::TEXT_SM_PT))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(chrome::ink),
        )
        .child(chrome::spacer(8.0))
        .child(
            text(brand::TAGLINE)
                .text_size(px(chrome::TEXT_XS_PT))
                .text_color(chrome::ink_muted),
        )
        .child(view().flex_1())
        // 连接状态：轮询失败时这里立刻变橙并换字，不用等状态条被看见。
        .child(
            view()
                .h(px(20.0))
                .px(px(8.0))
                .flex_row()
                .items_center()
                .gap(px(5.0))
                .rounded(px(10.0))
                .border_1()
                .border_color(chrome::divider)
                .child(view().w(px(5.0)).h(px(5.0)).rounded(px(2.5)).bg(move || {
                    if cx.feedback.get().connection.is_some() {
                        chrome::caution_ink()
                    } else {
                        chrome::success_ink()
                    }
                }))
                .child(
                    text(move || {
                        if cx.feedback.get().connection.is_some() {
                            "连接异常"
                        } else {
                            "已连接"
                        }
                    })
                    .text_size(px(chrome::TEXT_XS_PT))
                    .text_color(chrome::ink_muted),
                ),
        )
        .child(chrome::spacer(8.0))
        .child(
            view()
                .h(px(20.0))
                .px(px(8.0))
                .flex_row()
                .items_center()
                .rounded(px(10.0))
                .bg(chrome::layer_bg)
                .child(
                    // 主题名随切随变（V-1）：标题栏报的是"现在是什么外观"。
                    // 入口在侧栏的「设置」上，这条只是回显。
                    tooltip().child("外观在设置中切换").child(
                        text(move || cx.theme.get().label())
                            .text_size(px(chrome::TEXT_XS_PT))
                            .text_color(chrome::ink_muted),
                    ),
                ),
        )
        .child(chrome::spacer(12.0))
        // Windows 画三个 caption 按钮的位置，一个不差。
        .child(view().w(px(m::CAPTION_W)))
}

// ---- 侧栏（单级导航） ----------------------------------------------------
//
// 六个一级目的地 + 分组标题 + 设置贴底（EB-UI-SIDEBAR-01）。
// 切换一律走 `actions::go_route`（抓包缺省选环境的副作用收在那里）。

fn sidebar_nav(cx: Ctx) -> impl IntoElement {
    let route = cx.route;
    let collapsed = cx.sidebar_collapsed;
    let icon_only = move || collapsed.get();

    // 一个目的地：库的 ghost 按钮（图标 + 文字），选中态用 `selected`。
    // 收起时只留图标 + tooltip。侧栏布局（宽、内边距、右边线）由 chrome 给。
    let item = move |icon: IconName,
                     label: &'static str,
                     selected: bool,
                     press: Box<dyn Fn() + 'static>| {
        let el = button()
            .variant(ButtonVariant::Ghost)
            .size(ControlSize::Sm)
            .icon(icon)
            .selected(selected)
            .icon_only(icon_only())
            .accessibility_label(label)
            .w_full()
            .on_press(move |_: &_| press());
        let el = if icon_only() {
            el
        } else {
            el.child(label).justify_start()
        };
        let el = el.into_element();
        if icon_only() {
            tooltip().child(label).child(el).into_element()
        } else {
            el
        }
    };

    chrome::sidebar(
        {
            let mut children: Vec<AnyElement> = Vec::new();
            if !collapsed.get() {
                children.push(chrome::nav_group_label("环境"));
            }
            children.push(item(
                IconName::Activity,
                "实例",
                route.get() == Route::Instances,
                Box::new(move || actions::go_route(cx, Route::Instances)),
            ));
            children.push(item(
                IconName::File,
                "规则",
                route.get() == Route::Rules,
                Box::new(move || actions::go_route(cx, Route::Rules)),
            ));
            children.push(item(
                IconName::ArrowRight,
                "上游代理",
                route.get() == Route::Proxies,
                Box::new(move || actions::go_route(cx, Route::Proxies)),
            ));
            children.push(item(
                IconName::Tag,
                "能力实例",
                route.get() == Route::Capabilities,
                Box::new(move || actions::go_route(cx, Route::Capabilities)),
            ));
            children.push(chrome::vspacer(8.0).into_element());
            children.push(nsh_longbridge::separator().into_element());
            children.push(chrome::vspacer(8.0).into_element());
            if !collapsed.get() {
                children.push(chrome::nav_group_label("工具"));
            }
            children.push(item(
                IconName::Search,
                "抓包",
                route.get() == Route::Capture,
                Box::new(move || actions::go_route(cx, Route::Capture)),
            ));
            children.push(item(
                IconName::CircleCheck,
                "证书",
                route.get() == Route::Certificate,
                Box::new(move || actions::go_route(cx, Route::Certificate)),
            ));
            children
        },
        collapsed.get(),
    )
    .child(view().flex_1())
    .child(item(
        IconName::Settings,
        "设置",
        cx.settings.get(),
        Box::new(move || cx.settings.set(true)),
    ))
    .child(
        button()
            .variant(ButtonVariant::Ghost)
            .size(ControlSize::Sm)
            .icon(if collapsed.get() {
                IconName::ChevronRight
            } else {
                IconName::ChevronLeft
            })
            .icon_only(collapsed.get())
            .accessibility_label(if collapsed.get() { "展开" } else { "收起" })
            .w_full()
            .on_press(move |_: &_| actions::toggle_sidebar(cx))
            .child(if collapsed.get() { "" } else { "收起" }),
    )
}

// ---- 状态栏 --------------------------------------------------------------
//
// 只留「需要人处理的信息」：装配告警（没有就一句正常）与事件丢弃。
// 中段告警用赭石/缃色（`caution_ink`），琥珀只做点与条。
//
// 错误三层里的第二层就在中段：轮询/写操作失败时它写的是 `code · message`，
// 常驻、跨页可见，不会因为抽屉打开或滚动被藏起来。

fn status_bar(cx: Ctx) -> impl IntoElement {
    view()
        .h(px(m::STATUS_H))
        .w_full()
        .flex_row()
        .items_center()
        .px(px(14.0))
        .border_t_1()
        .border_color(chrome::divider)
        .bg(chrome::layer_bg)
        .child(
            text(move || {
                if cx.route.get().is_env_group() {
                    let c = model::counts(&cx.envs.get());
                    format!("{} 环境 · {} 运行 · {} 停止", c.total, c.running, c.stopped)
                } else {
                    match cx.ca.get() {
                        Some(ca) if ca.trusted() => "CA 就绪 · 已信任".to_owned(),
                        Some(_) => "CA 就绪 · 未信任".to_owned(),
                        None => "CA 不可用".to_owned(),
                    }
                }
            })
            .text_size(px(chrome::TEXT_XS_PT))
            .font_family(chrome::FONT_SANS)
            .text_color(chrome::ink_muted),
        )
        .child(view().flex_1())
        .child(
            text(move || {
                if let Some(notice) = cx.feedback.get().active(cx.route.get()) {
                    return notice.line();
                }
                if cx.route.get() == Route::Certificate {
                    let trusted = cx.ca.get().is_some_and(|ca| ca.trusted());
                    if trusted {
                        "证书已导入当前用户 ROOT 存储"
                    } else {
                        "证书未导入：本机 HTTPS 会报不受信任"
                    }
                    .to_owned()
                } else {
                    model::attention_line(&cx.envs.get())
                }
            })
            .text_size(px(chrome::TEXT_XS_PT))
            .font_family(chrome::FONT_SANS)
            .text_color(move || {
                if cx.feedback.get().active(cx.route.get()).is_some() {
                    chrome::critical()
                } else if cx.route.get().is_env_group() {
                    chrome::caution_ink()
                } else if cx.ca.get().is_some_and(|ca| ca.trusted()) {
                    chrome::ink_muted()
                } else {
                    chrome::caution_ink()
                }
            }),
        )
        .child(view().flex_1())
        .child(
            text(move || {
                if cx.route.get().is_env_group() {
                    String::new()
                } else {
                    cx.ca
                        .get()
                        .map(|ca| fingerprint_short(&ca.fingerprint))
                        .unwrap_or_else(|| "—".to_owned())
                }
            })
            .text_size(px(chrome::TEXT_XS_PT))
            .font_family(chrome::FONT_MONO)
            .text_color(chrome::ink_muted),
        )
}

/// 指纹只显示前 8 个十六进制字符（`9A671086…`）：完整 64 字符塞进 28 高的状态条，
/// 谁也读不出来，页里那行才是完整值。引擎给的是**无分隔**的大写十六进制。
fn fingerprint_short(fingerprint: &str) -> String {
    let hex: String = fingerprint
        .chars()
        .filter(|c| c.is_ascii_hexdigit())
        .take(8)
        .collect();
    if hex.len() < 8 {
        return fingerprint.to_owned();
    }
    format!("{hex}…")
}
