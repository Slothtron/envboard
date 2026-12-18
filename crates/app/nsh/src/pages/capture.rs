//! 抓包子页（EB-DESIGN-004 v1.4 方案 C：迁、按折衷形态）。
//!
//! 五条边界不由页面自行发明，全部来自 ADR-8：
//!
//! 1. **列表用瘦行**（`capture_rows`）：35k 行整条记录带 body，等于把引擎缓冲再拷一份；
//! 2. **筛选在界面侧**：两列的表头就是两个筛选入口，点开才出现分段面板（列即筛选），
//!    计数与过滤共用 `model::capture` 的同一套判据；
//! 3. **正文纯文本**：不做语法高亮，只重排缩进；**64 KiB 以上只给原文**；
//! 4. **复制跟随当前视图**：美化态复制美化文本、原文态复制原文；
//! 5. **列表是活的**：100ms 一拍只看版本号（`service::capture_version`），变了才去读一段
//!    尾部窗口、按 `request_id` 去重合并；会话换了（实例重启）、代次换了（手动清空）
//!    就把本地行清掉重来。空闲时一拍不读 —— 读窗口是唯一会碰引擎缓冲的动作。
//!
//! 页面生命周期 = 一次进入：返回环境列表即卸载，再进来从空表重新读。

use std::sync::Arc;

use envboard_protocol::{CaptureRow, Record, RecordBody, RecordRequest, RecordResponse};
use nsh_core::prelude::*;
use nsh_longbridge::{BadgeVariant, ButtonVariant, IconName, Size, badge, button, textarea};

use envboard_ui::chrome::{self, FONT_MONO, FONT_SANS, TEXT_XS_PT};
use envboard_ui::layout as m;

use crate::actions::{self, Ctx};
use crate::model::Route;
use crate::model::body::{Body, CHUNK, Kind, take_prefix};
use crate::model::capture::{self as cap, Counts, ResFilter, StatusFilter};
use crate::model::detail::Detail;
use crate::service;

// 列宽归页面：换一张表就该换一组数。
const COL_ID: f32 = 56.0;
const COL_METHOD: f32 = 64.0;
const COL_STATUS: f32 = 64.0;
const COL_HOST: f32 = 190.0;
const COL_SIZE: f32 = 84.0;
const COL_TYPE: f32 = 96.0;

/// 一次读多少行。批小一点，缓冲锁的持有时间短、每拍的界面工作也分摊得开。
const PAGE: usize = 500;
/// 表最多挂多少行（首屏与合并上限同一处口径）。
///
/// 这是「显示窗口」而不是「缓冲副本」：引擎里可能留着 35k 行，界面只挂最新
/// `ROWS_LIMIT` 行；再往前的历史不属于当前视图，切到更早的记录要先缩窗口。
const ROWS_LIMIT: usize = 4000;

/// 抓包会话的元数据（工具栏那条 chip 的全部信息）。
#[derive(Clone, PartialEq, Debug, Default)]
struct Meta {
    session: u64,
    generation: u64,
    captured: u64,
    dropped: u64,
    /// 首拍是否已读到（决定空态说「正在读取」还是「还没有记录」）。
    loaded: bool,
    error: Option<String>,
}

/// 表头点开的那一列。
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Column {
    Status,
    Type,
}

/// 一屏详情：完整记录 + 两侧当前要显示的正文文本（美化或原文）。
///
/// 文本在**打开详情时算一次**、切视图时重算一次：它要喂给多行只读框，
/// 每帧现算 64 KiB 的解析 + 重排是白花的。
///
/// 还有两个状态位：
///
/// * `loading` —— 骨架态。点行后先用行里的头部信息把面板撑起来（方法/状态/时刻/地址），
///   页签与正文等详情回来再挂；大记录（要 clone headers 与正文）不再堵住点击这一帧；
/// * `request_rendered` / `response_rendered` —— 已经放进控件的字节数。正文按
///   [`CHUNK`] 一段一段放，超过的部分等「继续加载」；40–64 KiB 不整块压进一次布局。
#[derive(Clone, PartialEq, Debug)]
struct DetailView {
    detail: Detail,
    loading: bool,
    /// 两侧当前该显示的文字。`Arc<str>` 而不是 `String`（S4）：这份 `DetailView`
    /// 每读一次信号就克隆一份，`String` 会把整段正文复制一遍；`Arc<str>` 只是计数 +1。
    request_shown: Arc<str>,
    response_shown: Arc<str>,
    request_rendered: usize,
    response_rendered: usize,
    request_prettyable: bool,
    response_prettyable: bool,
    request_pretty: bool,
    response_pretty: bool,
}

impl DetailView {
    fn build(detail: Detail) -> Self {
        let request_prettyable = detail
            .request_body()
            .can_pretty(detail.request_content_type());
        let response_prettyable = detail
            .response_body()
            .can_pretty(detail.response_content_type());
        let mut view = DetailView {
            detail,
            loading: false,
            request_shown: Arc::from(""),
            response_shown: Arc::from(""),
            request_rendered: 0,
            response_rendered: 0,
            request_prettyable,
            response_prettyable,
            request_pretty: request_prettyable,
            response_pretty: response_prettyable,
        };
        view.refresh_texts();
        view
    }

    /// 骨架：只用列表那一行能拿到的字段。地址先不带查询串（行里没有 query），
    /// 详情回来会补上；页签计数与正文都还没有，所以 `loading`。
    fn skeleton(row: &envboard_protocol::CaptureRow) -> Self {
        DetailView {
            detail: Detail::skeleton(
                row.time,
                row.method.clone(),
                row.authority.clone(),
                row.scheme.clone(),
                row.path.clone(),
                row.status,
            ),
            loading: true,
            request_shown: Arc::from(""),
            response_shown: Arc::from(""),
            request_rendered: 0,
            response_rendered: 0,
            request_prettyable: false,
            response_prettyable: false,
            request_pretty: false,
            response_pretty: false,
        }
    }

    fn refresh_texts(&mut self) {
        self.request_shown = shown_text(
            self.detail.request_body(),
            self.detail.request_content_type(),
            self.request_pretty,
        );
        self.response_shown = shown_text(
            self.detail.response_body(),
            self.detail.response_content_type(),
            self.response_pretty,
        );
        // 换视图就是换了一段文本：分块从头数，别拿旧长度去切新串。
        self.request_rendered = self.request_shown.len().min(CHUNK);
        self.response_rendered = self.response_shown.len().min(CHUNK);
    }

    fn set_pretty(&mut self, request: bool, pretty: bool) {
        if request {
            self.request_pretty = pretty && self.request_prettyable;
        } else {
            self.response_pretty = pretty && self.response_prettyable;
        }
        self.refresh_texts();
    }

    /// 现在该放进控件的正文（前 `rendered` 字节，落在字符边界）。
    fn rendered(&self, request: bool) -> String {
        let (text, limit) = if request {
            (self.request_shown.as_ref(), self.request_rendered)
        } else {
            (self.response_shown.as_ref(), self.response_rendered)
        };
        take_prefix(text, limit).to_owned()
    }

    /// 还没放出去多少字节（0 = 这一侧已经全在控件里了）。
    fn remaining(&self, request: bool) -> usize {
        let (text, limit) = if request {
            (self.request_shown.as_ref(), self.request_rendered)
        } else {
            (self.response_shown.as_ref(), self.response_rendered)
        };
        text.len().saturating_sub(limit)
    }

    fn load_more(&mut self, request: bool) {
        let full = if request {
            self.request_shown.len()
        } else {
            self.response_shown.len()
        };
        let limit = if request {
            &mut self.request_rendered
        } else {
            &mut self.response_rendered
        };
        *limit = (*limit + CHUNK).min(full);
    }
}

/// 页面手上的全部信号（`Ctx` 是 `Copy`，`Memo` 也是，所以这整包也是 `Copy`）。
///
/// 所有权归属（治理批次 3）：`Cap` 是**抓包页私有的视图状态**，不是业务状态，
/// 因此不并入 `Ctx`，也不从 shell 的 overlay_host 去够它。详情浮层随抓包页一起
/// 挂载/卸载，页面离开时所有订阅与定时器一起消失 —— 这正是它该有的生命周期。
#[derive(Clone, Copy)]
struct Cap {
    ctx: Ctx,
    name: Signal<String>,
    rows: Signal<Vec<CaptureRow>>,
    meta: Signal<Meta>,
    counts: Memo<Counts>,
    indexes: Memo<Vec<usize>>,
    status: Signal<StatusFilter>,
    res: Signal<ResFilter>,
    panel: Signal<Option<Column>>,
    selected: Signal<Option<u64>>,
    detail: Signal<Option<DetailView>>,
    tab: Signal<usize>,
    /// 上一次读到的数据版本（`service::capture_version`）：轻拍只拿它与当前版本比对。
    seen: Signal<u64>,
    /// 下一次渲染把焦点落回启停按钮（`toggle_capture` 置位，`effect` 消费）。
    pending_focus: Signal<bool>,
}

// ---- 入口 ----------------------------------------------------------------

pub fn page(ctx: Ctx) -> impl IntoElement {
    let name = ctx.capture_env.get_untracked().unwrap_or_default();
    let synthetic = crate::harness_flag("NG_GOLDEN") || stress_rows() > 0;

    let rows = signal(Vec::<CaptureRow>::new());
    let meta = signal(Meta::default());
    let status = signal(StatusFilter::default());
    let res = signal(ResFilter::default());
    let panel = signal(None::<Column>);
    let selected = signal(None::<u64>);
    let detail = signal(None::<DetailView>);
    let tab = signal(0usize);

    let cap_info = Cap {
        ctx,
        name: signal(name.clone()),
        rows,
        meta,
        counts: computed(move || rows.with(|rows| cap::counts(rows))),
        indexes: computed(move || {
            rows.with(|rows| cap::filtered_indexes(rows, status.get(), res.get()))
        }),
        status,
        res,
        panel,
        selected,
        detail,
        tab,
        seen: signal(0u64),
        pending_focus: signal(false),
    };

    // 启停按钮互斥显示（常驻 + 按状态隐藏），切换成功后把焦点落回现在可见的
    // 那个：`effect` 在绑定更新之后跑，此时新按钮已经挂载、就在原来的位置上，
    // 键盘用户连按 Enter 不会丢焦点。
    effect(move || {
        if !cap_info.pending_focus.get() {
            return;
        }
        let is_running = env_of(cap_info).map(|env| env.capture).unwrap_or(false);
        untracked(|| {
            cap_info.pending_focus.set(false);
            if is_running {
                cap_info.ctx.capture_stop_ref.focus();
            } else {
                cap_info.ctx.capture_start_ref.focus();
            }
        });
    });

    // 抓包详情的 Esc 关闭：与抽屉同一口径（`pass_through` 把 Esc 继续交给原生
    // 模态 dialog，模态打开时这里让路）。详情从列表行 Enter 打开时焦点留在
    // 行上，关闭后也不丢触发回退点。
    on_key_with(
        "escape",
        KeyOptions {
            pass_through: true,
            ..Default::default()
        },
        move |_| {
            if cap_info.detail.get().is_some() && !cap_info.ctx.any_modal_open() {
                cap_info.selected.set(None);
                cap_info.detail.set(None);
            }
        },
    );

    if synthetic {
        // golden / 压力口径：不启宿主、不碰真状态目录，行来自 `fixture_rows`。
        let count = if stress_rows() > 0 { stress_rows() } else { 12 };
        let mut fixture = cap::fixture_rows(count);
        if crate::harness_flag("NG_CAPTURE_DETAIL") && !fixture.is_empty() {
            // 详情基线：首行换成样本记录，抽屉里的方法与状态、地址、体积
            // 都和列表那一行对得上（不启宿主也能拍）。
            fixture[0] = fixture_detail_row();
            selected.set(Some(1));
            // `NG_CAPTURE_SKELETON`：停在骨架态，用来目验/拍「正在读取」那一帧。
            if crate::harness_flag("NG_CAPTURE_SKELETON") {
                detail.set(Some(DetailView::skeleton(&fixture_detail_row())));
            } else {
                detail.set(Some(DetailView::build(fixture_detail())));
            }
        }
        rows.set(fixture);
        // 拍摄口径：`NG_CAPTURE_TAB=response` 起手切到响应页签（大正文样本在响应侧）。
        if crate::harness_var("NG_CAPTURE_TAB").as_deref() == Some("response") {
            tab.set(1);
        }
        // `NG_CAPTURE_CHUNK=n`：先把「继续加载」按 n 次（与按钮同一条路径），
        // 好拍出分块之后的帧；按钮的鼠标命中由真机会话那一轮点验。
        let chunks: usize = crate::harness_var("NG_CAPTURE_CHUNK")
            .and_then(|value| value.parse().ok())
            .unwrap_or(0);
        if chunks > 0 {
            detail.update(|slot| {
                if let Some(view) = slot.as_mut() {
                    for _ in 0..chunks {
                        view.load_more(false);
                    }
                }
            });
        }
        // 拍摄口径：`NG_CAPTURE_PANEL=status|type` 起手就把列筛选面板摊开，
        // 免得拍图时还要点一下表头。
        match crate::harness_var("NG_CAPTURE_PANEL").as_deref() {
            Some("status") => panel.set(Some(Column::Status)),
            Some("type") => panel.set(Some(Column::Type)),
            _ => {}
        }
        meta.set(Meta {
            session: 1,
            generation: 1,
            captured: count as u64,
            dropped: 0,
            loaded: true,
            error: None,
        });
    }

    // 根容器与内容窗格走统一骨架；抓包详情是绝对定位浮层，所以内容窗格要 `relative`。
    super::frame::page_frame_relative(
        vec![
            // B1：抓包循环也挂在受可见性门控的子树里（非 fixture 口径才挂）。
            // 隐藏即卸载 → `spawn` 取消 → 定时器被取回，隐藏态零唤醒。
            when(
                move || !synthetic && crate::live::visible(),
                move || capture_sync(cap_info),
            )
            .into_element(),
            toolbar(cap_info).into_element(),
            when(
                move || cap_info.meta.get().error.is_some(),
                move || {
                    chrome::error_bar(
                        "抓包数据读取失败",
                        cap_info.meta.get().error.unwrap_or_default(),
                        move || cap_info.meta.update(|meta| meta.error = None),
                    )
                },
            )
            .into_element(),
        ],
        vec![
            list(cap_info).into_element(),
            when(
                move || cap_info.detail.get().is_some(),
                move || detail_panel(cap_info),
            )
            .into_element(),
        ],
    )
}

/// 抓包的「活体」循环（B1，EB-DESIGN-006 §6.1）。
///
/// 只在 `live::visible()` 为真时挂载。挂载即拉一次（唤出第一帧就有内容），
/// 之后 80ms 兜底一拍、只看版本号：没变就什么都不做，变了才读一段尾部窗口。
/// 卸载时 owner 结束、`spawn` 取消、定时器被 `TimerKey` 取回 —— 不需要「停」的代码。
fn capture_sync(cap: Cap) -> impl IntoElement {
    pull(cap);
    spawn(async move {
        loop {
            timer(std::time::Duration::from_millis(
                crate::live::CAPTURE_FALLBACK_MS,
            ))
            .await;
            if due(cap) {
                pull(cap);
            }
        }
    });
    view().absolute().w(px(0.0)).h(px(0.0))
}

// ---- 数据：尾部窗口合并 ---------------------------------------------------

/// 拉一拍：尾部窗口并入本地表；会话/代次变了就清表重来。
///
/// 为什么不再用游标：记录是**请求跑完**才入队的，入队顺序 ≠ request_id 顺序。
/// 「游标 = 表里最大 id」会让先完成的大 id 把游标顶高，后完成的小 id 永远读不到
/// （真机四并发只显示了一条）。尾窗口每拍都覆盖最新的一段，读侧按 id 归并去重，
/// 顺序由 id 决定而不由完成时刻决定。
fn pull(cap: Cap) {
    let name = cap.name.get_untracked();
    if name.is_empty() {
        return;
    }
    // 先记版本、再读窗口：读的当口又落了新行，下一拍还会再读一次。
    // 反过来（读完再记版本）会把读窗口期间到达的记录吞掉——那是最难查的一类漏行。
    if let Ok(version) = service::capture_version(&name) {
        cap.seen.set(version);
    }
    // 首屏（表还空）一次要够 `ROWS_LIMIT`，之后每拍只要增量那一小段。
    let limit = cap
        .rows
        .with_untracked(|rows| if rows.is_empty() { ROWS_LIMIT } else { PAGE });
    // 这一拍把窗口读满了：说明两拍之间完成的行可能多于窗口，立即用大窗口补读一次
    // （只在满窗时补，常态仍是一拍一次）。
    if pull_once(cap, &name, limit) && limit < ROWS_LIMIT {
        pull_once(cap, &name, ROWS_LIMIT);
    }
}

/// 这一拍该不该读窗口：只看「版本号变没变」。
///
/// 版本号是 manager 的进程内计数（引擎每入队一条记录、清空、开关各自增一次），
/// 一次原子读 + 一次哈希表查，空闲时这条路径不碰引擎缓冲、不发 IPC。
/// 宿主没起来时读版本会失败：不读窗口，等宿主回来（首拍已经报过错了）。
fn due(cap: Cap) -> bool {
    let name = cap.name.get_untracked();
    if name.is_empty() {
        return false;
    }
    match service::capture_version(&name) {
        Ok(version) => version != cap.seen.get_untracked(),
        Err(_) => false,
    }
}

/// 读一次并把这一窗口并进表。返回值 = 是否读满窗口（满窗意味着可能有行在两拍之间漏过）。
fn pull_once(cap: Cap, name: &str, limit: usize) -> bool {
    match service::capture_rows(name, limit) {
        Ok(Some(batch)) => {
            let session_changed = cap.meta.with_untracked(|meta| {
                meta.session != batch.session.id || meta.generation != batch.session.generation
            });
            if session_changed {
                cap.rows.update(|rows| rows.clear());
                // 会话换代（清空 / 换成另一个环境 / 实例重启）：抽屉里那条已经不在缓冲里了，
                // 一起收掉——否则表格空了、抽屉还挂着一条点不出详情的记录（真机缺陷 ③ 的一半）。
                if cap.selected.get_untracked().is_some() {
                    cap.selected.set(None);
                    cap.detail.set(None);
                }
            }
            cap.meta.update(|meta| {
                meta.session = batch.session.id;
                meta.generation = batch.session.generation;
                meta.captured = batch.captured;
                meta.dropped = batch.dropped;
                meta.loaded = true;
                meta.error = None;
            });
            let saturated = batch.rows.len() >= limit;
            // 缓冲按字节淘汰：比 `oldest` 老的行已经不在引擎里了，本地也不该留着。
            cap.rows.update(|rows| {
                crate::model::capture::merge_rows(rows, batch.rows, batch.oldest, ROWS_LIMIT);
            });
            saturated
        }
        Ok(None) => {
            // 没有会话（停止抓包后 / 环境没在跑）：引擎那边缓冲已经没了，本地行与抽屉
            // 也要跟着下台，别留一张表指着取不到的记录。
            if !cap.rows.with_untracked(|rows| rows.is_empty()) {
                cap.rows.update(|rows| rows.clear());
            }
            if cap.selected.get_untracked().is_some() {
                cap.selected.set(None);
                cap.detail.set(None);
            }
            cap.meta.update(|meta| {
                meta.loaded = true;
                meta.error = None;
            });
            false
        }
        Err(error) => {
            let line = format!("{} · {}", error.code.as_str(), error.message);
            cap.meta.update(|meta| meta.error = Some(line));
            false
        }
    }
}

// ---- 工具条 --------------------------------------------------------------

fn env_of(cap: Cap) -> Option<crate::model::Env> {
    let name = cap.name.get();
    cap.ctx.envs.get().into_iter().find(|env| env.name == name)
}

fn toolbar(cap: Cap) -> impl IntoElement {
    let listen = move || env_of(cap).map(|env| env.listen).unwrap_or_default();
    let running = move || env_of(cap).map(|env| env.capture).unwrap_or(false);
    // 工具条透明地坐在页面灰上，层级交给下方卡片窗格（与环境页同一语言）。
    view()
        .h(px(m::BAR_H))
        .w_full()
        .px(px(16.0))
        .flex_row()
        .items_center()
        .child(
            button()
                .variant(ButtonVariant::Ghost)
                .size(Size::Sm)
                .icon(IconName::ChevronLeft)
                .on_press(move |_: &_| actions::go_route(cap.ctx, Route::Instances))
                .child("环境"),
        )
        .child(chrome::spacer(10.0))
        .child(
            text(move || cap.name.get())
                .text_size(px(chrome::TEXT_SM_PT))
                .font_family(FONT_SANS)
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(chrome::ink()),
        )
        .child(chrome::spacer(8.0))
        .child(
            text(listen)
                .text_size(px(TEXT_XS_PT))
                .font_family(FONT_MONO)
                .text_color(chrome::ink_muted()),
        )
        .child(chrome::spacer(12.0))
        // 会话 chip：会话号 · 已捕获 · 丢弃。数字全部来自数据面，不在这里自己数。
        .child(
            view()
                .h(px(24.0))
                .px(px(8.0))
                .flex_row()
                .items_center()
                .rounded(px(12.0))
                .border_1()
                .border_color(chrome::divider)
                .child(
                    text(move || {
                        let meta = cap.meta.get();
                        format!(
                            "会话 {} · 已捕获 {} · 溢出丢弃 {}",
                            meta.session,
                            thousands(meta.captured),
                            thousands(meta.dropped)
                        )
                    })
                    .text_size(px(TEXT_XS_PT))
                    .font_family(FONT_MONO)
                    .text_color(chrome::ink_muted()),
                ),
        )
        .child(view().flex_1())
        // 启停两个按钮都常驻、按状态隐藏（而不是换实例）：引用始终挂在已挂载
        // 的按钮上，切换后 `pending_focus` 能把焦点落回同一位置（键盘连按不丢焦点）。
        .child(
            button()
                .variant(ButtonVariant::Default)
                .size(Size::Sm)
                .element_ref(&cap.ctx.capture_start_ref)
                .style_when(running, |s| s.hidden())
                .on_press(move |_: &_| toggle_capture(cap, false))
                .child("开启抓包"),
        )
        .child(
            button()
                .variant(ButtonVariant::Outline)
                .size(Size::Sm)
                .element_ref(&cap.ctx.capture_stop_ref)
                .style_when(move || !running(), |s| s.hidden())
                .on_press(move |_: &_| toggle_capture(cap, true))
                .child("停止抓包"),
        )
        .child(
            button()
                .variant(ButtonVariant::Ghost)
                .size(Size::Sm)
                .icon(IconName::Trash2)
                .on_press(move |_: &_| ask_clear(cap))
                .child("清空"),
        )
        // 导出对齐桌面工具条：只出 HAR（JSONL 是后端能力，页面不摆两个按钮）。
        .child(
            button()
                .variant(ButtonVariant::Ghost)
                .size(Size::Sm)
                .icon(IconName::Download)
                .on_press(move |_: &_| actions::export_har(cap.ctx, cap.name.get_untracked()))
                .child("导出 HAR"),
        )
}

fn toggle_capture(cap: Cap, running: bool) {
    let name = cap.name.get_untracked();
    if running {
        match service::stop_debug() {
            Ok(_) => {
                actions::refresh(cap.ctx);
                // 文案对齐实现：`Manager::stop_debug` 会顺手 `clear_capture`（缓冲一起清掉、
                // 代次 +1），所以停完之后表格本来就是空的 —— 原文写「记录保留」是错的。
                actions::succeed(cap.ctx, "已停止抓包，记录已清空");
                cap.pending_focus.set(true);
            }
            Err(error) => {
                actions::fail(cap.ctx, error);
            }
        }
        return;
    }
    match service::start_debug(&name) {
        Ok(_) => {
            actions::refresh(cap.ctx);
            actions::succeed(cap.ctx, format!("已在 {name} 开启抓包"));
            cap.pending_focus.set(true);
            pull(cap);
        }
        Err(error) => {
            actions::fail(cap.ctx, error);
        }
    }
}

/// 清空不可逆（记录只在这块缓冲里），走应用内确认框；
/// 确认后由 `actions` 调数据面，页面靠轮询发现的代次变化清掉本地行。
fn ask_clear(cap: Cap) {
    let name = cap.name.get_untracked();
    let count = cap.rows.with(|rows| rows.len());
    cap.ctx
        .confirm
        .set(Some(actions::Confirm::clear_capture(&name, count)));
}

// ---- 表头（列即筛选） ----------------------------------------------------

fn table_head(cap: Cap) -> impl IntoElement {
    view()
        .h(px(m::HEAD_H))
        .w_full()
        .flex_row()
        .items_center()
        .bg(chrome::page_bg())
        .border_b_1()
        .border_color(chrome::divider)
        .child(head_cell("#", COL_ID))
        .child(head_cell("方法", COL_METHOD))
        .child(head_button(cap, Column::Status, COL_STATUS))
        .child(head_cell("域名", COL_HOST))
        .child(head_cell_grow("路径"))
        .child(head_cell("大小", COL_SIZE))
        .child(head_button(cap, Column::Type, COL_TYPE))
}

fn head_cell(label: &'static str, width: f32) -> impl IntoElement {
    view()
        .w(px(width))
        .h_full()
        .flex_row()
        .items_center()
        .pl(px(12.0))
        .child(
            text(label)
                .text_size(px(TEXT_XS_PT))
                .font_family(FONT_SANS)
                .text_color(chrome::ink_muted()),
        )
}

fn head_cell_grow(label: &'static str) -> impl IntoElement {
    view()
        .flex_1()
        .h_full()
        .flex_row()
        .items_center()
        .pl(px(12.0))
        .child(
            text(label)
                .text_size(px(TEXT_XS_PT))
                .font_family(FONT_SANS)
                .text_color(chrome::ink_muted()),
        )
}

/// 可点的表头：一行两件事——「这一列叫什么」与「现在按它筛什么」。
fn head_button(cap: Cap, column: Column, _width: f32) -> impl IntoElement {
    let label = move || match column {
        Column::Status => {
            let filter = cap.status.get();
            if filter == StatusFilter::All {
                "状态 ▾".to_owned()
            } else {
                format!("状态 · {} ▾", filter.label())
            }
        }
        Column::Type => {
            let filter = cap.res.get();
            if filter == ResFilter::All {
                "类型 ▾".to_owned()
            } else {
                format!("{} ▾", filter.label())
            }
        }
    };
    let _active = move || match column {
        Column::Status => cap.status.get() != StatusFilter::All,
        Column::Type => cap.res.get() != ResFilter::All,
    };
    let open = move || cap.panel.get() == Some(column);
    // 开合态是按压态不是选中态：button(selected) 承载开/合的视觉状态
    // 与读屏播报，press 逻辑不变（toggle panel 信号）。
    button()
        .variant(ButtonVariant::Ghost)
        .size(Size::Sm)
        .selected(open)
        .on_press(move |_: &_| {
            if cap.panel.get() == Some(column) {
                cap.panel.set(None);
            } else {
                cap.panel.set(Some(column));
            }
        })
        .child(text(label).truncate())
}

/// 点开表头后出现在表头与列表之间的分段面板（列即筛选的「面板」那一半）。
fn panel_bar(cap: Cap) -> impl IntoElement {
    view()
        .h(px(40.0))
        .w_full()
        .px(px(16.0))
        .flex_row()
        .items_center()
        .border_b_1()
        .border_color(chrome::divider)
        .bg(chrome::page_bg())
        .overflow_hidden()
        .child(when(
            move || cap.panel.get() == Some(Column::Status),
            move || status_segments(cap),
        ))
        .child(when(
            move || cap.panel.get() == Some(Column::Type),
            move || type_segments(cap),
        ))
}

fn status_segments(cap: Cap) -> impl IntoElement {
    let mut group = nsh_longbridge::toggle_group()
        .value(move || Some(vec![cap.status.get().label().into()]))
        .on_change(move |values: &Vec<SharedString>| {
            if let Some(first) = values.first()
                && let Some(filter) = StatusFilter::ALL
                    .into_iter()
                    .find(|f| f.label() == first.as_str())
            {
                cap.status.set(filter);
                cap.panel.set(None);
            }
        });
    for filter in StatusFilter::ALL {
        group = group.child(
            nsh_longbridge::toggle_group_item()
                .value(filter.label())
                .child(format!(
                    "{} {}",
                    filter.label(),
                    cap.counts.with(|counts| counts.status(filter))
                )),
        );
    }
    group
}

fn type_segments(cap: Cap) -> impl IntoElement {
    let mut group = nsh_longbridge::toggle_group()
        .value(move || Some(vec![cap.res.get().label().into()]))
        .on_change(move |values: &Vec<SharedString>| {
            if let Some(first) = values.first()
                && let Some(filter) = ResFilter::ALL
                    .into_iter()
                    .find(|f| f.label() == first.as_str())
            {
                cap.res.set(filter);
                cap.panel.set(None);
            }
        });
    for filter in ResFilter::ALL {
        group = group.child(
            nsh_longbridge::toggle_group_item()
                .value(filter.label())
                .child(format!(
                    "{} {}",
                    filter.label(),
                    cap.counts.with(|counts| counts.res(filter))
                )),
        );
    }
    // 九片在窄窗里放不下：横向滚动，不折行撑高（表头高度在任何窗宽下都一样）。
    scroll()
        .horizontal()
        .scrollbar(false)
        .flex_1()
        .h_full()
        .child(group)
}

// ---- 列表 ----------------------------------------------------------------

fn list(cap: Cap) -> impl IntoElement {
    view()
        .flex_col()
        .flex_1()
        .w_full()
        .h_full()
        .child(table_head(cap))
        .child(when(
            move || cap.panel.get().is_some(),
            move || panel_bar(cap),
        ))
        .child(
            nsh_core::element::list(
                move || cap.indexes.with(|indexes| indexes.len()),
                move |at| row_at(at, cap),
            )
            .scrollbar(false)
            .estimated_item_size(px(m::ROW_H))
            .empty(empty_state(cap))
            .flex_1()
            .w_full(),
        )
}

fn empty_state(cap: Cap) -> impl IntoElement {
    view()
        .w_full()
        .h(px(140.0))
        .flex_col()
        .items_center()
        .justify_center()
        .child(
            text(move || {
                let meta = cap.meta.get();
                if cap.rows.with(|rows| !rows.is_empty()) {
                    // 有行但筛完是空：说清楚是筛选的事。
                    let status = cap.status.get();
                    let res = cap.res.get();
                    if status != StatusFilter::All && res != ResFilter::All {
                        format!(
                            "同时按「{}」和「{}」筛选后没有记录",
                            status.label(),
                            res.label()
                        )
                    } else if status != StatusFilter::All {
                        format!("「{}」下没有记录", status.label())
                    } else {
                        format!("「{}」下没有记录", res.label())
                    }
                } else if meta.error.is_some() {
                    "读不到抓包记录 —— 原因在上方错误条里。".to_owned()
                } else if !meta.loaded {
                    "正在读取抓包记录…".to_owned()
                } else {
                    "还没有记录：让请求走这个环境的代理地址，就会出现在这里。".to_owned()
                }
            })
            .text_size(px(TEXT_XS_PT))
            .font_family(FONT_SANS)
            .text_color(chrome::ink_muted()),
        )
        .child(chrome::vspacer(8.0))
        .child(when(
            move || {
                cap.rows.with(|rows| !rows.is_empty())
                    && (cap.status.get() != StatusFilter::All || cap.res.get() != ResFilter::All)
            },
            move || {
                button()
                    .variant(ButtonVariant::Ghost)
                    .size(Size::Sm)
                    .on_press(move |_: &_| {
                        cap.status.set(StatusFilter::All);
                        cap.res.set(ResFilter::All);
                    })
                    .child("清除筛选")
            },
        ))
}

fn row_at(at: Position, cap: Cap) -> impl IntoElement {
    let row = move || {
        cap.indexes.with(|indexes| {
            indexes
                .get(at.index())
                .and_then(|row_index| cap.rows.with(|rows| rows.get(*row_index).cloned()))
        })
    };
    let id = move || row().map(|row| row.request_id).unwrap_or(0);
    let cells = vec![
        quiet_mono(move || id().to_string(), COL_ID).into_element(),
        mono_cell(
            move || {
                row()
                    .map(|row| cap::method_text(&row).to_owned())
                    .unwrap_or_default()
            },
            COL_METHOD,
        )
        .into_element(),
        status_cell(at, cap, COL_STATUS).into_element(),
        quiet_mono(
            move || row().map(|row| row.authority).unwrap_or_default(),
            COL_HOST,
        )
        .into_element(),
        path_cell(at, cap).into_element(),
        quiet_mono(
            move || row().map(|row| cap::size_text(&row)).unwrap_or_default(),
            COL_SIZE,
        )
        .into_element(),
        quiet_mono(
            move || {
                row()
                    .map(|row| cap::resource_of(&row).label().to_owned())
                    .unwrap_or_default()
            },
            COL_TYPE,
        )
        .into_element(),
    ];
    let is_selected = move || cap.selected.get() == Some(id());
    let at_index = at.index();
    let open = move || {
        let id = cap.indexes.with(|indexes| {
            indexes
                .get(at_index)
                .and_then(|row_index| {
                    cap.rows
                        .with(|rows| rows.get(*row_index).map(|row| row.request_id))
                })
                .unwrap_or(0)
        });
        open_detail(cap, id);
    };
    view()
        .w_full()
        .h(px(m::ROW_H))
        .flex_row()
        .items_center()
        .border_b_1()
        .border_color(chrome::divider())
        .border_color(move || {
            if is_selected() {
                chrome::brand_ink()
            } else {
                chrome::divider()
            }
        })
        .on_press(move |event: &nsh_core::element::PressEvent| {
            let _ = event;
            open();
        })
        .children(cells)
}

fn mono_cell(label: impl IntoReactive<SharedString> + 'static, width: f32) -> impl IntoElement {
    chrome::cell_with(label, width, true, chrome::ink_muted)
}

fn quiet_mono(label: impl IntoReactive<SharedString> + 'static, width: f32) -> impl IntoElement {
    chrome::cell_with(label, width, true, chrome::ink_muted)
}

/// 路径列吃掉剩下的宽度，永远单行省略（一行里的长 query 不许把行撑高）。
fn path_cell(at: Position, cap: Cap) -> impl IntoElement {
    let path = move || {
        cap.indexes.with(|indexes| {
            indexes
                .get(at.index())
                .and_then(|row_index| {
                    cap.rows
                        .with(|rows| rows.get(*row_index).map(|row| row.path.clone()))
                })
                .unwrap_or_default()
        })
    };
    view()
        .flex_1()
        .h(px(m::ROW_H))
        .flex_row()
        .items_center()
        .pl(px(12.0))
        .overflow_hidden()
        .child(
            text(path)
                .flex_1()
                .truncate()
                .text_size(px(TEXT_XS_PT))
                .font_family(FONT_MONO)
                .text_color(chrome::ink()),
        )
}

/// 状态列：文字本身就是颜色（红/赭/墨三档），点只做辅助形状。
fn status_cell(at: Position, cap: Cap, width: f32) -> impl IntoElement {
    let text_of = move || {
        cap.indexes.with(|indexes| {
            indexes
                .get(at.index())
                .and_then(|row_index| {
                    cap.rows
                        .with(|rows| rows.get(*row_index).map(cap::status_text))
                })
                .unwrap_or_else(|| "—".to_owned())
        })
    };
    let tone_of = move || {
        cap.indexes.with(|indexes| {
            indexes
                .get(at.index())
                .and_then(|row_index| {
                    cap.rows
                        .with(|rows| rows.get(*row_index).map(cap::status_tone))
                })
                .unwrap_or(BadgeVariant::Secondary)
        })
    };
    view()
        .w(px(width))
        .flex_row()
        .items_center()
        .child(badge().variant(tone_of).child(text(text_of).truncate()))
}

/// 点行的骨架延迟探针（仅 `harness` 构建）：把「进 `open_detail` → 骨架已写进信号」
/// 的耗时追加一行到 `EB_PROBE_DETAIL`（`<unix_ms> <micros>`），给 S4 的
/// 「点行出骨架 ≤200ms」一个可复算的数，而不是靠目测。
#[cfg(feature = "harness")]
fn probe_skeleton(started: std::time::Instant) {
    use std::io::Write as _;
    let Ok(path) = std::env::var("EB_PROBE_DETAIL") else {
        return;
    };
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|elapsed| elapsed.as_millis())
        .unwrap_or(0);
    if let Ok(mut file) = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)
    {
        let _ = writeln!(file, "{now} {}", started.elapsed().as_micros());
    }
}

fn open_detail(cap: Cap, request_id: u64) {
    if request_id == 0 {
        return;
    }
    #[cfg(feature = "harness")]
    let started = std::time::Instant::now();
    cap.selected.set(Some(request_id));
    cap.tab.set(0);
    let name = cap.name.get_untracked();
    if crate::harness_flag("NG_GOLDEN") || stress_rows() > 0 {
        // 合成样本走同一套骨架/回填两步，好把中间态单独拍下来。
        if crate::harness_flag("NG_CAPTURE_SKELETON") {
            cap.detail
                .set(Some(DetailView::skeleton(&fixture_detail_row())));
            #[cfg(feature = "harness")]
            probe_skeleton(started);
            return;
        }
        cap.detail.set(Some(DetailView::build(fixture_detail())));
        #[cfg(feature = "harness")]
        probe_skeleton(started);
        return;
    }
    // 先上骨架：头部四格（方法 / 状态 / 时刻 / 地址）列表那一行就有，
    // 不必等完整记录（headers + 两侧正文）拷过来才让面板出现。
    let row = cap.rows.with(|rows| {
        rows.iter()
            .find(|row| row.request_id == request_id)
            .cloned()
    });
    if let Some(row) = row {
        cap.detail.set(Some(DetailView::skeleton(&row)));
        #[cfg(feature = "harness")]
        probe_skeleton(started);
    }
    if crate::harness_flag("NG_CAPTURE_SKELETON") {
        return;
    }
    spawn(async move {
        let out = service::capture_detail_async(name, request_id).await;
        // 结果只回填「还停在这一条」的那次：换行、关抽屉，或者这次读已经被更新的
        // 读顶掉（S4 的读车道会把它作废，`Err` ＝取消），都当作无事发生——
        // 取消不该弹错误，用户按下一次点击就已经表达了意图。
        if cap.selected.get() != Some(request_id) {
            return;
        }
        match out {
            Ok(Ok(Some(record))) => {
                cap.detail
                    .set(Some(DetailView::build(Detail::from_record(&record))));
            }
            Ok(Ok(None)) => {
                cap.selected.set(None);
                cap.detail.set(None);
                actions::fail_page(
                    cap.ctx,
                    envboard_engine::Error::internal_error(
                        "这条记录已不在内存里（可能被新记录挤出去了）",
                    ),
                );
            }
            Ok(Err(error)) => {
                cap.selected.set(None);
                cap.detail.set(None);
                actions::fail_page(cap.ctx, error);
            }
            Err(_) => {
                cap.selected.set(None);
                cap.detail.set(None);
                actions::fail_page(
                    cap.ctx,
                    envboard_engine::Error::internal_error("读取详情失败：与代理引擎的连接已断开"),
                );
            }
        }
    });
}

// ---- 详情面板 ------------------------------------------------------------
//
// 面板在**打开那一帧**就建出来，此时手里只有列表行（骨架态）；页签与正文
// 由 `when(loading)` 在详情回来时补挂。头部四格不走快照，全部经信号现读——
// 骨架与完整记录共用同一个头，地址里的查询串回来时才补得上，切换美化态时
// 标题上的「复制美化 / 复制原文」也要跟着变。

fn detail_panel(cap: Cap) -> AnyElement {
    // 与环境抽屉同一语言：浮卡四周留 `PAGE_GAP`（面板定位在卡片窗格内，
    // inset 后正好与窗格边沿齐缝）。
    view()
        .absolute()
        .top(px(m::PAGE_GAP))
        .right(px(m::PAGE_GAP))
        .bottom(px(m::PAGE_GAP))
        .z_index(1)
        .w(px(m::DRAWER_W))
        .flex_col()
        .bg(chrome::layer_bg())
        .border_1()
        .border_color(chrome::divider)
        .rounded(chrome::radius_lg())
        // 与环境抽屉同一档：详情面板是浮层，阴影标示它压在列表之上。
        .shadow_md()
        .shadow_color(chrome::shadow_color())
        .overflow_hidden()
        .child(detail_head(cap))
        .child(when(
            move || detail_view(cap, |v| v.loading).unwrap_or(false),
            skeleton_body,
        ))
        .child(when(
            move || detail_view(cap, |v| !v.loading).unwrap_or(false),
            move || detail_tabs(cap),
        ))
        .child(when(
            move || detail_view(cap, |v| !v.loading).unwrap_or(false),
            move || detail_body(cap),
        ))
        .into_element()
}

/// 从详情信号里取一个字段（没有详情时给默认值）。同步求值，不需要 `'static`。
fn detail_view<T>(cap: Cap, pick: impl Fn(&DetailView) -> T) -> Option<T> {
    cap.detail.with(|slot| slot.as_ref().map(pick))
}

fn detail_head(cap: Cap) -> impl IntoElement {
    let status_ink = move || {
        let tone = detail_view(cap, |v| v.detail.status_tone()).unwrap_or(BadgeVariant::Secondary);
        match tone {
            BadgeVariant::Destructive => chrome::critical(),
            BadgeVariant::Warning => chrome::caution_ink(),
            _ => chrome::ink_muted(),
        }
    };
    let method = move || detail_view(cap, |v| v.detail.method().to_owned()).unwrap_or_default();
    let status = move || detail_view(cap, |v| v.detail.status_text()).unwrap_or_default();
    let time = move || detail_view(cap, |v| v.detail.time_text()).unwrap_or_default();
    let url = move || detail_view(cap, |v| v.detail.url()).unwrap_or_default();
    view()
        .w_full()
        .flex_col()
        .border_b_1()
        .border_color(chrome::divider)
        .child(
            view()
                .h(px(m::BAR_H))
                .w_full()
                .pl(px(16.0))
                .pr(px(8.0))
                .flex_row()
                .items_center()
                .child(
                    text(method)
                        .text_size(px(TEXT_XS_PT))
                        .font_family(FONT_MONO)
                        .text_color(chrome::ink()),
                )
                .child(chrome::spacer(10.0))
                .child(
                    text(status)
                        .text_size(px(TEXT_XS_PT))
                        .font_family(FONT_MONO)
                        .text_color(status_ink),
                )
                .child(chrome::spacer(10.0))
                .child(
                    text(time)
                        .text_size(px(TEXT_XS_PT))
                        .font_family(FONT_MONO)
                        .text_color(chrome::ink_muted()),
                )
                .child(view().flex_1())
                .child(
                    button()
                        .variant(ButtonVariant::Ghost)
                        .size(Size::Sm)
                        .icon_only(true)
                        .icon(IconName::X)
                        .accessibility_label("关闭")
                        .on_press(move |_: &_| {
                            cap.selected.set(None);
                            cap.detail.set(None);
                        }),
                ),
        )
        .child(
            view().w_full().px(px(16.0)).pb(px(10.0)).child(
                text(url)
                    .w_full()
                    .truncate()
                    .text_size(px(TEXT_XS_PT))
                    .font_family(FONT_MONO)
                    .text_color(chrome::ink_muted()),
            ),
        )
}

/// 骨架：三根占位条 + 一句“正在读取”。高度按真实内容估，回来时不跳。
fn skeleton_body() -> impl IntoElement {
    let bar = |width: f32, height: f32| {
        view()
            .w(px(width))
            .h(px(height))
            .rounded(chrome::radius)
            .bg(chrome::divider)
    };
    view()
        .flex_1()
        .w_full()
        .p(px(16.0))
        .flex_col()
        .child(
            text("正在读取这条记录…")
                .text_size(px(TEXT_XS_PT))
                .font_family(FONT_SANS)
                .text_color(chrome::ink_muted()),
        )
        .child(chrome::vspacer(14.0))
        .child(bar(120.0, 14.0))
        .child(chrome::vspacer(8.0))
        .child(bar(300.0, 14.0))
        .child(chrome::vspacer(8.0))
        .child(bar(240.0, 14.0))
        .child(chrome::vspacer(18.0))
        .child(
            view()
                .w_full()
                .h(px(200.0))
                .rounded(chrome::radius)
                .bg(chrome::layer_bg()),
        )
}

fn detail_tabs(cap: Cap) -> impl IntoElement {
    let request_count = detail_view(cap, |v| v.detail.request_headers().len()).unwrap_or(0);
    let response_count = detail_view(cap, |v| v.detail.response_headers().len()).unwrap_or(0);
    let tab_button = move |index: usize, label: &'static str, count: usize| {
        // 详情页签是选择态：原生 tab() 承载 tab 角色与 selected 播报；
        // 两项不进 Tabs 容器（详情页签区只有这两项，方向键 roving
        // 由阶段 2 的键盘走查再评估是否值得引入容器）。
        button()
            .variant(ButtonVariant::Ghost)
            .size(Size::Sm)
            .selected(move || cap.tab.get() == index)
            .on_press(move |_: &_| cap.tab.set(index))
            .h(px(m::TAB_H))
            .px(px(12.0))
            .flex_row()
            .items_center()
            .border_b_1()
            .border_color(move || {
                if cap.tab.get() == index {
                    chrome::brand_ink()
                } else {
                    chrome::divider()
                }
            })
            .child(
                text(label)
                    .text_size(px(TEXT_XS_PT))
                    .font_family(FONT_SANS)
                    .text_color(move || {
                        if cap.tab.get() == index {
                            chrome::brand_ink()
                        } else {
                            chrome::ink_muted()
                        }
                    }),
            )
            .child(chrome::spacer(4.0))
            .child(
                text(count.to_string())
                    .text_size(px(TEXT_XS_PT))
                    .font_family(FONT_MONO)
                    .text_color(chrome::ink_muted()),
            )
    };
    view()
        .h(px(m::TAB_H))
        .w_full()
        .px(px(8.0))
        .flex_row()
        .items_center()
        .border_b_1()
        .border_color(chrome::divider)
        .bg(chrome::layer_bg())
        .child(tab_button(0, "请求", request_count))
        .child(tab_button(1, "响应", response_count))
        .child(view().flex_1())
}

fn detail_body(cap: Cap) -> impl IntoElement {
    // 两侧内容（一串头部 + 240 高的正文框 + 「继续加载」）会比抽屉高：
    // 竖滚放在这一层，抽屉头与页签固定。
    view()
        .flex_1()
        .w_full()
        .overflow_hidden()
        .child(when(
            move || cap.tab.get() == 0,
            move || {
                scroll()
                    .scrollbar(true)
                    .flex_1()
                    .w_full()
                    .child(side_panel(cap, true))
            },
        ))
        .child(when(
            move || cap.tab.get() == 1,
            move || {
                scroll()
                    .scrollbar(true)
                    .flex_1()
                    .w_full()
                    .child(side_panel(cap, false))
            },
        ))
}

fn side_panel(cap: Cap, request: bool) -> AnyElement {
    let Some(detail) = detail_view(cap, |v| v.detail.clone()) else {
        return view().into_element();
    };
    // 头和正文都**借**着这份 `Arc<Detail>` 读，不再各拷一份出去（S4）。
    let headers: &[(String, String)] = if request {
        detail.request_headers()
    } else {
        detail.response_headers()
    };
    let body = if request {
        detail.request_body()
    } else {
        detail.response_body()
    };
    let prettyable = detail_view(cap, |v| {
        if request {
            v.request_prettyable
        } else {
            v.response_prettyable
        }
    })
    .unwrap_or(false);

    let mut column = view().flex_col().p(px(16.0));
    if request {
        column = column
            .child(chrome::section_label("请求"))
            .child(chrome::kv("方法", detail.method().to_owned(), true))
            .child(chrome::kv("地址", detail.url(), true))
            .child(chrome::kv("时间", detail.time_text(), true))
            .child(chrome::kv("大小", detail.request_size_text(), true));
    } else {
        column = column
            .child(chrome::section_label("响应"))
            .child(chrome::kv("状态", detail.status_text(), true))
            .child(chrome::kv("大小", detail.response_size_text(), true));
    }
    if let Some(error) = detail.error() {
        column = column.child(chrome::vspacer(8.0)).child(
            nsh_longbridge::alert()
                .variant(nsh_longbridge::AlertVariant::Destructive)
                .child(nsh_longbridge::alert_title().child("这条记录以错误结束"))
                .child(nsh_longbridge::alert_description().child(error.to_owned())),
        );
    }
    column
        .child(chrome::vspacer(14.0))
        .child(chrome::section_label(if request {
            "请求头"
        } else {
            "响应头"
        }))
        .child(headers_section(headers))
        .child(chrome::vspacer(14.0))
        .child(body_section(cap, request, body, prettyable))
        .into_element()
}

fn headers_section(headers: &[(String, String)]) -> impl IntoElement {
    if headers.is_empty() {
        return view()
            .child(
                text("（没有记录到头部）")
                    .text_size(px(TEXT_XS_PT))
                    .font_family(FONT_SANS)
                    .text_color(chrome::ink_muted()),
            )
            .into_element();
    }
    let mut column = view().flex_col();
    for (name, value) in headers {
        column = column.child(
            view()
                .w_full()
                .py(px(3.0))
                .flex_row()
                .items_center()
                .child(
                    text(name.clone())
                        .w(px(150.0))
                        .truncate()
                        .text_size(px(TEXT_XS_PT))
                        .font_family(FONT_MONO)
                        .text_color(chrome::ink_muted()),
                )
                .child(
                    text(value.clone())
                        .flex_1()
                        .truncate()
                        .text_size(px(TEXT_XS_PT))
                        .font_family(FONT_MONO)
                        .text_color(chrome::ink_muted()),
                ),
        );
    }
    column.into_element()
}

/// 正文块：标题 + 体积 + 美化/原文两态 + 复制；正文本身是**只读多行框**
/// （原生编辑控件扛得住几千行，逐行造 `text` 会又慢又没法选文字）。
///
/// 超过 [`CHUNK`] 的正文不整块进控件：先放前 32 KiB，底下给「继续加载剩余 …」，
/// 每次再放 32 KiB。框里的文字、复制按钮的文案、剩余多少，全部经信号现读——
/// 这个子树只在详情回来时建一次，快照会把切换美化态后的内容留在旧值上。
fn body_section(cap: Cap, request: bool, body: &Body, prettyable: bool) -> impl IntoElement {
    let title = if request { "请求体" } else { "响应体" };
    let size = crate::model::capture::format_bytes(body.size);
    let copyable = body.kind != Kind::Omitted;
    let copy_label = move || {
        let pretty = detail_view(cap, |v| {
            if request {
                v.request_pretty
            } else {
                v.response_pretty
            }
        })
        .unwrap_or(false);
        SharedString::from(if pretty {
            "复制美化"
        } else {
            "复制原文"
        })
    };

    let mut head = view()
        .w_full()
        .flex_row()
        .items_center()
        .child(
            text(title)
                .text_size(px(TEXT_XS_PT))
                .font_family(FONT_SANS)
                .text_color(chrome::ink_muted()),
        )
        .child(chrome::spacer(8.0))
        .child(
            text(size)
                .text_size(px(TEXT_XS_PT))
                .font_family(FONT_MONO)
                .text_color(chrome::ink_muted()),
        )
        .child(view().flex_1());

    if prettyable {
        let pretty = move || {
            cap.detail.with(|view| {
                view.as_ref()
                    .map(|view| {
                        if request {
                            view.request_pretty
                        } else {
                            view.response_pretty
                        }
                    })
                    .unwrap_or(false)
            })
        };
        let label = move || {
            if pretty() {
                "美化".to_owned()
            } else {
                "原文".to_owned()
            }
        };
        head = head.child(
            nsh_longbridge::toggle_group()
                .value(move || Some(vec![label().into()]))
                .on_change(move |values: &Vec<SharedString>| {
                    let Some(first) = values.first() else {
                        return;
                    };
                    let want = first.as_str() == "美化";
                    cap.detail.update(|slot| {
                        if let Some(view) = slot.as_mut() {
                            view.set_pretty(request, want);
                        }
                    });
                })
                .child(
                    nsh_longbridge::toggle_group_item()
                        .value("美化")
                        .child("美化"),
                )
                .child(
                    nsh_longbridge::toggle_group_item()
                        .value("原文")
                        .child("原文"),
                ),
        );
    }
    if copyable {
        head = head.child(
            button()
                .variant(ButtonVariant::Ghost)
                .size(Size::Sm)
                .child(text(copy_label))
                .on_press(move |_: &_| {
                    // 点下去那一刻**从详情里现取**当前视图的文本（S4：之前每次取都是整段克隆）。
                    let (text, pretty_now) = cap.detail.with(|slot| {
                        slot.as_ref()
                            .map(|view| {
                                if request {
                                    (view.request_shown.clone(), view.request_pretty)
                                } else {
                                    (view.response_shown.clone(), view.response_pretty)
                                }
                            })
                            .unwrap_or((Arc::from(""), false))
                    });
                    copy_body(cap, text.to_string(), pretty_now);
                }),
        );
    }

    view()
        .w_full()
        .flex_col()
        .child(head)
        .child(chrome::vspacer(8.0))
        .child(body_note(body, prettyable))
        .child(
            textarea()
                .value(move || {
                    Some(
                        detail_view(cap, |v| v.rendered(request))
                            .unwrap_or_default()
                            .into(),
                    )
                })
                .readonly(true)
                .app_class(Some(
                    "min-h-[120px] max-h-[360px] w-full font-mono text-xs".into(),
                ))
                .accessibility_label("正文"),
        )
        .child(when(
            move || detail_view(cap, |v| v.remaining(request) > 0).unwrap_or(false),
            move || {
                view().w_full().pt(px(8.0)).flex_row().items_center().child(
                    button()
                        .variant(ButtonVariant::Ghost)
                        .size(Size::Sm)
                        .on_press(move |_: &_| {
                            cap.detail.update(|slot| {
                                if let Some(view) = slot.as_mut() {
                                    view.load_more(request);
                                }
                            });
                        })
                        .child(text(move || {
                            let rest = detail_view(cap, |v| v.remaining(request)).unwrap_or(0);
                            SharedString::from(format!(
                                "再加载 {}",
                                crate::model::capture::format_bytes(rest as u64)
                            ))
                        })),
                )
            },
        ))
}

/// 一行说明：什么形状、为什么没有美化/没有原文。
fn body_note(body: &Body, prettyable: bool) -> impl IntoElement {
    let line = match body.kind {
        Kind::Omitted => body.note().unwrap_or_default(),
        Kind::Binary => body
            .note()
            .unwrap_or_else(|| "二进制正文：只能给原文".to_owned()),
        Kind::Absent => "（无正文）".to_owned(),
        Kind::Text => {
            if prettyable {
                String::new()
            } else if body.raw.len() as u64 > crate::model::body::PRETTY_LIMIT
                || body.size > crate::model::body::PRETTY_LIMIT
            {
                format!(
                    "正文 {} 超过 {}，不提供美化（只给原文）",
                    crate::model::capture::format_bytes(body.size),
                    crate::model::capture::format_bytes(crate::model::body::PRETTY_LIMIT)
                )
            } else {
                "这一类正文不做美化（只对 JSON / HTML / XML 美化）".to_owned()
            }
        }
    };
    let note = line.clone();
    view().child(when(
        move || !line.is_empty(),
        move || {
            text(note.clone())
                .text_size(px(TEXT_XS_PT))
                .font_family(FONT_SANS)
                .text_color(chrome::ink_muted())
        },
    ))
}

fn copy_body(cap: Cap, text: String, pretty: bool) {
    let mut item = ClipboardItem::default();
    item.text = text;
    // 0.7.2 的 set_clipboard_item 返回 Answer<ClipboardWrite>（must_use）：写入已派发，
    // 回执只说系统是否接受；这里只提示"已复制"，显式丢弃。
    drop(set_clipboard_item(item));
    actions::succeed(
        cap.ctx,
        if pretty {
            "美化文本已复制"
        } else {
            "原文已复制"
        },
    );
}

/// 样本记录在列表里的那一行：与 `fixture_detail` 是同一笔请求，
/// 详情基线里抽屉和行内格子必须指向同一条。
fn fixture_detail_row() -> CaptureRow {
    CaptureRow {
        request_id: 1,
        time: 1_700_000_000_000,
        method: "POST".to_owned(),
        authority: "api.example.com".to_owned(),
        scheme: "https".to_owned(),
        path: "/v1/orders".to_owned(),
        status: Some(200),
        error: false,
        request_size: 13,
        response_size: if crate::harness_flag("NG_CAPTURE_BIG") {
            big_body().len() as u64
        } else {
            21
        },
        content_type: Some("application/json".to_owned()),
    }
}

fn fixture_detail() -> Detail {
    let response_body = if crate::harness_flag("NG_CAPTURE_BIG") {
        let content = big_body();
        let size = content.len() as u64;
        RecordBody::Present {
            encoding: "utf8".to_owned(),
            size,
            content,
        }
    } else {
        RecordBody::Present {
            encoding: "utf8".to_owned(),
            size: 21,
            content: "{\"ok\":true,\"items\":[1]}".to_owned(),
        }
    };
    let record = Record {
        version: 2,
        session: 1,
        request_id: 1,
        time: 1_700_000_000_000,
        duration_ms: 7,
        request: RecordRequest {
            method: "POST".to_owned(),
            path: "/v1/orders".to_owned(),
            query: "page=2".to_owned(),
            authority: "api.example.com".to_owned(),
            scheme: "https".to_owned(),
            headers: vec![
                ("content-type".to_owned(), "application/json".to_owned()),
                ("x-trace".to_owned(), "m5".to_owned()),
            ],
            body: Some(RecordBody::Present {
                encoding: "utf8".to_owned(),
                size: 13,
                content: "{\"id\":1,\"n\":2}".to_owned(),
            }),
        },
        response: Some(RecordResponse {
            status: Some(200),
            headers: vec![("content-type".to_owned(), "application/json".to_owned())],
            body: Some(response_body),
        }),
        error: None,
    };
    Detail::from_record(&record)
}

/// 分块渲染的看板样本：40 KiB 的 JSON 数组（原文就超 32 KiB，美化后更长）。
/// 只由 `NG_CAPTURE_BIG` 触发，用来目验「继续加载」与滚动。
fn big_body() -> String {
    let items: Vec<String> = (1..=1400)
        .map(|index| format!("{{\"id\":{index},\"name\":\"row-{index}\"}}"))
        .collect();
    format!("{{\"items\":[{}]}}", items.join(","))
}

/// 压力口径的抓包行数（`NG_STRESS=35000`）：与列表压测同一个开关，
/// 量的是抓包表的首帧与每格成本。
fn stress_rows() -> usize {
    crate::harness_var("NG_STRESS")
        .and_then(|value| value.parse().ok())
        .unwrap_or(0)
}

/// 千分位：35,000 比 35000 好读，也不占多少宽度。
fn thousands(value: u64) -> String {
    let digits = value.to_string();
    let mut out = String::with_capacity(digits.len() + digits.len() / 3);
    for (index, ch) in digits.chars().enumerate() {
        if index > 0 && (digits.len() - index).is_multiple_of(3) {
            out.push(',');
        }
        out.push(ch);
    }
    out
}

/// 正文当前该显示什么：能美化且处于美化态给美化文本，否则原文；
/// `omitted` 给一句话（不是原文，也不给复制），二进制给 base64 原文。
///
/// 返回 `Arc<str>`（S4）：原文态直接借 `Body` 里那一份（计数 +1），美化态把
/// 重排结果建一次（≤ 64 KiB 阈值），之后 `DetailView` 每次被克隆都只是计数。
fn shown_text(body: &Body, content_type: Option<&str>, pretty: bool) -> Arc<str> {
    match body.kind {
        Kind::Absent => Arc::from("（无正文）"),
        Kind::Omitted => Arc::from(body.note().unwrap_or_default()),
        Kind::Binary => Arc::clone(&body.raw),
        Kind::Text => {
            if pretty {
                body.pretty(content_type)
                    .map(|text| Arc::from(text.as_str()))
                    .unwrap_or_else(|| Arc::clone(&body.raw))
            } else {
                Arc::clone(&body.raw)
            }
        }
    }
}
