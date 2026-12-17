//! 步进管道（设计 §4）：固定位置负责不变量（span/auth/io/terminal/finalize），
//! 业务步经写集声明读写 [`RequestCtx`] 槽位。
//!
//! 本文件分片落地：词汇/装配（P0-3）→ ctx 双视图（P0-4）→ runner（P0-8）。
//! 写者纪律：每个 [`Field`] 恰好对应一个独立存储槽；步骤的一切写入经 ctx
//! 写方法并受其声明的 [`WriteSet`] 鉴权，runner 以 Arc 指针比较校验
//! 「未声明槽位未被动」，回滚只撤本步声明的槽。
//!
//! 可见性定版（P1 返修）：RequestCtx 的能力面（读视图 + 写方法）为 `pub`，
//! host / 外部 crate 的工厂产物据此可实现真实 signer 并写头；runner 维护面
//! （构造、`enter`/`clear_active`、快照/回滚/校验、`cfg`/`shared`/`origin`/`head`/
//! `trajectory`/`target_arc` 等内部接缝）保持 `pub(crate)`，步不可见。
//! 写方法仍逐个校验 active 写集，未声明即 Err，公开可见性不放宽写鉴权。
//!
//! 形态：装配面取 `struct Step`（身份 + 预算 + seq + `Arc<dyn Capability>`）+
//! [`Step::builtin`] + [`assemble`]，取代设计 §6.1/§6.3 字面 `enum Step` /
//! `Pipeline::build`。runner 区（快照回滚、写集鉴权、预算、逆序回收、单点
//! 终局）不在追认范围，函数体不动。

pub mod layers;

use std::fmt;
use std::net::SocketAddr;
use std::sync::Arc;
use std::time::{Duration, Instant};

use async_trait::async_trait;

use crate::config::CompiledConfig;
use crate::engine::{RequestOrigin, Shared};
use crate::http::Message;
use crate::target::{ConnectTarget, ProxyAuth, ProxySpec, TlsPolicy};

/// 层可写的字段。id 稳定：不随 Rust 字段改名而变，未来 DTO 可 1:1 映射。
/// 小写名（[`Field::name`]）是 pipeline/step 轨迹 `writes` 数组的定版取值。
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Debug)]
pub enum Field {
    Method,
    /// 含 query 的原始字节——转发/日志/轨迹的唯一来源。
    Path,
    /// 逻辑字段，存储落在 Path（见 [`Field::storage`]）。
    QueryParam,
    /// 逻辑字段，存储落在 Head。
    Header,
    /// host / port / resolved_addr / chained_proxy（不含 tls_policy，已拆槽）。
    Target,
    /// 独立槽（D13）：与 Target 不同存储，规则 1 才成立。
    TlsPolicy,
    RequestBody,
}

impl Field {
    pub fn storage(self) -> Storage {
        match self {
            Field::Method => Storage::Method,
            Field::Path | Field::QueryParam => Storage::Path,
            Field::Header => Storage::Head,
            Field::Target => Storage::Target,
            Field::TlsPolicy => Storage::TlsPolicy,
            Field::RequestBody => Storage::Body,
        }
    }

    /// 独占字段不许第二个声明碰同一存储；可组合字段（Header/QueryParam）
    /// 按 (Storage, key) 分别判定。
    pub fn exclusive(self) -> bool {
        !matches!(self, Field::Header | Field::QueryParam)
    }

    /// 定版小写名（轨迹 `writes` 与错误文本用）。
    pub fn name(self) -> &'static str {
        match self {
            Field::Method => "method",
            Field::Path => "path",
            Field::QueryParam => "query_param",
            Field::Header => "header",
            Field::Target => "target",
            Field::TlsPolicy => "tls_policy",
            Field::RequestBody => "request_body",
        }
    }
}

/// 实际存储槽。写集冲突判定在**存储**上做，不在 Field 上做。
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Debug)]
pub enum Storage {
    Method,
    Path,
    Head,
    Target,
    TlsPolicy,
    Body,
}

impl Storage {
    pub fn name(self) -> &'static str {
        match self {
            Storage::Method => "method",
            Storage::Path => "path",
            Storage::Head => "header",
            Storage::Target => "target",
            Storage::TlsPolicy => "tls_policy",
            Storage::Body => "request_body",
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Mode {
    Append,
    Replace,
}

/// 一次写声明：字段 + 可组合字段的键 + 语义。
#[derive(Clone, PartialEq, Eq, Hash, Debug)]
pub struct WriteClaim {
    pub field: Field,
    /// Header / QueryParam 的键（header 名已小写）；独占字段为 None。
    pub key: Option<String>,
    pub mode: Mode,
}

impl WriteClaim {
    /// 独占字段的整体替换声明。
    pub fn exclusive(field: Field) -> Self {
        WriteClaim {
            field,
            key: None,
            mode: Mode::Replace,
        }
    }

    /// 可组合字段（Header/QueryParam）的按键声明。
    pub fn keyed(field: Field, key: &str, mode: Mode) -> Self {
        WriteClaim {
            field,
            key: Some(key.to_string()),
            mode,
        }
    }
}

/// 一步声明的全部写集。
#[derive(Clone, Default, PartialEq, Eq, Debug)]
pub struct WriteSet(Vec<WriteClaim>);

impl WriteSet {
    pub fn new(claims: Vec<WriteClaim>) -> Self {
        WriteSet(claims)
    }

    pub fn empty() -> Self {
        WriteSet(Vec::new())
    }

    pub fn claims(&self) -> &[WriteClaim] {
        &self.0
    }

    pub(crate) fn storages(&self) -> Vec<Storage> {
        let mut out: Vec<Storage> = Vec::new();
        for claim in &self.0 {
            let storage = claim.field.storage();
            if !out.contains(&storage) {
                out.push(storage);
            }
        }
        out
    }

    /// 小写字段名（去重保序），轨迹 `writes` 数组的取值。
    pub(crate) fn field_names(&self) -> Vec<&'static str> {
        let mut out: Vec<&'static str> = Vec::new();
        for claim in &self.0 {
            let name = claim.field.name();
            if !out.contains(&name) {
                out.push(name);
            }
        }
        out
    }
}

/// 步骤插入的固定锚点。io 阶段（读请求体）固定落在最后一个 PreBody
/// 步之后、第一个 PostBody 步之前（设计 §4.3 定版）。
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Debug)]
pub enum Anchor {
    /// 可读 method/path/head，可写 Target/TlsPolicy。
    PreTarget,
    /// TlsPolicy 之后、io 阶段之前。
    PreBody,
    /// io 阶段之后，额外可读可写 RequestBody。
    PostBody,
}

impl Anchor {
    pub fn ord(self) -> u8 {
        match self {
            Anchor::PreTarget => 0,
            Anchor::PreBody => 1,
            Anchor::PostBody => 2,
        }
    }

    /// 摘要用定版名（config_hash / receipt 的 capabilities 条目取值）。
    pub fn name(self) -> &'static str {
        match self {
            Anchor::PreTarget => "pre_target",
            Anchor::PreBody => "pre_body",
            Anchor::PostBody => "post_body",
        }
    }
}

/// 失败策略（按步声明，P0 内置步固定 Fail，扩展步默认 Skip 由注册层给）。
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum OnError {
    /// 回滚本步写集 + 整条请求失败（fail-closed）。
    Fail,
    /// 回滚本步写集 + 记轨迹 + 继续下一步。
    Skip,
}

impl OnError {
    /// 摘要用定版名（config_hash / receipt 的 capabilities 条目取值）。
    pub fn name(self) -> &'static str {
        match self {
            OnError::Fail => "fail",
            OnError::Skip => "skip",
        }
    }
}

/// 层身份。kind 是类型级稳定名（进轨迹与日志），instance 是注册实例名。
/// kind 可重复（同类型多次注册）；(kind, instance) 必须唯一。
#[derive(Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Debug)]
pub struct CapabilityId {
    pub kind: Arc<str>,
    pub instance: Arc<str>,
}

impl CapabilityId {
    /// 内置步身份：instance 恒 `default`。
    pub fn builtin(kind: &str) -> Self {
        CapabilityId {
            kind: Arc::from(kind),
            instance: Arc::from("default"),
        }
    }
}

impl fmt::Display for CapabilityId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}/{}", self.kind, self.instance)
    }
}

/// 未声明写入被 ctx 写方法拒绝（编程错误经步骤的 `?` 变为 Fault）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UndeclaredWrite {
    pub field: &'static str,
}

impl fmt::Display for UndeclaredWrite {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "undeclared write: {field} is not in the active write set",
            field = self.field
        )
    }
}

impl std::error::Error for UndeclaredWrite {}

/// 一次拒绝的回声：状态码 + 正文形态。
#[derive(Debug, Clone)]
pub struct Reject {
    pub status: u16,
    pub body: RejectBody,
}

#[derive(Debug, Clone)]
pub enum RejectBody {
    /// `auth::challenge()` 的原字节（含 Proxy-Authenticate 头）——逐字保留。
    Challenge,
    /// `write_status` 的状态回声行（正文 = 状态行）。
    Status(String),
}

/// 一次失败：状态码 + 原因（写出正文与终局日志的 error 同源，逐字）。
#[derive(Debug, Clone)]
pub struct Fault {
    pub status: u16,
    pub reason: String,
}

impl Fault {
    pub fn new(status: u16, reason: impl Into<String>) -> Self {
        Fault {
            status,
            reason: reason.into(),
        }
    }

    pub(crate) fn timeout(id: &CapabilityId) -> Self {
        Fault {
            status: 502,
            reason: format!("pipeline step timeout: {id}"),
        }
    }

    pub(crate) fn write_violation(id: &CapabilityId, detail: &str) -> Self {
        Fault {
            status: 502,
            reason: format!("pipeline step write violation: {id}: {detail}"),
        }
    }
}

/// 入站控制流：短路是正常完成（拒绝），不是错误。
#[derive(Debug, Clone)]
pub enum Control {
    Continue,
    ShortCircuit(Reject),
}

/// 已转发响应的只读视图（供出站观察步与 span_finalize）：正文统计与预览
/// 直接复用 [`crate::http::ForwardedBody`]，不另立第二份形状。
#[derive(Debug)]
pub struct ForwardedResponseView {
    pub status: u16,
    pub headers: Vec<(String, String)>,
    pub body: crate::http::ForwardedBody,
}

/// 终结器产出（P0-8 runner 内部流转；`Pending` 仅 runner 初值，永不传给钩子）。
#[derive(Debug)]
pub enum Outcome {
    Pending,
    Forwarded(ForwardedResponseView),
    /// 101：响应已写出且双向透传完毕，无预览可言。
    Tunneled,
    Rejected(Reject),
}

/// 业务步骤契约。身份/预算在 [`Step`] 上，本 trait 只给 kind 与行为，
/// **不加** instance/budget 方法（审计口径写死）：anchor 与 error_policy
/// 是行为固有属性，由实现给出。
#[async_trait]
pub trait Capability: Send + Sync {
    fn kind(&self) -> &str;
    fn writes(&self) -> WriteSet {
        WriteSet::empty()
    }
    fn anchor(&self) -> Anchor;
    fn error_policy(&self) -> OnError {
        OnError::Fail
    }
    async fn on_request(&self, _ctx: &mut RequestCtx<'_>) -> Result<Control, Fault> {
        Ok(Control::Continue)
    }
    async fn on_response(&self, _ctx: &RequestCtx<'_>, _outcome: &Outcome) -> Result<(), Fault> {
        Ok(())
    }
    async fn on_error(&self, _ctx: &RequestCtx<'_>, _fault: &Fault) -> Result<(), Fault> {
        Ok(())
    }
}

/// 一步的装配记录：身份 + 预算 + 同锚点内序号 + 行为体。
/// `seq` 内置定版：hosts-rewrite=0、tls-policy=1（同 PreTarget 锚点内
/// 先后不可交换）、capture=0（PostBody）；扩展步由注册序给。
#[derive(Clone)]
pub struct Step {
    pub id: CapabilityId,
    pub budget_ms: Option<Duration>,
    pub seq: u32,
    pub capability: Arc<dyn Capability>,
}

impl Step {
    /// 内置步：instance 恒 default、无预算（内置步不吃 timeout 包裹）。
    pub fn builtin(kind: &str, seq: u32, capability: Arc<dyn Capability>) -> Self {
        Step {
            id: CapabilityId::builtin(kind),
            budget_ms: None,
            seq,
            capability,
        }
    }

    pub fn anchor(&self) -> Anchor {
        self.capability.anchor()
    }

    pub fn writes(&self) -> WriteSet {
        self.capability.writes()
    }
}

impl fmt::Debug for Step {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Step")
            .field("id", &self.id)
            .field("budget_ms", &self.budget_ms)
            .field("seq", &self.seq)
            .field("anchor", &self.anchor())
            .finish_non_exhaustive()
    }
}

/// 装配后的有序步骤序列。
#[derive(Debug)]
pub struct Pipeline {
    steps: Vec<Step>,
}

impl Pipeline {
    pub fn steps(&self) -> &[Step] {
        &self.steps
    }
}

/// 装配：先做第 0 项 kind 一致性校验，再按 (anchor, seq) 稳定排序后做
/// 四项校验，错误点名双方 [`CapabilityId`]。
///
/// 0. `step.id.kind` 必须等于 `step.capability.kind()`（trait kind 只作
///    一致性校验，不作身份来源）；
/// 1. 同一 [`Storage`] 上有独占声明 → 不得有第二个声明（无论独占还是可组合）；
/// 2. 同一 `(Storage, key)` 上 2+ 声明 → 必须全部 Append（Replace 静默覆盖即失败）；
/// 3. `RequestBody` 写者只能在 PostBody；
/// 4. `(kind, instance)` 全局唯一。
pub fn assemble(mut steps: Vec<Step>) -> Result<Pipeline, String> {
    // 第 0 校验：Step 身份 kind 与行为体 kind 不等即整次拒绝，点名双方。
    for step in &steps {
        let trait_kind = step.capability.kind();
        if step.id.kind.as_ref() != trait_kind {
            return Err(format!(
                "capability {} kind mismatch: step id kind {:?} != capability kind {:?}",
                step.id, step.id.kind, trait_kind
            ));
        }
    }
    // 规则 4：身份唯一（排序前查，错误与输入序无关地确定）。
    for (i, a) in steps.iter().enumerate() {
        for b in &steps[i + 1..] {
            if a.id.kind == b.id.kind && a.id.instance == b.id.instance {
                return Err(format!(
                    "duplicate capability id {}: (kind, instance) must be unique",
                    a.id
                ));
            }
        }
    }
    // 以值形式收集 (id, anchor, claim) 再做规则 1-3（声明数小，物化无妨）。
    #[allow(clippy::type_complexity)]
    let mut owned: Vec<(CapabilityId, Anchor, WriteClaim)> = Vec::new();
    for step in &steps {
        for claim in step.capability.writes().claims() {
            owned.push((step.id.clone(), step.anchor(), claim.clone()));
        }
    }
    // 规则 3：RequestBody 写者须 PostBody。
    for (id, anchor, claim) in &owned {
        if claim.field == Field::RequestBody && *anchor != Anchor::PostBody {
            return Err(format!(
                "capability {id} declares request_body write at {anchor:?}: request_body writers must be PostBody (after the io stage)"
            ));
        }
    }
    // 规则 1：独占存储不得有第二个声明（无论哪一方独占、无论输入序）。
    // 取全量成对比较（i<j 任一方独占即冲突）而非先按执行序排序再单向扫：
    // 校验在排序前做、错误点名沿用输入序的首次成对命中；排序后再扫会把
    // 「声明在先者」误读成冲突的先手方，且要多搬一遍排序到校验面（A1）。
    for (i, (id_a, _, claim_a)) in owned.iter().enumerate() {
        for (id_b, _, claim_b) in &owned[i + 1..] {
            if claim_a.field.storage() == claim_b.field.storage()
                && (claim_a.field.exclusive() || claim_b.field.exclusive())
            {
                // 错误文本仍以独占方为先，与旧的单向扫命中时的点名序一致。
                let (id_exclusive, id_other) = if claim_a.field.exclusive() {
                    (id_a, id_b)
                } else {
                    (id_b, id_a)
                };
                return Err(format!(
                    "capability {id_exclusive} declares exclusive {} but capability {id_other} also claims it",
                    claim_a.field.storage().name()
                ));
            }
        }
    }
    // 规则 2：同 (Storage, key) 多声明必须全 Append。
    for (i, (id_a, _, claim_a)) in owned.iter().enumerate() {
        for (id_b, _, claim_b) in &owned[i + 1..] {
            if claim_a.field.storage() == claim_b.field.storage()
                && claim_a.key == claim_b.key
                && (claim_a.mode != Mode::Append || claim_b.mode != Mode::Append)
            {
                return Err(format!(
                    "capabilities {id_a} and {id_b} both claim {} key {:?} with a Replace: same-key claims must all be Append",
                    claim_a.field.storage().name(),
                    claim_a.key,
                ));
            }
        }
    }
    steps.sort_by_key(|step| (step.anchor().ord(), step.seq));
    Ok(Pipeline { steps })
}

pub(crate) fn seed_target(cfg: &CompiledConfig, host: &str, port: u16) -> ConnectTarget {
    let mut target = ConnectTarget::seed(host, port);
    target.chained_proxy = cfg.upstream.as_ref().map(|upstream| ProxySpec {
        host: upstream.host.clone(),
        port: upstream.port,
        auth: upstream.has_auth().then(|| ProxyAuth {
            user: upstream.user.clone().unwrap_or_default(),
            password: upstream.password.clone().unwrap_or_default(),
        }),
    });
    target
}

/// 请求路径原样提取：absolute-URI 取其 path（含 query），origin-form 原样，
/// 其余形态补 `/` 前缀（自 engine::serve_request 迁入，逐字不变）。
pub(crate) fn origin_path(head: &Message) -> String {
    let uri = head.uri().unwrap_or("/");
    if let Some((_, _, path)) = crate::http::parse_absolute_http_uri(uri) {
        return path;
    }
    if uri.starts_with('/') {
        return uri.to_string();
    }
    format!("/{uri}")
}

/// 目标视图：不含 chained_proxy.auth 明文，凭据只给布尔（凭据只进不出）。
#[derive(Debug, Clone, PartialEq)]
pub struct TargetView {
    pub host: String,
    pub port: u16,
    pub resolved_addr: Option<SocketAddr>,
    pub has_chained_proxy: bool,
    pub chained_proxy_host: Option<String>,
    pub chained_proxy_port: Option<u16>,
    pub has_chained_auth: bool,
}

/// 目标改写意图：只表达「要改什么」，不携带任何凭据（写侧与读侧对称）。
#[derive(Debug, Clone, Copy)]
pub struct TargetPatch {
    /// Some(v) = 设为 v；Some(None) = 清空回 DNS；None = 不动。
    pub resolved_addr: Option<Option<SocketAddr>>,
}

/// 每请求上下文：只读面供固定位置与步读取，可写槽位一律 `Arc<T>`
/// （写 = 构造新值换 Arc；快照/回滚 = Arc clone/换回，O(1)）。
///
/// **io 不进 ctx**：runner 以泛型 `W` 持有 `&mut BufReader<W>`，只在
/// io 阶段（read_body）与终结器（terminal/exchange）时与 ctx 并行借用——
/// `head` 在构造期移入 `Arc<Message>`，exchange 的请求头转发读它，
/// 请求行/路径读 [`RequestCtx::method`]/[`RequestCtx::path`] 视图。
pub struct RequestCtx<'a> {
    cfg: Arc<CompiledConfig>,
    shared: &'a Shared,
    origin: &'a RequestOrigin,
    pub request_id: u64,
    pub started_ms: u64,
    pub clock: Instant,
    pub seed_addr: Option<SocketAddr>,
    pub authority: String,
    pub keep_alive: bool,

    method: Arc<str>,
    path: Arc<str>,
    head: Arc<Message>,
    target: Arc<ConnectTarget>,
    tls_policy: Arc<TlsPolicy>,
    body: Arc<[u8]>,
    body_read: bool,

    active: WriteSet,
    active_id: CapabilityId,
}

/// 步快照：六槽 Arc 克隆（O(1)，与 body 大小无关）。
pub(crate) struct Snapshot {
    method: Arc<str>,
    path: Arc<str>,
    head: Arc<Message>,
    target: Arc<ConnectTarget>,
    tls_policy: Arc<TlsPolicy>,
    body: Arc<[u8]>,
    body_read: bool,
}

impl<'a> RequestCtx<'a> {
    /// 构造期播种（不会失败）：method 大写、path 原样提取、target 经
    /// [`seed_target`] 播种、tls_policy 初值 Verify、body 空且未读。
    pub(crate) fn new(
        shared: &'a Shared,
        cfg: Arc<CompiledConfig>,
        head: Message,
        origin: &'a RequestOrigin,
    ) -> Self {
        let method: Arc<str> =
            Arc::from(head.method().unwrap_or("GET").to_ascii_uppercase().as_str());
        let path: Arc<str> = Arc::from(origin_path(&head).as_str());
        let keep_alive = !head
            .header("connection")
            .is_some_and(|value| value.to_ascii_lowercase().contains("close"));
        let target = seed_target(&cfg, &origin.host, origin.port);
        let seed_addr = target.resolved_addr;
        let authority = format!("{}:{}", origin.host, origin.port);
        RequestCtx {
            cfg,
            shared,
            origin,
            request_id: shared.trajectory.next_request_id(),
            started_ms: crate::engine::unix_ms(),
            clock: Instant::now(),
            seed_addr,
            authority,
            keep_alive,
            method,
            path,
            head: Arc::new(head),
            target: Arc::new(target),
            tls_policy: Arc::new(TlsPolicy::Verify),
            body: Arc::from([] as [u8; 0]),
            body_read: false,
            active: WriteSet::empty(),
            active_id: CapabilityId::builtin(""),
        }
    }

    // ── 读视图（全部经视图，不交出引擎内部类型）──
    pub fn method(&self) -> &str {
        &self.method
    }

    pub fn path(&self) -> &str {
        &self.path
    }

    pub fn authority(&self) -> &str {
        &self.authority
    }

    /// 头值读：红名单（proxy-authorization，D20）恒 None；其余按小写名查。
    #[allow(dead_code)]
    pub fn header(&self, name: &str) -> Option<&str> {
        if name.eq_ignore_ascii_case("proxy-authorization") {
            return None;
        }
        self.head.header(&name.to_lowercase())
    }

    /// 头存在性：红名单头存在性仍可见，只是值不可见。
    #[allow(dead_code)]
    pub fn has_header(&self, name: &str) -> bool {
        self.head.header(&name.to_lowercase()).is_some()
    }

    pub fn target(&self) -> TargetView {
        let target = &*self.target;
        TargetView {
            host: target.host.clone(),
            port: target.port,
            resolved_addr: target.resolved_addr,
            has_chained_proxy: target.chained_proxy.is_some(),
            chained_proxy_host: target
                .chained_proxy
                .as_ref()
                .map(|proxy| proxy.host.clone()),
            chained_proxy_port: target.chained_proxy.as_ref().map(|proxy| proxy.port),
            has_chained_auth: target
                .chained_proxy
                .as_ref()
                .is_some_and(|proxy| proxy.auth.is_some()),
        }
    }

    pub fn tls_policy(&self) -> TlsPolicy {
        *self.tls_policy
    }

    /// io 阶段之前 body 未读，返回 None（不是空体）。
    pub fn request_body(&self) -> Option<&[u8]> {
        if self.body_read {
            Some(&self.body)
        } else {
            None
        }
    }

    // ── 写方法（逐个校验 active 写集；未声明 → Err(UndeclaredWrite)）──
    fn require(&self, field: Field) -> Result<(), UndeclaredWrite> {
        if self
            .active
            .claims()
            .iter()
            .any(|claim| claim.field == field)
        {
            Ok(())
        } else {
            Err(UndeclaredWrite {
                field: field.name(),
            })
        }
    }

    fn require_keyed(&self, field: Field, key: &str) -> Result<(), UndeclaredWrite> {
        // 只有 header 名小写化；QueryParam 键大小写敏感（裁决 9）。
        let key = if field == Field::Header {
            key.to_lowercase()
        } else {
            key.to_string()
        };
        let declared = self.active.claims().iter().any(|claim| {
            claim.field == field && claim.key.as_ref().is_none_or(|declared| declared == &key)
        });
        if declared {
            Ok(())
        } else {
            Err(UndeclaredWrite {
                field: field.name(),
            })
        }
    }

    #[allow(dead_code)]
    pub fn set_method(&mut self, value: &str) -> Result<(), UndeclaredWrite> {
        self.require(Field::Method)?;
        self.method = Arc::from(value);
        Ok(())
    }

    #[allow(dead_code)]
    pub fn set_path(&mut self, value: &str) -> Result<(), UndeclaredWrite> {
        self.require(Field::Path)?;
        self.path = Arc::from(value);
        Ok(())
    }

    // P1 扩展步的写面：P0 内置步不调用，按片加 allow 直到首个调用方落地。
    #[allow(dead_code)]
    pub fn set_query_param(&mut self, key: &str, value: &str) -> Result<(), UndeclaredWrite> {
        self.require_keyed(Field::QueryParam, key)?;
        self.path = Arc::from(rewrite_query(&self.path, QueryOp::Set(key, value)).as_str());
        Ok(())
    }

    #[allow(dead_code)]
    pub fn append_query_param(&mut self, key: &str, value: &str) -> Result<(), UndeclaredWrite> {
        self.require_keyed(Field::QueryParam, key)?;
        self.path = Arc::from(rewrite_query(&self.path, QueryOp::Append(key, value)).as_str());
        Ok(())
    }

    #[allow(dead_code)]
    pub fn remove_query_param(&mut self, key: &str) -> Result<(), UndeclaredWrite> {
        self.require_keyed(Field::QueryParam, key)?;
        self.path = Arc::from(rewrite_query(&self.path, QueryOp::Remove(key)).as_str());
        Ok(())
    }

    #[allow(dead_code)]
    pub fn set_header(&mut self, name: &str, value: &str) -> Result<(), UndeclaredWrite> {
        self.require_keyed(Field::Header, name)?;
        let key = name.to_lowercase();
        self.mutate_head(|headers| {
            let mut replaced = false;
            headers.retain(|(existing, _)| {
                if existing == &key {
                    let keep = !replaced;
                    replaced = true;
                    keep
                } else {
                    true
                }
            });
            if replaced {
                for slot in headers.iter_mut() {
                    if slot.0 == key {
                        slot.1 = value.to_string();
                        break;
                    }
                }
            } else {
                headers.push((key.clone(), value.to_string()));
            }
        });
        Ok(())
    }

    #[allow(dead_code)]
    pub fn append_header(&mut self, name: &str, value: &str) -> Result<(), UndeclaredWrite> {
        self.require_keyed(Field::Header, name)?;
        let key = name.to_lowercase();
        self.mutate_head(move |headers| headers.push((key, value.to_string())));
        Ok(())
    }

    #[allow(dead_code)]
    pub fn remove_header(&mut self, name: &str) -> Result<(), UndeclaredWrite> {
        self.require_keyed(Field::Header, name)?;
        let key = name.to_lowercase();
        self.mutate_head(move |headers| headers.retain(|(existing, _)| existing != &key));
        Ok(())
    }

    /// 只按 [`TargetPatch`] 改地址意图修订目标；其余字段（凭据在内）不动。
    pub fn set_target(&mut self, patch: TargetPatch) -> Result<(), UndeclaredWrite> {
        self.require(Field::Target)?;
        if let Some(resolved_addr) = patch.resolved_addr {
            let mut target = (*self.target).clone();
            target.resolved_addr = resolved_addr;
            self.target = Arc::new(target);
        }
        Ok(())
    }

    pub fn set_tls_policy(&mut self, policy: TlsPolicy) -> Result<(), UndeclaredWrite> {
        self.require(Field::TlsPolicy)?;
        self.tls_policy = Arc::new(policy);
        Ok(())
    }

    #[allow(dead_code)]
    pub fn set_request_body(&mut self, body: &[u8]) -> Result<(), UndeclaredWrite> {
        self.require(Field::RequestBody)?;
        self.body = Arc::from(body);
        self.body_read = true;
        Ok(())
    }

    fn mutate_head(&mut self, edit: impl FnOnce(&mut Vec<(String, String)>)) {
        let mut head = (*self.head).clone();
        edit(&mut head.headers);
        self.head = Arc::new(head);
    }

    // ── runner 维护（仅 runner 调用，步不可见）──
    // ── crate 内固定位置/步的只读接缝（runner 与 layers 用）──
    pub(crate) fn cfg(&self) -> &Arc<CompiledConfig> {
        &self.cfg
    }

    pub(crate) fn shared(&self) -> &'a Shared {
        self.shared
    }

    pub(crate) fn origin(&self) -> &'a RequestOrigin {
        self.origin
    }

    pub(crate) fn head(&self) -> &Message {
        &self.head
    }

    pub(crate) fn trajectory(&self) -> &Arc<crate::trajectory::TrajectoryRecorder> {
        &self.shared.trajectory
    }

    /// target 槽裸值（HostsRewrite 步克隆修订用；能力面不见此类型）。
    pub(crate) fn target_arc(&self) -> &Arc<ConnectTarget> {
        &self.target
    }

    pub(crate) fn enter(&mut self, id: CapabilityId, claims: WriteSet) {
        self.active_id = id;
        self.active = claims;
    }

    #[allow(dead_code)]
    pub(crate) fn clear_active(&mut self) {
        self.active = WriteSet::empty();
        self.active_id = CapabilityId::builtin("");
    }

    #[allow(dead_code)]
    pub(crate) fn active_id(&self) -> &CapabilityId {
        &self.active_id
    }

    pub(crate) fn snapshot(&self) -> Snapshot {
        Snapshot {
            method: self.method.clone(),
            path: self.path.clone(),
            head: self.head.clone(),
            target: self.target.clone(),
            tls_policy: self.tls_policy.clone(),
            body: self.body.clone(),
            body_read: self.body_read,
        }
    }

    /// 全槽回滚到步快照（裁决 5）：本步的一切写入（含绕过写方法的直写）
    /// 一并撤销；前序步的写入已在快照内，保留不受影响（按步回滚）。
    pub(crate) fn restore(&mut self, snapshot: &Snapshot) {
        self.method = snapshot.method.clone();
        self.path = snapshot.path.clone();
        self.head = snapshot.head.clone();
        self.target = snapshot.target.clone();
        self.tls_policy = snapshot.tls_policy.clone();
        self.body = snapshot.body.clone();
        self.body_read = snapshot.body_read;
    }

    /// 指针校验：未声明槽位 Arc 必须与快照同一对象（绕过写方法换槽即被抓）。
    pub(crate) fn verify_untouched(
        &self,
        snapshot: &Snapshot,
        claims: &WriteSet,
    ) -> Result<(), String> {
        let declared = claims.storages();
        let mut violated: Vec<&'static str> = Vec::new();
        let check = |storage: Storage, untouched: bool, violated: &mut Vec<&'static str>| {
            if !declared.contains(&storage) && !untouched {
                violated.push(storage.name());
            }
        };
        check(
            Storage::Method,
            Arc::ptr_eq(&snapshot.method, &self.method),
            &mut violated,
        );
        check(
            Storage::Path,
            Arc::ptr_eq(&snapshot.path, &self.path),
            &mut violated,
        );
        check(
            Storage::Head,
            Arc::ptr_eq(&snapshot.head, &self.head),
            &mut violated,
        );
        check(
            Storage::Target,
            Arc::ptr_eq(&snapshot.target, &self.target),
            &mut violated,
        );
        check(
            Storage::TlsPolicy,
            Arc::ptr_eq(&snapshot.tls_policy, &self.tls_policy),
            &mut violated,
        );
        check(
            Storage::Body,
            Arc::ptr_eq(&snapshot.body, &self.body),
            &mut violated,
        );
        if violated.is_empty() {
            Ok(())
        } else {
            Err(format!(
                "slots written without declaration: {}",
                violated.join(",")
            ))
        }
    }
}

enum QueryOp<'a> {
    Set(&'a str, &'a str),
    Append(&'a str, &'a str),
    Remove(&'a str),
}

/// query 重渲染：未改动的参数按原序原字节保留；Set 先删同名段再把新段
/// 追加在末尾（改动/新增按调用序在末尾）；Append 直接追加。键按原字节
/// 比较，不解码、不转码。
fn rewrite_query(path: &str, op: QueryOp<'_>) -> String {
    let (base, segments): (&str, Vec<String>) = match path.split_once('?') {
        Some((base, query)) => (base, query.split('&').map(str::to_string).collect()),
        None => (path, Vec::new()),
    };
    let had_query = path.contains('?');
    fn key_of(segment: &str) -> &str {
        segment.split('=').next().unwrap_or(segment)
    }
    let mut segments = segments;
    match op {
        QueryOp::Set(key, value) => {
            segments.retain(|segment| key_of(segment) != key);
            segments.push(format!("{key}={value}"));
        }
        QueryOp::Append(key, value) => segments.push(format!("{key}={value}")),
        QueryOp::Remove(key) => segments.retain(|segment| key_of(segment) != key),
    }
    if segments.is_empty() && !had_query {
        base.to_string()
    } else {
        format!("{base}?{}", segments.join("&"))
    }
}

// ════════════════════════════════════════════════════════════════
// runner（P0-8）：六固定位置 + run_step_inbound 四件 + 固定 payload 表。
// 未接线（P0-9 才把 serve_request 改薄包装调 run_request）。
// ════════════════════════════════════════════════════════════════

use envboard_events::DataEvent as TrajectoryEvent;
use tokio::io::{AsyncRead, AsyncWrite, AsyncWriteExt, BufReader};

pub(crate) const SPAN_BEGIN: &str = "@span-begin";
pub(crate) const AUTH_CHECK: &str = "@auth-check";
pub(crate) const READ_BODY: &str = "@io-body";
pub(crate) const TERMINAL: &str = "@terminal";
pub(crate) const SPAN_FINALIZE: &str = "@span-finalize";
pub(crate) const FINALIZE: &str = "@finalize";

fn fixed_id(kind: &str) -> CapabilityId {
    CapabilityId {
        kind: Arc::from(kind),
        instance: Arc::from(""),
    }
}

#[allow(clippy::too_many_arguments)]
fn emit_step(
    ctx: &RequestCtx<'_>,
    id: &CapabilityId,
    phase: &str,
    verdict: &str,
    duration_ms: u64,
    writes: &[&str],
    detail: Option<&str>,
) {
    // detail 恒含键（无详情为 null，设计 §4.8 示例定版）。
    let payload = serde_json::json!({
        "request_id": ctx.request_id,
        "capability": { "kind": id.kind.as_ref(), "instance": id.instance.as_ref() },
        "phase": phase,
        "verdict": verdict,
        "duration_ms": duration_ms,
        "writes": writes,
        "detail": detail.map_or(serde_json::Value::Null, |d| serde_json::Value::String(d.to_string())),
    });
    ctx.trajectory().record(TrajectoryEvent::Custom {
        kind: "pipeline/step".to_string(),
        payload,
    });
}

/// 固定位置发射（kind 已带 @ 前缀、instance 恒 ""）。前五 inbound、
/// finalize outbound；verdict 由调用点按表填。
fn emit_fixed(
    ctx: &RequestCtx<'_>,
    kind: &str,
    phase: &str,
    verdict: &str,
    started: Instant,
    writes: &[&str],
    detail: Option<&str>,
) {
    emit_step(
        ctx,
        &fixed_id(kind),
        phase,
        verdict,
        started.elapsed().as_millis() as u64,
        writes,
        detail,
    );
}

/// span_begin：RequestStart 恒先行（insecure 先记 false，判定在 TlsPolicy 步后补发）。
fn span_begin(ctx: &RequestCtx<'_>) {
    let started = Instant::now();
    ctx.trajectory().record(TrajectoryEvent::RequestStart {
        request_id: ctx.request_id,
        method: ctx.method().to_string(),
        authority: ctx.authority().to_string(),
        path: ctx.path().to_string(),
        sni: ctx.origin().sni.clone(),
        insecure: false,
    });
    emit_fixed(ctx, SPAN_BEGIN, "inbound", "continue", started, &[], None);
}

/// auth_check：直读 ctx.head 原头走凭据复查（内层门接管）。拒 →
/// Rejected{407, Challenge} + short_circuit 轨迹；过 → continue。
fn auth_check(ctx: &RequestCtx<'_>) -> Result<(), Reject> {
    let started = Instant::now();
    if ctx.cfg().auth_required() && !crate::engine::credentials_ok(ctx.cfg(), ctx.head()) {
        emit_fixed(
            ctx,
            AUTH_CHECK,
            "inbound",
            "short_circuit",
            started,
            &[],
            None,
        );
        return Err(Reject {
            status: 407,
            body: RejectBody::Challenge,
        });
    }
    emit_fixed(ctx, AUTH_CHECK, "inbound", "continue", started, &[], None);
    Ok(())
}

/// PreTarget 步序后统一发射 RequestUpstream（+ tls/insecure Custom 紧随）。
fn emit_upstream(ctx: &RequestCtx<'_>) {
    let view = ctx.target();
    let address_text = layers::address_text_of(&view);
    let rewritten = ctx.seed_addr != view.resolved_addr;
    ctx.trajectory().record(TrajectoryEvent::RequestUpstream {
        request_id: ctx.request_id,
        resolved_addr: address_text,
        rewritten,
    });
    if ctx.tls_policy() == TlsPolicy::Insecure {
        ctx.trajectory().record(TrajectoryEvent::Custom {
            kind: "tls/insecure".to_string(),
            payload: serde_json::json!({ "request_id": ctx.request_id }),
        });
    }
}

/// io 阶段：请求体分帧读取。 framing 错/read_body Err 全转 Fault{status,
/// reason 逐字}（408 是唯一生产者：整体超时）；成功后发 RequestBody。
/// 三路早返回并入 span_finalize 终局（status/reason 同源）。
async fn read_body_stage<W: AsyncRead + AsyncWrite + Unpin>(
    ctx: &mut RequestCtx<'_>,
    io: &mut BufReader<W>,
) -> Result<(), Fault> {
    read_body_stage_with(ctx, io, crate::engine::BODY_READ_TIMEOUT).await
}

/// 注入面：超时预算由调用方给（生产者传 BODY_READ_TIMEOUT，408 测试传短预算）。
async fn read_body_stage_with<W: AsyncRead + AsyncWrite + Unpin>(
    ctx: &mut RequestCtx<'_>,
    io: &mut BufReader<W>,
    timeout: Duration,
) -> Result<(), Fault> {
    let started = Instant::now();
    let framing = match crate::http::request_framing(ctx.method(), ctx.head()) {
        Ok(framing) => framing,
        Err(error) => {
            let fault = Fault::new(error.status(), error.reason());
            emit_fixed(
                ctx,
                READ_BODY,
                "inbound",
                "error",
                started,
                &["request_body"],
                Some(&fault.reason),
            );
            return Err(fault);
        }
    };
    let max = ctx.cfg().max_buffered_body;
    match tokio::time::timeout(timeout, crate::http::read_body(io, framing, max)).await {
        Err(_) => {
            let fault = Fault::new(408, "request body read timed out");
            emit_fixed(
                ctx,
                READ_BODY,
                "inbound",
                "error",
                started,
                &["request_body"],
                Some(&fault.reason),
            );
            Err(fault)
        }
        Ok(Err(error)) => {
            let fault = Fault::new(error.status(), error.reason());
            emit_fixed(
                ctx,
                READ_BODY,
                "inbound",
                "error",
                started,
                &["request_body"],
                Some(&fault.reason),
            );
            Err(fault)
        }
        Ok(Ok(body)) => {
            ctx.body = Arc::from(body.as_slice());
            ctx.body_read = true;
            ctx.trajectory().record(TrajectoryEvent::RequestBody {
                request_id: ctx.request_id,
                bytes: body.len() as u64,
            });
            emit_fixed(
                ctx,
                READ_BODY,
                "inbound",
                "continue",
                started,
                &["request_body"],
                None,
            );
            Ok(())
        }
    }
}

/// terminal：建连 → path/auth 推导 → exchange。connect/exchange 的 Err
/// （String reason）→ Fault{502, reason 逐字}；Tunneled/Forwarded → Outcome。
/// 转发视图组装（复用成员的来源，跨模块契约在此钉死）：
/// status/headers/body 逐字来自 exchange 的 ForwardedResponse 三成员
/// （headers 已是 forward_response_headers 的脱敏结果）；
/// request_body/response_bytes 在 span_finalize 从 ctx.body 与 view.body.bytes 取。
async fn terminal_stage<W: AsyncRead + AsyncWrite + Unpin>(
    ctx: &mut RequestCtx<'_>,
    io: &mut BufReader<W>,
) -> Result<Outcome, Fault> {
    let started = Instant::now();
    match terminal_inner(ctx, io).await {
        Ok(outcome) => {
            emit_fixed(ctx, TERMINAL, "inbound", "continue", started, &[], None);
            Ok(outcome)
        }
        Err(fault) => {
            emit_fixed(
                ctx,
                TERMINAL,
                "inbound",
                "error",
                started,
                &[],
                Some(&fault.reason),
            );
            Err(fault)
        }
    }
}

async fn terminal_inner<W: AsyncRead + AsyncWrite + Unpin>(
    ctx: &mut RequestCtx<'_>,
    io: &mut BufReader<W>,
) -> Result<Outcome, Fault> {
    let target = (*ctx.target_arc()).clone();
    let upstream = crate::engine::connect_upstream(
        ctx.shared(),
        &target,
        ctx.tls_policy(),
        ctx.origin().with_tls,
    )
    .await
    .map_err(|reason| Fault::new(502, reason))?;
    let upstream_path = if target.chained_proxy.is_some() && !ctx.origin().with_tls {
        format!("http://{}{}", ctx.authority(), ctx.path())
    } else {
        ctx.path().to_string()
    };
    let chained_auth = if !ctx.origin().with_tls {
        target
            .chained_proxy
            .as_ref()
            .and_then(|proxy| proxy.auth.as_ref())
    } else {
        None
    };
    // ExchangeRequest 借用期：method/path 先物化 String 避开 ctx 双借。
    let method = ctx.method().to_string();
    let request_body: Vec<u8> = ctx.body.to_vec();
    let request = crate::engine::ExchangeRequest {
        head: ctx.head(),
        method: &method,
        path: &upstream_path,
        request_body: &request_body,
        chained_auth,
        limits: crate::http::ResponseLimits {
            max_buffered_body: ctx.cfg().max_buffered_body,
            preview_limit: crate::capture::CAPTURE_BODY_LIMIT,
            timeouts: crate::http::ResponseTimeouts {
                head: crate::engine::RESPONSE_HEAD_TIMEOUT,
                body_idle: crate::engine::RESPONSE_IDLE_TIMEOUT,
            },
        },
    };
    match crate::engine::exchange(io, upstream, request).await {
        Err(reason) => Err(Fault::new(502, reason)),
        Ok(crate::engine::Exchange::Tunneled) => Ok(Outcome::Tunneled),
        Ok(crate::engine::Exchange::Forwarded(forwarded)) => {
            Ok(Outcome::Forwarded(ForwardedResponseView {
                status: forwarded.status,
                headers: forwarded.headers,
                body: forwarded.body,
            }))
        }
    }
}

/// span_finalize：ResponseHead（仅 Forwarded，且在出站逆序链之后）→
/// LogRecord → RequestEnd，逐字段来源：
/// - method/path/authority/timestamp/duration 来自 ctx 已定版字段；
/// - request_bytes = ctx.body 长度（body 阶段 Fault 时 body 未读、数 0）；
/// - response_bytes = view.body.bytes（Forwarded）/ 0（其余）；
/// - rewritten = seed_addr != ctx.target().resolved_addr；
/// - insecure = ctx.tls_policy() == Insecure；
/// - status/error 按出口：Forwarded→view.status/None，Tunneled→101/None，
///   Rejected→reject.status/None（D6：407 终局 error None），
///   Fault→fault.status/Some(reason)（D1：帧错误同此）。
fn span_finalize(ctx: &RequestCtx<'_>, result: &Result<Outcome, Fault>) {
    let started = Instant::now();
    let (status, response_bytes, error) = match result {
        Ok(Outcome::Forwarded(view)) => {
            ctx.trajectory().record(TrajectoryEvent::ResponseHead {
                request_id: ctx.request_id,
                status: view.status,
                bytes: view.body.bytes,
            });
            (view.status, view.body.bytes, None)
        }
        Ok(Outcome::Tunneled) => (101, 0, None),
        Ok(Outcome::Rejected(reject)) => (reject.status, 0, None),
        Ok(Outcome::Pending) => (502, 0, Some("pending outcome in span_finalize".to_string())),
        Err(fault) => (fault.status, 0, Some(fault.reason.clone())),
    };
    let view = ctx.target();
    let event = crate::request_log::LogRecord {
        timestamp_unix_ms: ctx.started_ms,
        method: ctx.method().to_string(),
        authority: ctx.authority().to_string(),
        path: ctx.path().to_string(),
        status,
        request_bytes: if ctx.body_read { ctx.body.len() } else { 0 },
        response_bytes,
        duration_ms: ctx.clock.elapsed().as_millis() as u64,
        rewritten: ctx.seed_addr != view.resolved_addr,
        insecure: ctx.tls_policy() == TlsPolicy::Insecure,
        error,
    };
    let log_error = event.error.clone();
    event.emit(&ctx.shared().log_writer);
    ctx.trajectory().record(TrajectoryEvent::RequestEnd {
        request_id: ctx.request_id,
        duration_ms: ctx.clock.elapsed().as_millis() as u64,
        error: log_error,
    });
    emit_fixed(
        ctx,
        SPAN_FINALIZE,
        "inbound",
        "continue",
        started,
        &[],
        None,
    );
}

/// finalize：单点写出。Rejected{407,Challenge} 直写 auth::challenge() 原字节
/// （含 Proxy-Authenticate 头，绝不走 write_status）；其他 Rejected →
/// write_status；Fault → write_status(status, reason) 单点。
async fn finalize<W: AsyncRead + AsyncWrite + Unpin>(
    io: &mut BufReader<W>,
    ctx: &RequestCtx<'_>,
    result: &Result<Outcome, Fault>,
) {
    let started = Instant::now();
    let mut verdict = "continue";
    match result {
        Ok(Outcome::Rejected(Reject {
            status: 407,
            body: RejectBody::Challenge,
        })) => {
            if io
                .get_mut()
                .write_all(crate::auth::challenge())
                .await
                .is_err()
            {
                verdict = "error";
            }
        }
        Ok(Outcome::Rejected(Reject {
            status,
            body: RejectBody::Status(reason),
        })) => {
            if crate::engine::write_status(io.get_mut(), *status, reason)
                .await
                .is_err()
            {
                verdict = "error";
            }
        }
        Ok(_) => {}
        Err(fault) => {
            if crate::engine::write_status(io.get_mut(), fault.status, &fault.reason)
                .await
                .is_err()
            {
                verdict = "error";
            }
        }
    }
    emit_fixed(ctx, FINALIZE, "outbound", verdict, started, &[], None);
}

/// close_decision（非位置，不发轨迹）：复刻现 `close_after || !keep_alive`
/// 与短路关连接语义。Tunneled 恒关（透传已耗尽连接）；Rejected/Fault 恒关
/// （write_status 自带 Connection: close）；Forwarded 看 connection_close。
fn close_decision(ctx: &RequestCtx<'_>, result: &Result<Outcome, Fault>) -> bool {
    match result {
        Ok(Outcome::Forwarded(view)) => view.body.connection_close || !ctx.keep_alive,
        Ok(Outcome::Tunneled) => true,
        Ok(_) => true,
        Err(_) => true,
    }
}

/// run_step_inbound 四件：enter → snapshot → timeout 包裹（仅 inbound
/// on_request）→ on_request → verify_untouched；违规/超时/Err 按步的
/// error_policy 处置（Fail→Fault，Skip→回滚继续）。Skip 成功记 skipped、
/// Fail 错误记 error、超时恒 timeout、校验违规记 write_violation。
pub(crate) async fn run_step_inbound(
    step: &Step,
    ctx: &mut RequestCtx<'_>,
) -> Result<Control, Fault> {
    let id = step.id.clone();
    let claims = step.writes();
    let policy = step.capability.error_policy();
    let started = Instant::now();
    ctx.enter(id.clone(), claims.clone());
    let snapshot = ctx.snapshot();
    let outcome: Result<Control, Fault> = match step.budget_ms {
        Some(limit) => match tokio::time::timeout(limit, step.capability.on_request(ctx)).await {
            Ok(result) => result,
            Err(_) => Err(Fault::timeout(&id)),
        },
        None => step.capability.on_request(ctx).await,
    };
    let is_timeout =
        matches!(&outcome, Err(fault) if fault.reason.starts_with("pipeline step timeout"));
    let verify = match &outcome {
        Ok(_) => ctx.verify_untouched(&snapshot, &claims),
        Err(_) => Ok(()),
    };
    let duration = started.elapsed().as_millis() as u64;
    let writes = claims.field_names();
    match (outcome, verify) {
        (Ok(control), Ok(())) => {
            ctx.clear_active();
            match &control {
                Control::Continue => {
                    emit_step(ctx, &id, "inbound", "continue", duration, &writes, None);
                    Ok(control)
                }
                Control::ShortCircuit(_) => {
                    emit_step(
                        ctx,
                        &id,
                        "inbound",
                        "short_circuit",
                        duration,
                        &writes,
                        None,
                    );
                    Ok(control)
                }
            }
        }
        (Ok(_), Err(violation)) => {
            ctx.restore(&snapshot);
            ctx.clear_active();
            let fault = Fault::write_violation(&id, &violation);
            match policy {
                OnError::Fail => {
                    emit_step(
                        ctx,
                        &id,
                        "inbound",
                        "write_violation",
                        duration,
                        &writes,
                        Some(&fault.reason),
                    );
                    Err(fault)
                }
                OnError::Skip => {
                    emit_step(
                        ctx,
                        &id,
                        "inbound",
                        "write_violation",
                        duration,
                        &writes,
                        Some(&fault.reason),
                    );
                    Ok(Control::Continue)
                }
            }
        }
        (Err(fault), _) => {
            let timed_out = is_timeout;
            ctx.restore(&snapshot);
            ctx.clear_active();
            match policy {
                OnError::Fail => {
                    let verdict = if timed_out { "timeout" } else { "error" };
                    emit_step(
                        ctx,
                        &id,
                        "inbound",
                        verdict,
                        duration,
                        &writes,
                        Some(&fault.reason),
                    );
                    Err(fault)
                }
                OnError::Skip => {
                    let verdict = if timed_out { "timeout" } else { "skipped" };
                    emit_step(
                        ctx,
                        &id,
                        "inbound",
                        verdict,
                        duration,
                        &writes,
                        Some(&fault.reason),
                    );
                    Ok(Control::Continue)
                }
            }
        }
    }
}

/// 出站（逆序）：已 entered 步收 on_response(Outcome)/on_error(Fault)，
/// 不吃 budget；抛错只记轨迹（verdict=error）不翻转已成功的事实。
async fn run_step_outbound(step: &Step, ctx: &mut RequestCtx<'_>, outcome: &Outcome) {
    let started = Instant::now();
    let writes = step.writes().field_names();
    match step.capability.on_response(ctx, outcome).await {
        Ok(()) => emit_step(
            ctx,
            &step.id,
            "outbound",
            "observed",
            started.elapsed().as_millis() as u64,
            &writes,
            None,
        ),
        Err(fault) => emit_step(
            ctx,
            &step.id,
            "outbound",
            "error",
            started.elapsed().as_millis() as u64,
            &writes,
            Some(&fault.reason),
        ),
    }
}

async fn run_step_error(step: &Step, ctx: &mut RequestCtx<'_>, fault: &Fault) {
    let started = Instant::now();
    let writes = step.writes().field_names();
    match step.capability.on_error(ctx, fault).await {
        Ok(()) => emit_step(
            ctx,
            &step.id,
            "outbound",
            "observed",
            started.elapsed().as_millis() as u64,
            &writes,
            None,
        ),
        Err(error) => emit_step(
            ctx,
            &step.id,
            "outbound",
            "error",
            started.elapsed().as_millis() as u64,
            &writes,
            Some(&error.reason),
        ),
    }
}

/// 一段入站步序跑完返回 Some(终局 result)；全 Continue 返回 None。
async fn run_steps_range(
    steps: &[Step],
    ctx: &mut RequestCtx<'_>,
    entered: &mut usize,
) -> Option<Result<Outcome, Fault>> {
    for step in steps {
        match run_step_inbound(step, ctx).await {
            Ok(Control::Continue) => *entered += 1,
            Ok(Control::ShortCircuit(reject)) => {
                *entered += 1;
                return Some(Ok(Outcome::Rejected(reject)));
            }
            Err(fault) => return Some(Err(fault)),
        }
    }
    None
}

/// 每请求 runner（= close_decision）。六固定位置 span_begin/auth_check/
/// io-body/terminal/span_finalize/finalize（close_decision 非位置）。
/// 次序（裁决定版）：span_begin → auth_check → PreTarget 步 →
/// emit_upstream(RequestUpstream + tls/insecure) → PreBody 步 → io 读体
/// (RequestBody) → PostBody 步 → terminal → 出站逆序 → span_finalize →
/// finalize → close_decision。事件序恢复 §4.7：start→upstream→body→…→end，
/// 且 body 失败时 upstream 已在先。io 固定落在最后一个 PreBody 之后、
/// 第一个 PostBody 之前（§4.3）。
pub(crate) async fn run_request<W: AsyncRead + AsyncWrite + Unpin>(
    io: &mut BufReader<W>,
    shared: &Shared,
    cfg: Arc<CompiledConfig>,
    head: Message,
    origin: &RequestOrigin,
) -> bool {
    let mut ctx = RequestCtx::new(shared, cfg, head, origin);
    let pipeline = ctx.cfg().pipeline.clone();
    let steps: Vec<Step> = pipeline.steps().to_vec();
    span_begin(&ctx);
    let mut result: Result<Outcome, Fault> = match auth_check(&ctx) {
        Ok(()) => Ok(Outcome::Pending),
        Err(reject) => Ok(Outcome::Rejected(reject)),
    };
    let mut entered = 0usize;
    let pending = |r: &Result<Outcome, Fault>| matches!(r, Ok(Outcome::Pending));
    if pending(&result) {
        let phase: Vec<Step> = steps
            .iter()
            .filter(|s| s.anchor() == Anchor::PreTarget)
            .cloned()
            .collect();
        if let Some(r) = run_steps_range(&phase, &mut ctx, &mut entered).await {
            result = r;
        }
    }
    if pending(&result) {
        emit_upstream(&ctx);
    }
    if pending(&result) {
        let phase: Vec<Step> = steps
            .iter()
            .filter(|s| s.anchor() == Anchor::PreBody)
            .cloned()
            .collect();
        if let Some(r) = run_steps_range(&phase, &mut ctx, &mut entered).await {
            result = r;
        }
    }
    if pending(&result)
        && let Err(fault) = read_body_stage(&mut ctx, io).await
    {
        result = Err(fault);
    }
    if pending(&result) {
        let phase: Vec<Step> = steps
            .iter()
            .filter(|s| s.anchor() == Anchor::PostBody)
            .cloned()
            .collect();
        if let Some(r) = run_steps_range(&phase, &mut ctx, &mut entered).await {
            result = r;
        }
    }
    if matches!(result, Ok(Outcome::Pending)) {
        result = terminal_stage(&mut ctx, io).await;
    }
    match &result {
        Ok(outcome) => {
            let entered_steps: Vec<Step> = steps[..entered].to_vec();
            for step in entered_steps.iter().rev() {
                run_step_outbound(step, &mut ctx, outcome).await;
            }
        }
        Err(fault) => {
            let entered_steps: Vec<Step> = steps[..entered].to_vec();
            let fault = fault.clone();
            for step in entered_steps.iter().rev() {
                run_step_error(step, &mut ctx, &fault).await;
            }
        }
    }
    span_finalize(&ctx, &result);
    finalize(io, &ctx, &result).await;
    close_decision(&ctx, &result)
}

#[cfg(test)]
mod tests {
    use super::*;

    struct TestCap {
        kind: String,
        writes: WriteSet,
        anchor: Anchor,
    }

    #[async_trait]
    impl Capability for TestCap {
        fn kind(&self) -> &str {
            &self.kind
        }
        fn writes(&self) -> WriteSet {
            self.writes.clone()
        }
        fn anchor(&self) -> Anchor {
            self.anchor
        }
    }

    fn step(id: CapabilityId, anchor: Anchor, seq: u32, writes: WriteSet) -> Step {
        let kind = id.kind.to_string();
        Step {
            id,
            budget_ms: None,
            seq,
            capability: Arc::new(TestCap {
                kind,
                writes,
                anchor,
            }),
        }
    }

    fn cap(kind: &'static str, instance: &'static str) -> CapabilityId {
        CapabilityId {
            kind: Arc::from(kind),
            instance: Arc::from(instance),
        }
    }

    #[test]
    fn exclusive_storage_rejects_second_claim_and_names_both() {
        let err = assemble(vec![
            step(
                cap("a", "default"),
                Anchor::PreTarget,
                0,
                WriteSet::new(vec![WriteClaim::exclusive(Field::Target)]),
            ),
            step(
                cap("b", "default"),
                Anchor::PreTarget,
                1,
                WriteSet::new(vec![WriteClaim::exclusive(Field::Target)]),
            ),
        ])
        .expect_err("second exclusive Target claim must fail");
        assert!(
            err.contains("a/default") && err.contains("b/default"),
            "{err}"
        );
    }

    #[test]
    fn exclusive_storage_rejects_append_from_other_field_on_same_storage() {
        // QueryParam 与 Path 同属 Storage::Path：Path 独占声明后不许 QueryParam 再碰。
        let err = assemble(vec![
            step(
                cap("a", "default"),
                Anchor::PreTarget,
                0,
                WriteSet::new(vec![WriteClaim::exclusive(Field::Path)]),
            ),
            step(
                cap("b", "default"),
                Anchor::PostBody,
                0,
                WriteSet::new(vec![WriteClaim::keyed(
                    Field::QueryParam,
                    "x",
                    Mode::Append,
                )]),
            ),
        ])
        .expect_err("exclusive Path must reject a second claim on Storage::Path");
        assert!(
            err.contains("a/default") && err.contains("b/default"),
            "{err}"
        );
    }

    /// A1 回归：规则 1 是设计语义「独占存储上不得有第二个声明」，必须与
    /// 输入序无关。独占者排在可组合者之后时旧实现只向高索引扫会静默放行。
    #[test]
    fn rule1_exclusive_rejection_is_order_insensitive() {
        let query_first = assemble(vec![
            step(
                cap("ext-query", "default"),
                Anchor::PreBody,
                0,
                WriteSet::new(vec![WriteClaim::keyed(
                    Field::QueryParam,
                    "x",
                    Mode::Append,
                )]),
            ),
            step(
                cap("ext-path", "default"),
                Anchor::PreBody,
                1,
                WriteSet::new(vec![WriteClaim::exclusive(Field::Path)]),
            ),
        ]);
        let err = query_first.expect_err("exclusive Path after QueryParam must still fail");
        assert!(
            err.contains("ext-query/default") && err.contains("ext-path/default"),
            "{err}"
        );

        let exclusive_first = assemble(vec![
            step(
                cap("ext-path", "default"),
                Anchor::PreBody,
                0,
                WriteSet::new(vec![WriteClaim::exclusive(Field::Path)]),
            ),
            step(
                cap("ext-query", "default"),
                Anchor::PreBody,
                1,
                WriteSet::new(vec![WriteClaim::keyed(
                    Field::QueryParam,
                    "x",
                    Mode::Append,
                )]),
            ),
        ]);
        let err = exclusive_first.expect_err("exclusive Path before QueryParam must fail");
        assert!(
            err.contains("ext-query/default") && err.contains("ext-path/default"),
            "{err}"
        );
    }

    #[test]
    fn same_key_replace_mix_rejected_both_append_passes() {
        let err = assemble(vec![
            step(
                cap("a", "one"),
                Anchor::PreBody,
                0,
                WriteSet::new(vec![WriteClaim::keyed(Field::Header, "x-a", Mode::Append)]),
            ),
            step(
                cap("b", "two"),
                Anchor::PreBody,
                1,
                WriteSet::new(vec![WriteClaim::keyed(Field::Header, "x-a", Mode::Replace)]),
            ),
        ])
        .expect_err("mixed Append/Replace on the same key must fail");
        assert!(err.contains("a/one") && err.contains("b/two"), "{err}");

        let ok = assemble(vec![
            step(
                cap("a", "one"),
                Anchor::PreBody,
                0,
                WriteSet::new(vec![WriteClaim::keyed(Field::Header, "x-a", Mode::Append)]),
            ),
            step(
                cap("b", "two"),
                Anchor::PreBody,
                1,
                WriteSet::new(vec![WriteClaim::keyed(Field::Header, "x-a", Mode::Append)]),
            ),
        ]);
        assert!(ok.is_ok(), "both Append on the same key must pass");
    }

    #[test]
    fn different_keys_replace_each_passes() {
        let ok = assemble(vec![
            step(
                cap("a", "one"),
                Anchor::PreBody,
                0,
                WriteSet::new(vec![WriteClaim::keyed(Field::Header, "x-a", Mode::Replace)]),
            ),
            step(
                cap("b", "two"),
                Anchor::PreBody,
                1,
                WriteSet::new(vec![WriteClaim::keyed(Field::Header, "x-b", Mode::Replace)]),
            ),
        ]);
        assert!(ok.is_ok());
    }

    #[test]
    fn request_body_writer_must_be_post_body() {
        let err = assemble(vec![step(
            cap("a", "default"),
            Anchor::PreTarget,
            0,
            WriteSet::new(vec![WriteClaim::exclusive(Field::RequestBody)]),
        )])
        .expect_err("RequestBody at PreTarget must fail");
        assert!(err.contains("a/default"), "{err}");

        let ok = assemble(vec![step(
            cap("a", "default"),
            Anchor::PostBody,
            0,
            WriteSet::new(vec![WriteClaim::exclusive(Field::RequestBody)]),
        )]);
        assert!(ok.is_ok());
    }

    #[test]
    fn duplicate_id_rejected_kind_reuse_with_other_instance_passes() {
        let err = assemble(vec![
            step(cap("a", "one"), Anchor::PreBody, 0, WriteSet::empty()),
            step(cap("a", "one"), Anchor::PreBody, 1, WriteSet::empty()),
        ])
        .expect_err("duplicate (kind, instance) must fail");
        assert!(err.contains("a/one"), "{err}");

        let ok = assemble(vec![
            step(cap("a", "one"), Anchor::PreBody, 0, WriteSet::empty()),
            step(cap("a", "two"), Anchor::PreBody, 1, WriteSet::empty()),
        ]);
        assert!(ok.is_ok(), "same kind different instance must pass");
    }

    #[test]
    fn assemble_sorts_by_anchor_then_seq_stably() {
        let pipeline = assemble(vec![
            step(
                cap("post", "default"),
                Anchor::PostBody,
                0,
                WriteSet::empty(),
            ),
            step(
                cap("pre-b", "default"),
                Anchor::PreTarget,
                1,
                WriteSet::empty(),
            ),
            step(
                cap("pre-a", "default"),
                Anchor::PreTarget,
                0,
                WriteSet::empty(),
            ),
            step(cap("mid", "default"), Anchor::PreBody, 5, WriteSet::empty()),
        ])
        .unwrap();
        let kinds: Vec<&str> = pipeline
            .steps()
            .iter()
            .map(|s| s.capability.kind())
            .collect();
        assert_eq!(kinds, ["pre-a", "pre-b", "mid", "post"]);
    }

    /// 捕获型轨迹写者（裁决 3：§4.8 verdict 真断言的注入面）。
    #[derive(Debug, Default)]
    pub(crate) struct CapWriter(std::sync::Mutex<Vec<String>>);

    impl crate::LineWriter for CapWriter {
        fn write_line(&self, line: &str) {
            self.0.lock().unwrap().push(line.to_string());
        }
    }

    /// layers 单测共用夹具（规则/名单可配）。
    pub(crate) struct LayerFixture {
        _instance: crate::engine::EngineInstance,
        shared: Arc<Shared>,
        cfg: Arc<CompiledConfig>,
        origin: RequestOrigin,
        // 捕获写者本体由 recorder 持有；字段保留以便将来断言扩展（当前未读）。
        #[allow(dead_code)]
        traj: Arc<CapWriter>,
    }

    impl LayerFixture {
        /// 脏规则 ctx：compile 后把 rules 表塞入非 IP 字面量（compile 本身
        /// 会过滤脏行，须在编译后注入目标值），供 HostsRewrite 步断言。
        pub(crate) fn ctx_with_dirty_rules(&self) -> RequestCtx<'_> {
            use std::net::{IpAddr, Ipv4Addr};
            let mut compiled = crate::config::compile(&crate::config::EngineConfig {
                listen: crate::proxy::Listen::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 0),
                rules_text: Some("127.0.0.1 svc.test".to_string()),
                ..crate::config::EngineConfig::default()
            })
            .unwrap();
            compiled
                .rules
                .insert("svc.test".to_string(), "not-an-ip".to_string());
            let cfg = Arc::new(compiled);
            let message = Message {
                first: "GET /x HTTP/1.1".to_string(),
                headers: vec![("host".to_string(), "svc.test".to_string())],
                body: Vec::new(),
            };
            RequestCtx::new(&self.shared, cfg, message, &self.origin)
        }

        pub(crate) fn ctx(&self, first: &str) -> RequestCtx<'_> {
            let mut message = Message {
                first: first.to_string(),
                headers: Vec::new(),
                body: Vec::new(),
            };
            message
                .headers
                .push(("host".to_string(), "svc.test".to_string()));
            RequestCtx::new(&self.shared, self.cfg.clone(), message, &self.origin)
        }
    }

    pub(crate) fn fixture_for_layers(
        tag: &str,
        rules: Option<&str>,
        insecure_hosts: Vec<String>,
    ) -> LayerFixture {
        use std::net::{IpAddr, Ipv4Addr};
        use std::sync::atomic::{AtomicU64, Ordering};
        static SEQ: AtomicU64 = AtomicU64::new(1000);
        let dir = std::env::temp_dir().join(format!(
            "envboard-pipeline-layers-{tag}-{}-{}",
            std::process::id(),
            SEQ.fetch_add(1, Ordering::Relaxed)
        ));
        let (ca, _) = crate::ca::SharedCa::load_or_create(&dir).unwrap();
        let traj = Arc::new(CapWriter::default());
        let recorder = Arc::new(crate::trajectory::TrajectoryRecorder::start(traj.clone()));
        let config = crate::config::EngineConfig {
            listen: crate::proxy::Listen::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 0),
            rules_text: rules.map(str::to_string),
            insecure_hosts,
            ..crate::config::EngineConfig::default()
        };
        let instance = crate::engine::EngineInstance::start(
            config,
            crate::ca::CaStore::new(ca),
            recorder,
            Arc::new(crate::NullLineWriter),
            1,
        )
        .unwrap();
        let shared = instance.shared_handle();
        let cfg = shared.configs.load_full();
        LayerFixture {
            _instance: instance,
            shared,
            cfg,
            origin: RequestOrigin {
                host: "svc.test".to_string(),
                port: 8443,
                sni: Some("svc.test".to_string()),
                with_tls: false,
            },
            traj,
        }
    }

    #[test]
    fn builtin_id_instance_is_default() {
        let id = CapabilityId::builtin("hosts-rewrite");
        assert_eq!(id.instance.as_ref(), "default");
        assert_eq!(id.to_string(), "hosts-rewrite/default");
    }
}
