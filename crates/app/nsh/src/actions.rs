//! 界面能做的写操作，以及**错误的三层落点**。
//!
//! 三层不是三种样式，而是三种**距离**：
//!
//! - **行内**（页面自己的提示位）：用户刚点的那一下失败了，条上写清哪一步、为什么；
//! - **状态条**（`Ctx::feedback` → `status_bar` 中段）：常驻、跨页可见，
//!   不会被抽屉或滚动藏起来；
//! - **轻提示**（`Ctx::toast`）：成功路径的确认，3.2 秒自己走，不占版面。
//!
//! 连接、读取、写入、页面错误各占一个通道。失败不再另弹 toast，成功也只清
//! 对应通道：轮询成功不能证明上一次写入成功。写操作一律「先算结论、再刷一次
//! 列表」：不依赖轮询的下一拍，点完立刻看到结果。

use std::future::Future;
use std::time::Duration;

use envboard_engine::Error;
use nsh_core::prelude::*;

use crate::feedback::{Channel, Feedback, Notice};
use crate::model::{
    self, Env, Health, Route,
    catalog::{
        CapabilitiesState, CapabilityDraft, CapabilityEditor, CapabilityItem, CapabilityKindsState,
        ProxiesState, ProxyDraft, ProxyEditor, RuleDraft, RuleEditor, RulesState,
    },
    form::{EnvDraft, EnvEditor},
};
use crate::prefs::{self, ThemeChoice};
use crate::service;

/// 界面共享的那几个信号。字段全是 `Copy` 的信号句柄，所以 `Ctx` 本身是 `Copy`，
/// 可以随点随传，不需要 `Rc<RefCell<..>>` 那一套。
#[derive(Clone, Copy)]
pub struct Ctx {
    /// 一级目的地（侧栏六项，见 `model::Route`）。取代旧 page×section 双信号。
    pub route: Signal<Route>,
    /// 侧栏收起为图标轨（`ui.json` 的 `sidebar_collapsed`，默认展开）。
    pub sidebar_collapsed: Signal<bool>,
    pub envs: Signal<Vec<Env>>,
    /// 正在启停的环境名：活儿在 worker 线程上跑，行尾按钮据此亮忙态并拒绝连点。
    pub busy_envs: Signal<Vec<String>>,
    /// 证书安装忙态：install_ca 的异步回执回来才摘掉（期间还要等系统警告框）。
    pub ca_busy: Signal<bool>,
    /// 四通道反馈：标题与完整错误信封存在各自槽里，不共用「有错」布尔值。
    pub feedback: Signal<Feedback>,
    pub toast: Signal<Option<String>>,
    pub selected: Signal<Option<String>>,
    pub drawer: Signal<bool>,
    /// 证书页的数据（`None` = 还没读到）。
    pub ca: Signal<Option<model::Ca>>,
    /// CA 读不到（没物化 / 探测失败）：页面显示「不可用」与「重试」，不排一张空表。
    pub ca_missing: Signal<bool>,
    /// 设置框开着没有。
    pub settings: Signal<bool>,
    /// 待确认的破坏性动作（`None` = 没有确认框）。
    pub confirm: Signal<Option<Confirm>>,
    /// 当前主题三档：标题栏的标签与设置框的三档共用这一个值（V-1）。
    pub theme: Signal<ThemeChoice>,
    /// 抓包子页正在看哪个环境（`None` = 在环境列表上）。
    pub capture_env: Signal<Option<String>>,
    /// 关窗后常驻托盘（`ui.json` 的 `close_to_tray`，默认开）。
    pub close_to_tray: Signal<bool>,
    /// 规则目录读取态；引用环境由页面结合 `envs` 现算。
    pub rules: Signal<RulesState>,
    /// 导入 / 编辑 / 查看规则模态；`None` 表示未打开。
    pub rule_editor: Signal<Option<RuleEditor>>,
    /// 上游代理目录读取态；引用随视图一起从门面读回。
    pub proxies: Signal<ProxiesState>,
    /// 新建 / 编辑代理模态；`None` 表示未打开。
    pub proxy_editor: Signal<Option<ProxyEditor>>,
    /// 新建 / 编辑环境模态；`None` 表示未打开。
    pub env_editor: Signal<Option<EnvEditor>>,
    /// 扩展能力实例目录读取态；引用随视图一起从门面读回。
    pub capabilities: Signal<CapabilitiesState>,
    /// 新建 / 编辑能力实例模态；`None` 表示未打开。
    pub capability_editor: Signal<Option<CapabilityEditor>>,
    /// 已注册 kind 清单（编辑器下拉依据；随目录同拍刷新）。
    pub capability_kinds: Signal<CapabilityKindsState>,
}

impl Ctx {
    /// 页面行内条与状态条共用同一选择规则；关闭时只清当前可见的那一条。
    /// 页面行内条与状态条共用的唯一出口：判据交给 `feedback.active(route)`，
    /// 页面不再传 `true/false` 猜自己在哪（单级路由后布尔已经不够用）。
    pub fn inline_notice(&self) -> Option<(Channel, Notice)> {
        self.feedback
            .get()
            .active_channel(self.route.get())
            .map(|(channel, notice)| (channel, notice.clone()))
    }

    pub fn dismiss_inline(&self) {
        let channel = self
            .feedback
            .get()
            .active_channel(self.route.get())
            .map(|(channel, _)| channel);
        if let Some(channel) = channel {
            self.feedback.update(|feedback| feedback.clear(channel));
        }
    }
}

/// 切路由的唯一入口：侧栏项、抽屉「抓包日志」、抓包页「返回」全走这里，
/// 不在各处手写 `route.set` 再补副作用。去抓包页时若还没选环境，
/// 缺省落在第一个环境（与旧顶栏抓包页签同一条规则）。
pub fn go_route(cx: Ctx, route: Route) {
    if route == Route::Capture && cx.capture_env.get().is_none() {
        cx.capture_env
            .set(cx.envs.get().first().map(|env| env.name.clone()));
    }
    cx.route.set(route);
}

/// 轻提示自动消失：每次显示都起一个定时器，到点只清掉**自己那次**写进去的值
/// （期间用户又触发一条提示，就不该被前一条的定时器抹掉）。
fn auto_dismiss(cx: Ctx, text: String) {
    spawn(async move {
        timer(Duration::from_millis(3200)).await;
        if cx.toast.get().as_deref() == Some(text.as_str()) {
            cx.toast.set(None);
        }
    });
}

pub fn succeed(cx: Ctx, text: impl Into<String>) {
    cx.feedback
        .update(|feedback| feedback.clear(Channel::Write));
    let text = text.into();
    cx.toast.set(Some(text.clone()));
    auto_dismiss(cx, text);
}

/// 写失败的唯一翻译入口。保留错误信封（含 `field`），只落状态条，不再弹 toast；
/// 回传通道断开属于这次写入没送达，不是宿主连接异常。
pub fn fail(cx: Ctx, error: Error) -> String {
    fail_in(cx, Channel::Write, "操作未生效", error)
}

/// 页面自己的读取失败，不与全局列表读取或写入共用错误槽。
pub fn fail_page(cx: Ctx, error: Error) -> String {
    fail_in(cx, Channel::Page, "页面读取失败", error)
}

fn fail_in(cx: Ctx, channel: Channel, title: &'static str, error: Error) -> String {
    cx.feedback
        .update(|feedback| feedback.set(channel, title, error));
    cx.feedback
        .get()
        .channel(channel)
        .map(|notice| notice.line())
        .unwrap_or_default()
}

/// 读一次列表。同步（管理器内存态），在本进程里就是一次借用，不阻塞引擎线程。
pub fn refresh(cx: Ctx) {
    match service::list() {
        Ok(views) => {
            cx.envs.set(views.into_iter().map(Env::from_view).collect());
            cx.feedback.update(|feedback| feedback.clear(Channel::Read));
        }
        Err(error) => {
            fail_in(cx, Channel::Read, "数据面读取失败", error);
        }
    }
}

fn clear_busy_env(cx: Ctx, name: &str) {
    cx.busy_envs.update(|busy| busy.retain(|n| n != name));
}

/// 行尾动作：在跑的停止、停着的启动、其余打开抽屉看原因（不在列表里解释故障）。
///
/// `service::stop` 返回的是 oneshot：外层是“回传通道是否还在”，内层才是门面的
/// 结果。两层都要落进错误槽，否则线程一挂，界面会静默地什么都不发生。
pub fn act(cx: Ctx, name: String, health: Health) {
    // 启停是真异步（活儿在普通线程上 `block_on`）：先记进忙态集合，行尾按钮
    // 据此亮忙态、连点（或第二只手）在这里被拒绝；任何一种回执都摘掉忙态。
    if matches!(health, Health::Running | Health::Stopped) {
        if cx.busy_envs.get().contains(&name) {
            return;
        }
        cx.busy_envs.update(|busy| busy.push(name.clone()));
    }
    match health {
        Health::Running => {
            let name2 = name.clone();
            spawn(async move {
                match service::stop(name).await {
                    Ok(Ok(_)) => {
                        refresh(cx);
                        succeed(cx, format!("{name2} 已停止"));
                    }
                    Ok(Err(error)) => {
                        fail(cx, error);
                    }
                    Err(_) => {
                        fail(cx, Error::internal_error("停止失败：回传通道已断开"));
                    }
                }
                clear_busy_env(cx, &name2);
            });
        }
        Health::Stopped => {
            let name2 = name.clone();
            spawn(async move {
                match service::start(name).await {
                    Ok(Ok(_)) => {
                        refresh(cx);
                        succeed(cx, format!("{name2} 已启动"));
                    }
                    Ok(Err(error)) => {
                        fail(cx, error);
                    }
                    Err(_) => {
                        fail(cx, Error::internal_error("启动失败：回传通道已断开"));
                    }
                }
                clear_busy_env(cx, &name2);
            });
        }
        _ => open_drawer(cx, name),
    }
}

pub fn open_drawer(cx: Ctx, name: String) {
    cx.selected.set(Some(name));
    cx.drawer.set(true);
}

pub fn remove(cx: Ctx, name: String) {
    match service::remove(&name) {
        Ok(()) => {
            cx.drawer.set(false);
            cx.selected.set(None);
            refresh(cx);
            succeed(cx, format!("{name} 已删除"));
        }
        Err(error) => {
            fail(cx, error);
        }
    }
}

pub fn reallocate_port(cx: Ctx, name: String) {
    match service::reallocate_port(&name) {
        Ok(_) => {
            refresh(cx);
            succeed(cx, "已换一个空闲端口");
        }
        Err(error) => {
            fail(cx, error);
        }
    }
}

/// 复制代理地址（"复制端口"沿用抽屉按钮的位置，但复制的是**可粘进终端**的一整行）。
/// NSH 没有单独的 `set_clipboard_text`；文字走 `ClipboardItem { text, html: None }`。
pub fn copy_proxy(cx: Ctx, command: String) {
    let mut item = ClipboardItem::default();
    item.text = command;
    // 0.7.2 的 set_clipboard_item 返回 Answer<ClipboardWrite>（must_use）：act(action) 已派发写入，
    // 回执只说系统是否接受；这里只提示"已复制"，不关心回执，显式丢弃。
    drop(set_clipboard_item(item));
    succeed(cx, "代理地址已复制");
}

/// 刷新按钮的失败也要落进错误槽：`refresh()` 自己会写，这里只补一个成功的轻提示。
pub fn refresh_now(cx: Ctx) {
    refresh(cx);
    if cx.feedback.get().channel(Channel::Read).is_none() {
        succeed(cx, "已刷新");
    }
}

/// 只说一下、不碰错误槽的提示（例如“主题切了但没写盘”这种不影响结果的边角）。
fn note(cx: Ctx, text: String) {
    cx.toast.set(Some(text.clone()));
    auto_dismiss(cx, text);
}

// ---- 主题 ------------------------------------------------------------------

/// 切主题：**先改外观再落盘**。外观是即时的（`set_color_scheme` 让整窗重解令牌），
/// 落盘失败只提示不回滚 —— 看着对了比记着对了重要，下次启动再按文件走。
pub fn set_theme(cx: Ctx, choice: ThemeChoice) {
    cx.theme.set(choice);
    set_color_scheme(choice.appearance());
    if let Some(path) = service::ui_prefs_file()
        && let Err(error) = prefs::set_theme(path, choice)
    {
        note(cx, format!("主题已切换，但没写进 ui.json：{error}"));
    }
}

/// 「关闭窗口时退出程序」开关（方案 §6.1 第 6 条）。写进 `ui.json` 的
/// `close_to_tray`，**立刻**生效：关窗处理当场读这个信号，不等重启。
pub fn set_close_to_tray(cx: Ctx, on: bool) {
    cx.close_to_tray.set(on);
    if let Some(path) = service::ui_prefs_file()
        && let Err(error) = prefs::set_close_to_tray(path, on)
    {
        note(cx, format!("开关已生效，但没写进 ui.json：{error}"));
    }
}

/// 侧栏展开/收起切换：立刻生效并写进 `ui.json` 的 `sidebar_collapsed`。
pub fn toggle_sidebar(cx: Ctx) {
    let collapsed = !cx.sidebar_collapsed.get();
    cx.sidebar_collapsed.set(collapsed);
    if let Some(path) = service::ui_prefs_file()
        && let Err(error) = prefs::set_sidebar_collapsed(path, collapsed)
    {
        note(cx, format!("侧栏已切换，但没写进 ui.json：{error}"));
    }
}

// ---- 证书页 ----------------------------------------------------------------

/// 读一屏证书数据。**放到工作线程**：`trust()` 是 Win32 证书存储探测，
/// 压在渲染线程上会让切到证书页的那一帧掉速。
///
/// 读失败与“没有 CA”都置 `ca_missing`，页面自己保留「不可用 + 重试」；
/// 真正读失败再进页面通道，证书页不会把这件事误报成写操作失败。
pub fn refresh_ca(cx: Ctx) {
    if !service::ca_available() {
        cx.ca.set(None);
        cx.ca_missing.set(true);
        cx.feedback.update(|feedback| feedback.clear(Channel::Page));
        return;
    }
    spawn(async move {
        match background(async { service::ca_snapshot() }).await {
            Ok(Ok(ca)) => {
                cx.ca_missing.set(false);
                cx.ca.set(Some(ca));
                cx.feedback.update(|feedback| feedback.clear(Channel::Page));
            }
            Ok(Err(error)) => {
                cx.ca.set(None);
                cx.ca_missing.set(true);
                fail_page(cx, error);
            }
            Err(_) => {
                cx.ca.set(None);
                cx.ca_missing.set(true);
                fail_page(cx, Error::internal_error("证书页读取失败：回传通道已断开"));
            }
        }
    });
}

/// 安装根证书（当前用户 ROOT 存储，免管理员、幂等）。
///
/// 写根存储会弹 Windows 的「安全警告」（框里带指纹，要求人点「是」）：
/// 那个框开着的时候这一次调用是**阻塞**的，页面上必须先把话说清楚，
/// 否则看上去就是“点了没反应”——M4 验收时正是这样被误判成按钮没接上。
pub fn install_ca(cx: Ctx) {
    if cx.ca_busy.get() {
        return;
    }
    cx.ca_busy.set(true);
    note(
        cx,
        "正在写入当前用户信任库；若弹出系统「安全警告」，请核对指纹后点「是」".to_owned(),
    );
    spawn(async move {
        match service::ca_install().await {
            Ok(Ok(())) => {
                refresh_ca(cx);
                succeed(cx, "根证书已安装到当前用户信任库");
            }
            Ok(Err(error)) => {
                fail(cx, error);
            }
            Err(_) => {
                fail(cx, Error::internal_error("安装失败：回传通道已断开"));
            }
        }
        cx.ca_busy.set(false);
    });
}

/// 导出 HAR：拉全量记录 + 拼 JSON + 写下载目录，几百 MB 级，全在普通线程上跑。
///
/// 任务挂**无主** owner：导出途中按「← 环境」返回时页面会被拆掉，
/// 挂在页面 owner 上的任务还没被首次轮询就没了（M4 卸载证书踩过同一个坑），
/// 而用户点下导出后期待的是“文件一定会出现”。只写信号、不建元素，挂出去是安全的。
pub fn export_har(cx: Ctx, name: String) {
    note(cx, format!("正在导出 {name} 的 HAR…"));
    Owner::detached().run(|| {
        spawn(async move {
            match service::export_har(name).await {
                Ok(Ok(export)) => {
                    let file = export
                        .path
                        .file_name()
                        .map(|name| name.to_string_lossy().into_owned())
                        .unwrap_or_else(|| export.path.display().to_string());
                    succeed(cx, format!("HAR 已导出：{file}（{} 条）", export.entries));
                }
                Ok(Err(error)) => {
                    fail(cx, error);
                }
                Err(_) => {
                    fail(cx, Error::internal_error("导出失败：回传通道已断开"));
                }
            }
        });
    });
}

/// 卸载根证书：**不直接做**，先弹确认（可逆，所以确认框不印“不可撤销”、
/// 确认键也不是胭脂）。
pub fn ask_uninstall_ca(cx: Ctx) {
    cx.confirm.set(Some(Confirm::uninstall_ca()));
}

fn uninstall_ca(cx: Ctx) {
    note(
        cx,
        "正在从信任库移除；若弹出系统确认，请点「是」".to_owned(),
    );
    // 卸载是从**确认框**里发起的，而 `run_confirm` 会先把 `confirm` 清空——确认框这个
    // owner 同一帧就被拆掉。`spawn` 的任务归“当前 owner”所有，于是它在被首次轮询之前
    // 就跟着框一起没了：现象是提示一直挂着、存储一动不动、连报错都不会有。
    // 所以这里把任务挂到**无主** owner 上，让它独立跑完（只写信号，不建元素）。
    Owner::detached().run(|| {
        spawn(async move {
            match service::ca_uninstall().await {
                Ok(Ok(result)) => {
                    refresh_ca(cx);
                    let head = if result.removed {
                        "已从当前用户信任库卸载根证书；被代理的 HTTPS 流量将报不受信任"
                    } else {
                        "当前用户信任库里没有这张证书，无需卸载"
                    };
                    let line = match result.warning {
                        Some(warning) => format!("{head}（{warning}）"),
                        None => head.to_owned(),
                    };
                    succeed(cx, line);
                }
                Ok(Err(error)) => {
                    fail(cx, error);
                }
                Err(_) => {
                    fail(cx, Error::internal_error("卸载失败：回传通道已断开"));
                }
            }
        })
    });
}

// ---- 规则目录 --------------------------------------------------------------

/// 任务只写信号、不建元素；从页面 owner 挂出去，关页 / 隐藏时也不能丢掉结果。
fn detached(work: impl Future<Output = ()> + 'static) {
    Owner::detached().run(|| spawn(work));
}

/// 进入规则子页与刷新共用。读失败保留旧目录，但在错误态明确拒绝把它当新数据展示。
pub fn refresh_rules(cx: Ctx) {
    cx.rules.set(RulesState::Loading);
    detached(async move {
        match service::rules_list().await {
            Ok(Ok(names)) => {
                cx.rules.set(RulesState::Ready(names));
                cx.feedback.update(|feedback| feedback.clear(Channel::Page));
            }
            Ok(Err(error)) => {
                cx.rules.set(RulesState::Failed(error.clone()));
                fail_page(cx, error);
            }
            Err(_) => {
                let error = Error::internal_error("规则目录读取失败：回传通道已断开");
                cx.rules.set(RulesState::Failed(error.clone()));
                fail_page(cx, error);
            }
        }
    });
}

/// 读取正文后再开模态，避免把「名称有了」误当成「正文读到了」。
pub fn open_rule(cx: Ctx, name: String, editing: bool) {
    if cx.rule_editor.get().is_some_and(|editor| editor.busy) {
        return;
    }
    cx.rule_editor.set(Some(RuleEditor::new(RuleDraft::view(
        name.clone(),
        String::new(),
    ))));
    cx.rule_editor.update(|editor| {
        if let Some(editor) = editor {
            editor.busy = true;
        }
    });
    detached(async move {
        let result = match service::rules_read(name.clone()).await {
            Ok(Ok(text)) => {
                let draft = if editing {
                    RuleDraft::edit(name.clone(), text)
                } else {
                    RuleDraft::view(name.clone(), text)
                };
                cx.rule_editor.set(Some(RuleEditor::new(draft)));
                cx.feedback.update(|feedback| feedback.clear(Channel::Page));
                return;
            }
            Ok(Err(error)) => error,
            Err(_) => Error::internal_error("规则正文读取失败：回传通道已断了"),
        };
        cx.rule_editor.set(None);
        fail_page(cx, result);
    });
}

pub fn import_rule(cx: Ctx) {
    if cx.rule_editor.get().is_some_and(|editor| editor.busy) {
        return;
    }
    cx.rule_editor
        .set(Some(RuleEditor::new(RuleDraft::import())));
}

/// 保存后必须回读账本的 rendered 正文：解析器会跳过非法行、合并重复项，
/// 用户输入的文本不等于最终生效的文本。提交期间按钮与关闭入口都禁用。
pub fn save_rule(cx: Ctx) {
    let Some(mut editor) = cx.rule_editor.get() else {
        return;
    };
    if editor.busy || editor.draft.view_only {
        return;
    }
    if let Err(message) = editor.draft.validate() {
        fail_page(cx, Error::invalid_config("rules.text", message));
        return;
    }
    editor.busy = true;
    cx.rule_editor.set(Some(editor.clone()));
    let draft = editor.draft.clone();
    detached(async move {
        let request = envboard_protocol::RulesImportReq {
            name: draft.name.trim().to_owned(),
            text: draft.text.clone(),
        };
        let result = match service::rules_import(request).await {
            Ok(Ok(result)) => result,
            Ok(Err(error)) => {
                finish_rule_failure(cx, error);
                return;
            }
            Err(_) => {
                finish_rule_failure(cx, Error::internal_error("规则保存失败：回传通道已断开"));
                return;
            }
        };
        // 保存可能已经落账，回读失败时不能假装正文同步成功；提示用户重读。
        let text = match service::rules_read(result.name.clone()).await {
            Ok(Ok(text)) => text,
            Ok(Err(error)) => {
                finish_rule_failure(cx, error);
                return;
            }
            Err(_) => {
                finish_rule_failure(
                    cx,
                    Error::internal_error("规则已保存，但正文回读失败：回传通道已断开"),
                );
                return;
            }
        };
        if cx
            .rule_editor
            .get()
            .is_none_or(|current| current.busy && current.draft.name == draft.name)
        {
            let mut normalized = draft.clone();
            normalized.normalized(result.name.clone(), text);
            cx.rule_editor.set(Some(RuleEditor::new(normalized)));
        }
        refresh(cx);
        refresh_rules(cx);
        succeed(
            cx,
            format!(
                "{} 已保存：{} 条，跳过 {} 行，冲突 {} 条",
                result.name, result.entries, result.skipped, result.conflicts
            ),
        );
    });
}

fn finish_rule_failure(cx: Ctx, error: Error) {
    cx.rule_editor.update(|editor| {
        if let Some(editor) = editor {
            editor.busy = false;
        }
    });
    fail_page(cx, error);
}

/// 脏关闭先确认；提交中不允许关闭，避免结果回来时模态已不存在。
pub fn close_rule(cx: Ctx) {
    let Some(editor) = cx.rule_editor.get() else {
        return;
    };
    if editor.busy {
        return;
    }
    if editor.draft.is_dirty() {
        cx.confirm.set(Some(Confirm::discard_rule()));
    } else {
        cx.rule_editor.set(None);
    }
}

pub fn ask_delete_rule(cx: Ctx, item: &model::catalog::RuleItem) {
    cx.confirm
        .set(Some(Confirm::delete_rule(&item.name, &item.references)));
}

fn delete_rule(cx: Ctx, name: String) {
    detached(async move {
        match service::rules_delete(name.clone()).await {
            Ok(Ok(())) => {
                refresh(cx);
                refresh_rules(cx);
                succeed(cx, format!("{name} 已删除"));
            }
            Ok(Err(error)) => {
                // 真契约是 conflict 且消息点名引用环境；不自动解绑、不伪造 rules_missing。
                refresh(cx);
                fail_page(cx, error);
            }
            Err(_) => {
                fail_page(cx, Error::internal_error("规则删除失败：回传通道已断开"));
            }
        }
    });
}

// ---- 上游代理目录 ----------------------------------------------------------
//
// 与规则目录同一套节奏：读目录 → 按名读视图 → 走 typed PUT 保存 → 删除由服务端
// 裁决引用保护。凭据只进不出：`ProxyDraft::from_view` 不回填用户名与密码，
// 成功提示只写名字，错误文本只带 `code · message`，草稿在保存成功后丢掉。

/// 进入代理子页与刷新共用。读失败保留旧目录，但在错误态明确拒绝把它当新数据展示。
pub fn refresh_proxies(cx: Ctx) {
    cx.proxies.set(ProxiesState::Loading);
    detached(async move {
        match service::proxy_list().await {
            Ok(Ok(views)) => {
                cx.proxies.set(ProxiesState::Ready(
                    views.iter().map(model::catalog::ProxyItem::from).collect(),
                ));
                cx.feedback.update(|feedback| feedback.clear(Channel::Page));
            }
            Ok(Err(error)) => {
                cx.proxies.set(ProxiesState::Failed(error.clone()));
                fail_page(cx, error);
            }
            Err(_) => {
                let error = Error::internal_error("代理目录读取失败：回传通道已断开");
                cx.proxies.set(ProxiesState::Failed(error.clone()));
                fail_page(cx, error);
            }
        }
    });
}

pub fn new_proxy(cx: Ctx) {
    if cx.proxy_editor.get().is_some_and(|editor| editor.busy) {
        return;
    }
    cx.proxy_editor
        .set(Some(ProxyEditor::new(ProxyDraft::new(), false, false)));
}

/// 编辑态先摆一个有名字的空草稿，再异步读视图：避免把「名称有了」误当成
/// 「详情读到了」。读回来的是 `ProxyView`——只有 `has_auth`，没有凭据本体。
pub fn open_proxy(cx: Ctx, name: String) {
    if cx.proxy_editor.get().is_some_and(|editor| editor.busy) {
        return;
    }
    let mut draft = ProxyDraft::new();
    draft.name = name.clone();
    let mut editor = ProxyEditor::new(draft, true, false);
    editor.busy = true;
    cx.proxy_editor.set(Some(editor));
    detached(async move {
        let result = match service::proxy_get(name.clone()).await {
            Ok(Ok(view)) => {
                let has_auth = view.has_auth;
                cx.proxy_editor.set(Some(ProxyEditor::new(
                    ProxyDraft::from_view(&view),
                    true,
                    has_auth,
                )));
                cx.feedback.update(|feedback| feedback.clear(Channel::Page));
                return;
            }
            Ok(Err(error)) => error,
            Err(_) => Error::internal_error("代理详情读取失败：回传通道已断开"),
        };
        cx.proxy_editor.set(None);
        fail_page(cx, result);
    });
}

/// 保存：先用草稿算出 typed PUT（校验失败只落页面通道），提交期间按钮与关闭入口
/// 都禁用；成功后**丢弃草稿**，凭据不留在这个进程的内存里。
pub fn save_proxy(cx: Ctx) {
    let Some(mut editor) = cx.proxy_editor.get() else {
        return;
    };
    if editor.busy {
        return;
    }
    let request = match editor.draft.to_put() {
        Ok(request) => request,
        Err(message) => {
            fail_page(cx, Error::invalid_config("proxy", message));
            return;
        }
    };
    let name = request.name.clone();
    editor.busy = true;
    cx.proxy_editor.set(Some(editor));
    detached(async move {
        let result = match service::proxy_put(request).await {
            Ok(Ok(_)) => Ok(name),
            Ok(Err(error)) => Err(error),
            Err(_) => Err(Error::internal_error("代理保存失败：回传通道已断开")),
        };
        match result {
            Ok(name) => {
                cx.proxy_editor.set(None);
                refresh_proxies(cx);
                succeed(cx, format!("代理 {name} 已保存"));
            }
            Err(error) => {
                cx.proxy_editor.update(|editor| {
                    if let Some(editor) = editor {
                        editor.busy = false;
                    }
                });
                fail_page(cx, error);
            }
        }
    });
}

/// 脏关闭先确认；提交中不允许关闭，避免结果回来时模态已不存在。
pub fn close_proxy(cx: Ctx) {
    let Some(editor) = cx.proxy_editor.get() else {
        return;
    };
    if editor.busy {
        return;
    }
    if editor.draft.is_dirty() {
        cx.confirm.set(Some(Confirm::discard_proxy()));
    } else {
        cx.proxy_editor.set(None);
    }
}

pub fn ask_delete_proxy(cx: Ctx, item: &model::catalog::ProxyItem) {
    cx.confirm
        .set(Some(Confirm::delete_proxy(&item.name, &item.references)));
}

fn delete_proxy(cx: Ctx, name: String) {
    detached(async move {
        match service::proxy_delete(name.clone()).await {
            Ok(Ok(())) => {
                refresh_proxies(cx);
                succeed(cx, format!("代理 {name} 已删除"));
            }
            Ok(Err(error)) => {
                // 真契约是 conflict 且消息点名引用环境；不自动解绑、不伪造 proxy_missing。
                refresh_proxies(cx);
                fail_page(cx, error);
            }
            Err(_) => {
                fail_page(cx, Error::internal_error("代理删除失败：回传通道已断开"));
            }
        }
    });
}

// ---- 扩展能力实例目录 ------------------------------------------------------
//
// 与代理目录同一套节奏：读目录 → 按名读视图 → 走 typed PUT 保存 → 删除由
// 服务端裁决引用保护。凭据只进不出：`CapabilityDraft::from_view` 不回填
// ak/sk，成功提示只写名字，错误文本只带 `code · message`，草稿在保存成功
// 后丢掉。kind 清单与目录同拍刷新（`refresh_capabilities` 一并拉两者）。

/// 进入能力实例页与刷新共用。读失败保留旧目录，但在错误态明确拒绝把它当新数据展示。
pub fn refresh_capabilities(cx: Ctx) {
    cx.capabilities.set(CapabilitiesState::Loading);
    cx.capability_kinds.set(CapabilityKindsState::Loading);
    detached(async move {
        let list_result = service::capability_instance_list().await;
        match list_result {
            Ok(Ok(views)) => {
                cx.capabilities.set(CapabilitiesState::Ready(
                    views.iter().map(CapabilityItem::from).collect(),
                ));
                cx.feedback.update(|feedback| feedback.clear(Channel::Page));
            }
            Ok(Err(error)) => {
                cx.capabilities
                    .set(CapabilitiesState::Failed(error.clone()));
                fail_page(cx, error);
            }
            Err(_) => {
                let error = Error::internal_error("能力实例目录读取失败：回传通道已断开");
                cx.capabilities
                    .set(CapabilitiesState::Failed(error.clone()));
                fail_page(cx, error);
            }
        }
        // kind 清单走同步快照（宿主进程内集合读）；失败只标该槽，不覆盖目录错误。
        match service::capability_kinds() {
            Ok(kinds) => cx.capability_kinds.set(CapabilityKindsState::Ready(kinds)),
            Err(error) => cx.capability_kinds.set(CapabilityKindsState::Failed(error)),
        }
    });
}

pub fn new_capability(cx: Ctx) {
    if cx.capability_editor.get().is_some_and(|editor| editor.busy) {
        return;
    }
    cx.capability_editor
        .set(Some(CapabilityEditor::new(CapabilityDraft::new())));
}

/// 编辑态先摆一个有名字的空草稿，再异步读视图：避免把「名称有了」误当成
/// 「详情读到了」。读回来的是 `CapabilityInstanceView`——只有 `has_secrets`
/// 布尔，没有凭据本体。
pub fn open_capability(cx: Ctx, name: String) {
    if cx.capability_editor.get().is_some_and(|editor| editor.busy) {
        return;
    }
    let mut draft = CapabilityDraft::new();
    draft.name = name.clone();
    let mut editor = CapabilityEditor::new(draft);
    editor.busy = true;
    cx.capability_editor.set(Some(editor));
    detached(async move {
        let result = match service::capability_instance_get(name.clone()).await {
            Ok(Ok(view)) => {
                cx.capability_editor
                    .set(Some(CapabilityEditor::new(CapabilityDraft::from_view(
                        &view,
                    ))));
                cx.feedback.update(|feedback| feedback.clear(Channel::Page));
                return;
            }
            Ok(Err(error)) => error,
            Err(_) => Error::internal_error("能力实例详情读取失败：回传通道已断开"),
        };
        cx.capability_editor.set(None);
        fail_page(cx, result);
    });
}

/// 保存：先用草稿算出 typed PUT（校验失败只落页面通道），提交期间按钮与关闭入口
/// 都禁用；成功后**丢弃草稿**，凭据不留在这个进程的内存里。
pub fn save_capability(cx: Ctx) {
    let Some(mut editor) = cx.capability_editor.get() else {
        return;
    };
    if editor.busy {
        return;
    }
    let request = match editor.draft.to_put() {
        Ok(request) => request,
        Err(message) => {
            fail_page(cx, Error::invalid_config("capability_instance", message));
            return;
        }
    };
    let name = request.name.clone();
    editor.busy = true;
    cx.capability_editor.set(Some(editor));
    detached(async move {
        let result = match service::capability_instance_put(request).await {
            Ok(Ok(_)) => Ok(name),
            Ok(Err(error)) => Err(error),
            Err(_) => Err(Error::internal_error("能力实例保存失败：回传通道已断开")),
        };
        match result {
            Ok(name) => {
                cx.capability_editor.set(None);
                refresh_capabilities(cx);
                succeed(cx, format!("能力实例 {name} 已保存"));
            }
            Err(error) => {
                cx.capability_editor.update(|editor| {
                    if let Some(editor) = editor {
                        editor.busy = false;
                    }
                });
                fail_page(cx, error);
            }
        }
    });
}

/// 脏关闭先确认；提交中不允许关闭，避免结果回来时模态已不存在。
pub fn close_capability(cx: Ctx) {
    let Some(editor) = cx.capability_editor.get() else {
        return;
    };
    if editor.busy {
        return;
    }
    if editor.draft.is_dirty() {
        cx.confirm.set(Some(Confirm::discard_capability()));
    } else {
        cx.capability_editor.set(None);
    }
}

pub fn ask_delete_capability(cx: Ctx, item: &CapabilityItem) {
    cx.confirm.set(Some(Confirm::delete_capability(
        &item.name,
        &item.references,
    )));
}

fn delete_capability(cx: Ctx, name: String) {
    detached(async move {
        match service::capability_instance_delete(name.clone()).await {
            Ok(Ok(())) => {
                refresh_capabilities(cx);
                succeed(cx, format!("能力实例 {name} 已删除"));
            }
            Ok(Err(error)) => {
                // 真契约是 conflict 且消息点名引用环境；不自动解绑。
                refresh_capabilities(cx);
                fail_page(cx, error);
            }
            Err(_) => {
                fail_page(
                    cx,
                    Error::internal_error("能力实例删除失败：回传通道已断开"),
                );
            }
        }
    });
}

// ---- 环境表单 --------------------------------------------------------------

pub fn new_env(cx: Ctx) {
    if cx.env_editor.get().is_some_and(|editor| editor.busy) {
        return;
    }
    cx.env_editor.set(Some(EnvEditor::new(EnvDraft::new())));
}

/// 编辑从typed `EnvView` 重建草稿（含 capabilities 回显）；读失败只报错，
/// 不拿列表里的展示模型猜字段。打开前顺手刷一次能力目录（与规则/代理
/// 下拉同一口径：目录可能还没读过）。
pub fn open_env_editor(cx: Ctx, name: String) {
    if cx.env_editor.get().is_some_and(|editor| editor.busy) {
        return;
    }
    refresh_capabilities(cx);
    cx.env_editor.set(Some(EnvEditor {
        draft: EnvDraft::new(),
        busy: true,
    }));
    let load_name = name.clone();
    detached(async move {
        match service::get(load_name.clone()).await {
            Ok(Ok(view)) => {
                let draft = EnvDraft::from_view(&view);
                cx.env_editor.set(Some(EnvEditor::new(draft)));
                cx.feedback.update(|feedback| feedback.clear(Channel::Page));
            }
            Ok(Err(error)) => {
                cx.env_editor.set(None);
                fail_page(cx, error);
            }
            Err(_) => {
                cx.env_editor.set(None);
                fail_page(
                    cx,
                    Error::internal_error("环境配置读取失败：回传通道已断开"),
                );
            }
        }
    });
}

pub fn save_env(cx: Ctx) {
    let Some(mut editor) = cx.env_editor.get() else {
        return;
    };
    if editor.busy {
        return;
    }
    let editing = editor.draft.is_editing();
    let name = editor.draft.name.clone();
    editor.busy = true;
    cx.env_editor.set(Some(editor.clone()));
    if editing {
        let patch = match editor.draft.to_patch() {
            Ok(patch) => patch,
            Err(message) => {
                finish_env_failure(cx, Error::invalid_config("environment.form", message));
                return;
            }
        };
        detached(async move {
            match service::update(name.clone(), patch).await {
                Ok(Ok(_)) => {
                    cx.env_editor.set(None);
                    refresh(cx);
                    refresh_rules(cx);
                    refresh_proxies(cx);
                    refresh_capabilities(cx);
                    succeed(cx, format!("环境 {name} 已更新"));
                }
                Ok(Err(error)) => finish_env_failure(cx, error),
                Err(_) => finish_env_failure(cx, Error::internal_error("保存失败：回传通道已断开")),
            }
        });
    } else {
        let create = match editor.draft.to_create() {
            Ok(create) => create,
            Err(message) => {
                finish_env_failure(cx, Error::invalid_config("environment.form", message));
                return;
            }
        };
        detached(async move {
            match service::create(&create) {
                Ok(view) => {
                    let name = view.name;
                    cx.env_editor.set(None);
                    refresh(cx);
                    refresh_capabilities(cx);
                    succeed(cx, format!("环境 {name} 已新建（停止态）"));
                }
                Err(error) => finish_env_failure(cx, error),
            }
        });
    }
}

fn finish_env_failure(cx: Ctx, error: Error) {
    cx.env_editor.update(|editor| {
        if let Some(editor) = editor {
            editor.busy = false;
        }
    });
    fail_page(cx, error);
}

pub fn close_env(cx: Ctx) {
    let Some(editor) = cx.env_editor.get() else {
        return;
    };
    if editor.busy {
        return;
    }
    if editor.draft.is_dirty() {
        cx.confirm.set(Some(Confirm::discard_env()));
    } else {
        cx.env_editor.set(None);
    }
}

// ---- 确认框 ----------------------------------------------------------------
//
// 破坏性动作**只有一处需要确认**：删除环境（不可逆）。其余“看着危险”的动作
// （停止、换个端口、卸载证书）都可逆，直接做、给一句轻提示就够了 —— 确认框一多，
// 人就闭眼点“确定”，真正该拦的那次也拦不住。

/// 要确认的动作。
#[derive(Clone, PartialEq, Debug)]
pub enum Ask {
    DeleteEnv(String),
    DiscardEnv,
    DeleteRule(String),
    DiscardRule,
    DeleteProxy(String),
    DiscardProxy,
    DeleteCapability(String),
    DiscardCapability,
    UninstallCa,
    ClearCapture(String),
}

/// 一屏确认框的内容。文案定在这里而不是页面里：同一件事只写一遍。
#[derive(Clone, PartialEq, Debug)]
pub struct Confirm {
    pub ask: Ask,
    pub title: String,
    pub note: String,
    pub body: String,
    /// 不可逆才印“此操作不可撤销”，并用胭脂确认键。
    pub irreversible: bool,
    pub confirm_label: String,
}

impl Confirm {
    pub fn delete_env(name: &str) -> Self {
        Self {
            ask: Ask::DeleteEnv(name.to_owned()),
            title: format!("删除环境 {name}？"),
            note: "不可撤销".to_owned(),
            // 文案对齐实现：`Manager::remove` 对「desired=running」或「还有活实例」的环境
            // 直接报 Conflict，**不会**代你停掉（停环境有账本副作用，不该由一次删除顺手做）。
            body: format!(
                "环境 {name} 的配置与规则绑定会一并从账本里移除。\
                 正在运行的环境不能直接删除：请先在抽屉里「停止」，再来删除。"
            ),
            irreversible: true,
            confirm_label: "删除".to_owned(),
        }
    }

    pub fn discard_env() -> Self {
        Self {
            ask: Ask::DiscardEnv,
            title: "放弃未保存的环境修改？".to_owned(),
            note: "不可撤销".to_owned(),
            body: "当前表单里的改动尚未写入账本，关闭后将无法找回。".to_owned(),
            irreversible: true,
            confirm_label: "放弃修改".to_owned(),
        }
    }

    pub fn delete_rule(name: &str, references: &[String]) -> Self {
        let impact = if references.is_empty() {
            "当前没有环境绑定它。".to_owned()
        } else {
            format!(
                "仍有环境绑定它：{}。请先解绑后再删除。",
                references.join("、")
            )
        };
        Self {
            ask: Ask::DeleteRule(name.to_owned()),
            title: format!("删除规则集 {name}？"),
            note: "不可撤销".to_owned(),
            body: format!("规则正文会从账本移除；{impact}"),
            irreversible: true,
            confirm_label: "删除".to_owned(),
        }
    }

    pub fn discard_rule() -> Self {
        Self {
            ask: Ask::DiscardRule,
            title: "放弃未保存的修改？".to_owned(),
            note: "不可撤销".to_owned(),
            body: "当前编辑器里的改动尚未写入账本，关闭后将无法找回。".to_owned(),
            irreversible: true,
            confirm_label: "放弃修改".to_owned(),
        }
    }

    pub fn delete_proxy(name: &str, references: &[String]) -> Self {
        let impact = if references.is_empty() {
            "当前没有环境引用它。".to_owned()
        } else {
            format!(
                "仍有环境引用它：{}。请先解绑后再删除，否则删除会被账本拒绝。",
                references.join("、")
            )
        };
        Self {
            ask: Ask::DeleteProxy(name.to_owned()),
            title: format!("删除上游代理 {name}？"),
            note: "不可撤销".to_owned(),
            body: format!("代理定义会从账本移除；{impact}"),
            irreversible: true,
            confirm_label: "删除".to_owned(),
        }
    }

    pub fn delete_capability(name: &str, references: &[String]) -> Self {
        let impact = if references.is_empty() {
            "当前没有环境引用它。".to_owned()
        } else {
            format!(
                "仍有环境引用它：{}。请先解绑后再删除，否则删除会被账本拒绝。",
                references.join("、")
            )
        };
        Self {
            ask: Ask::DeleteCapability(name.to_owned()),
            title: format!("删除能力实例 {name}？"),
            note: "不可撤销".to_owned(),
            body: format!("能力实例定义会从账本移除；{impact}"),
            irreversible: true,
            confirm_label: "删除".to_owned(),
        }
    }

    pub fn discard_capability() -> Self {
        Self {
            ask: Ask::DiscardCapability,
            title: "放弃未保存的修改？".to_owned(),
            note: "不可撤销".to_owned(),
            body: "当前能力实例编辑器里的改动尚未写入账本，关闭后将无法找回。".to_owned(),
            irreversible: true,
            confirm_label: "放弃修改".to_owned(),
        }
    }

    pub fn discard_proxy() -> Self {
        Self {
            ask: Ask::DiscardProxy,
            title: "放弃未保存的修改？".to_owned(),
            note: "不可撤销".to_owned(),
            body: "当前代理编辑器里的改动尚未写入账本，关闭后将无法找回。".to_owned(),
            irreversible: true,
            confirm_label: "放弃修改".to_owned(),
        }
    }

    pub fn uninstall_ca() -> Self {
        Self {
            ask: Ask::UninstallCa,
            title: "从当前用户信任库卸载根证书？".to_owned(),
            note: "可逆".to_owned(),
            body: "卸载后，本机经 envboard 代理的 HTTPS 流量会报证书不受信任；\
                   随时可以再点「安装证书」装回来。"
                .to_owned(),
            irreversible: false,
            confirm_label: "卸载".to_owned(),
        }
    }

    /// 清空抓包缓冲：记录只在这块内存里，清掉就真没了 —— 不可逆。
    pub fn clear_capture(name: &str, count: usize) -> Self {
        Self {
            ask: Ask::ClearCapture(name.to_owned()),
            title: format!("清空 {name} 的抓包记录？"),
            note: "不可撤销".to_owned(),
            body: format!(
                "当前缓存的 {count} 条记录会从内存里移除；正在进行的抓包会话不受影响，\
                 之后的新请求仍会记录。"
            ),
            irreversible: true,
            confirm_label: "清空".to_owned(),
        }
    }
}

/// 弹确认框（删除环境走这里，不直接调 `remove`）。
pub fn ask(cx: Ctx, confirm: Confirm) {
    cx.confirm.set(Some(confirm));
}

pub fn cancel_confirm(cx: Ctx) {
    cx.confirm.set(None);
}

/// 确认键：先关框再执行 —— 动作里可能又失败，错误条要落在干净的一屏上。
pub fn run_confirm(cx: Ctx) {
    let Some(confirm) = cx.confirm.get() else {
        return;
    };
    cx.confirm.set(None);
    match confirm.ask {
        Ask::DeleteEnv(name) => remove(cx, name),
        Ask::DiscardEnv => cx.env_editor.set(None),
        Ask::DeleteRule(name) => delete_rule(cx, name),
        Ask::DiscardRule => cx.rule_editor.set(None),
        Ask::DeleteProxy(name) => delete_proxy(cx, name),
        Ask::DiscardProxy => cx.proxy_editor.set(None),
        Ask::DeleteCapability(name) => delete_capability(cx, name),
        Ask::DiscardCapability => cx.capability_editor.set(None),
        Ask::UninstallCa => uninstall_ca(cx),
        // 清空之后本地的行由抓包页在下一拍发现代次变化时自己清掉：
        // 页面手里的行是页面自己的状态，`actions` 不越界去改它。
        Ask::ClearCapture(name) => match service::clear_capture(&name) {
            Ok(_) => succeed(cx, "抓包会话已清空"),
            Err(error) => {
                fail(cx, error);
            }
        },
    }
}
