//! 表单草稿的纯语义：dirty 计算、三态 PATCH 构造与凭据“只进不出”。
//!
//! 页面只持有草稿，不直接改实时 `Env`；快照轮询因此不会覆盖用户正在输入的内容。

use std::collections::BTreeMap;

use envboard_protocol::{
    CapabilityInstancePutReq, CapabilityInstanceView, EnvCreateReq, EnvPatchReq, EnvView,
    ListenReq, ProxyPutReq, ProxyView,
};

/// PATCH 三态：缺省不动、显式 null 清除、给值设置。
type TriState = Option<Option<String>>;

#[derive(Debug, Clone, PartialEq)]
pub struct EnvDraft {
    pub name: String,
    pub listen_host: String,
    pub listen_port: String,
    pub auto_port: bool,
    pub rules: Option<String>,
    pub upstream: Option<String>,
    /// 环境绑定的扩展能力实例名（数组序 = 执行序；打开编辑时从视图回显）。
    pub capabilities: Vec<String>,
    pub description: String,
    pub insecure_hosts: String,
    pub mitm_hosts: String,
    pub capture: bool,
    pub proxy_user: String,
    pub proxy_password: String,
    pub clear_auth: bool,
    original: Option<EnvView>,
}

impl EnvDraft {
    pub fn new() -> Self {
        Self {
            name: String::new(),
            listen_host: "127.0.0.1".to_owned(),
            listen_port: String::new(),
            auto_port: true,
            rules: None,
            upstream: None,
            capabilities: Vec::new(),
            description: String::new(),
            insecure_hosts: String::new(),

            mitm_hosts: String::new(),
            capture: false,
            proxy_user: String::new(),
            proxy_password: String::new(),
            clear_auth: false,
            original: None,
        }
    }

    pub fn from_view(view: &EnvView) -> Self {
        Self {
            name: view.name.clone(),
            listen_host: view.listen.host.clone(),
            listen_port: view.listen.port.to_string(),
            auto_port: false,
            rules: view.rules.clone(),
            upstream: view.upstream.clone(),
            capabilities: view.capabilities.clone(),
            description: view.description.clone(),
            insecure_hosts: view.insecure_hosts.join("\n"),
            mitm_hosts: view.mitm_hosts.join("\n"),
            capture: view.capture,
            proxy_user: String::new(),
            proxy_password: String::new(),
            clear_auth: false,
            original: Some(view.clone()),
        }
    }

    pub fn is_editing(&self) -> bool {
        self.original.is_some()
    }

    /// 名称格式的字段级错误（F2）：空值不报（保存时才拦「不能为空」），
    /// 非空不合 `^[a-z][a-z0-9_-]{0,31}$`（归一化 trim+小写后判，与引擎同规）才报。
    pub fn name_error(&self) -> Option<String> {
        let name = self.name.trim().to_ascii_lowercase();
        if name.is_empty() || valid_prefixed_name(&name) {
            return None;
        }
        Some("名称需以小写字母开头，仅含 a-z、0-9、_、-，不超过 32 字符".to_owned())
    }

    /// 端口字段级错误：自动分配时不校验（该字段只读）；空值不报。
    pub fn port_error(&self) -> Option<String> {
        if self.auto_port || self.listen_port.trim().is_empty() {
            return None;
        }
        parse_port(&self.listen_port).err()
    }

    pub fn is_dirty(&self) -> bool {
        match &self.original {
            None => true,
            Some(original) => {
                self.name != original.name
                    || self.listen_host != original.listen.host
                    || self.listen_port != original.listen.port.to_string()
                    || self.rules != original.rules
                    || self.upstream != original.upstream
                    || self.capabilities != original.capabilities
                    || self.description != original.description
                    || parse_list(&self.insecure_hosts) != original.insecure_hosts
                    || parse_list(&self.mitm_hosts) != original.mitm_hosts
                    || self.capture != original.capture
                    || self.clear_auth
                    || !self.proxy_user.is_empty()
                    || !self.proxy_password.is_empty()
            }
        }
    }

    pub fn to_create(&self) -> Result<EnvCreateReq, String> {
        if self.name.trim().is_empty() {
            return Err("环境名称不能为空".to_owned());
        }
        let listen = if self.auto_port {
            None
        } else {
            Some(ListenReq {
                host: Some(self.listen_host.trim().to_owned()),
                port: Some(parse_port(&self.listen_port)?),
            })
        };
        let (proxy_user, proxy_password) =
            create_credentials(&self.proxy_user, &self.proxy_password, self.clear_auth)?;
        Ok(EnvCreateReq {
            name: self.name.trim().to_owned(),
            listen,
            rules: self.rules.clone(),
            upstream: self.upstream.clone(),
            // 新建显式携带绑定列表（空 = 不绑定）：不靠「缺席」猜意图。
            capabilities: Some(self.capabilities.clone()),
            description: Some(self.description.clone()),
            insecure_hosts: Some(parse_list(&self.insecure_hosts)),
            mitm_hosts: Some(parse_list(&self.mitm_hosts)),
            capture: Some(self.capture),
            proxy_user,
            proxy_password,
        })
    }

    pub fn to_patch(&self) -> Result<EnvPatchReq, String> {
        let original = self
            .original
            .as_ref()
            .ok_or_else(|| "编辑草稿缺少原始环境".to_owned())?;
        let listen = if self.listen_host != original.listen.host
            || self.listen_port != original.listen.port.to_string()
        {
            Some(ListenReq {
                host: Some(self.listen_host.trim().to_owned()),
                port: Some(parse_port(&self.listen_port)?),
            })
        } else {
            None
        };
        let rules = tri_state(self.rules.clone(), original.rules.clone());
        let upstream = tri_state(self.upstream.clone(), original.upstream.clone());
        let insecure = parse_list(&self.insecure_hosts);
        let mitm = parse_list(&self.mitm_hosts);
        let description =
            (self.description != original.description).then(|| self.description.clone());
        let capture = (self.capture != original.capture).then_some(self.capture);
        let (proxy_user, proxy_password) =
            patch_credentials(&self.proxy_user, &self.proxy_password, self.clear_auth)?;
        Ok(EnvPatchReq {
            name: (self.name != original.name).then(|| self.name.trim().to_owned()),
            listen,
            rules,
            upstream,
            // 整体替换语义：编辑器一律显式携带 capabilities 数组（缺席=不动
            // 是危险的默认，界面不靠它猜）。
            capabilities: Some(self.capabilities.clone()),
            description,
            insecure_hosts: (insecure != original.insecure_hosts).then_some(insecure),
            mitm_hosts: (mitm != original.mitm_hosts).then_some(mitm),
            capture,
            proxy_user,
            proxy_password,
        })
    }
}

/// 环境表单的草稿与提交态。
#[derive(Debug, Clone, PartialEq)]
pub struct EnvEditor {
    pub draft: EnvDraft,
    pub busy: bool,
}

impl EnvEditor {
    pub fn new(draft: EnvDraft) -> Self {
        Self { draft, busy: false }
    }
}

impl Default for EnvDraft {
    fn default() -> Self {
        Self::new()
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProxyDraft {
    pub name: String,
    pub host: String,
    pub port: String,
    pub user: String,
    pub password: String,
    pub clear_auth: bool,
    original: Option<ProxyView>,
}

impl ProxyDraft {
    pub fn new() -> Self {
        Self {
            name: String::new(),
            host: String::new(),
            port: "8080".to_owned(),
            user: String::new(),
            password: String::new(),
            clear_auth: false,
            original: None,
        }
    }

    pub fn from_view(view: &ProxyView) -> Self {
        Self {
            name: view.name.clone(),
            host: view.host.clone(),
            port: view.port.to_string(),
            user: String::new(),
            password: String::new(),
            clear_auth: false,
            original: Some(view.clone()),
        }
    }

    /// 名称格式的字段级错误（同 EnvDraft::name_error）。
    pub fn name_error(&self) -> Option<String> {
        let name = self.name.trim().to_ascii_lowercase();
        if name.is_empty() || valid_prefixed_name(&name) {
            return None;
        }
        Some("名称需以小写字母开头，仅含 a-z、0-9、_、-，不超过 32 字符".to_owned())
    }

    /// 端口字段级错误：空值不报。
    pub fn port_error(&self) -> Option<String> {
        if self.port.trim().is_empty() {
            return None;
        }
        parse_port(&self.port).err()
    }

    /// 鉴权成对错误：用户/密码只填一半且未勾清除（与 to_put 同判据）。
    pub fn auth_pair_error(&self) -> Option<String> {
        if self.clear_auth || self.user.is_empty() == self.password.is_empty() {
            return None;
        }
        Some("用户名与密码必须成对填写".to_owned())
    }

    pub fn is_dirty(&self) -> bool {
        match &self.original {
            None => true,
            Some(original) => {
                self.host != original.host
                    || self.port != original.port.to_string()
                    || self.clear_auth
                    || !self.user.is_empty()
                    || !self.password.is_empty()
            }
        }
    }

    pub fn to_put(&self) -> Result<ProxyPutReq, String> {
        if self.name.trim().is_empty() {
            return Err("代理名称不能为空".to_owned());
        }
        if self.host.trim().is_empty() {
            return Err("代理主机不能为空".to_owned());
        }
        let has_auth = self.original.as_ref().is_some_and(|view| view.has_auth);
        if has_auth && !self.clear_auth && self.user.is_empty() && self.password.is_empty() {
            return Err("该代理已配置鉴权；请重新输入凭据或明确选择清除鉴权".to_owned());
        }
        let (user, password) = put_credentials(&self.user, &self.password, self.clear_auth)?;
        Ok(ProxyPutReq {
            name: self.name.trim().to_owned(),
            host: self.host.trim().to_owned(),
            port: Some(parse_port(&self.port)?),
            user,
            password,
        })
    }
}

impl Default for ProxyDraft {
    fn default() -> Self {
        Self::new()
    }
}

/// 扩展能力实例编辑草稿。凭据（ak / sk）只进不出：
/// `from_view` 永不回填，两个输入框的留空在 `to_put` 里产出 `None`
/// （put 整体覆盖语义 = 清空已有凭据，页面必须把这句话原样写出来）。
/// config / secrets 的键数、键名与值长由后端实体校验兜底，这里只做
/// 文本解析与行号点名（解析错误不含任何值）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CapabilityDraft {
    pub name: String,
    pub kind: String,
    pub anchor: String,
    pub on_error: String,
    pub enabled: bool,
    /// budget_ms 的文本形态（空 = None）。
    pub budget_ms: String,
    /// config 原始多行文本（每行 `key=value`，空行忽略）。
    pub config_text: String,
    /// 写-only 凭据（永不回填）。
    pub ak: String,
    pub sk: String,
    original: Option<CapabilityInstanceView>,
}

impl CapabilityDraft {
    pub fn new() -> Self {
        Self {
            name: String::new(),
            kind: String::new(),
            anchor: "post_body".to_owned(),
            on_error: "fail".to_owned(),
            enabled: true,
            budget_ms: String::new(),
            config_text: String::new(),
            ak: String::new(),
            sk: String::new(),
            original: None,
        }
    }

    /// 编辑态从视图重建：视图只有 `has_secrets` 布尔——凭据留空不回填。
    /// config 在视图里不存在（永不回显），打开是空文本：如需保留原 config，
    /// 用户须按原样重新输入（页面编辑器会把这一点写明）。ak/sk 留空即在
    /// put 时清空凭据（整体覆盖语义）。
    pub fn from_view(view: &CapabilityInstanceView) -> Self {
        Self {
            name: view.name.clone(),
            kind: view.kind.clone(),
            anchor: view.anchor.clone(),
            on_error: view.on_error.clone(),
            enabled: view.enabled,
            budget_ms: view
                .budget_ms
                .map(|value| value.to_string())
                .unwrap_or_default(),
            config_text: String::new(),
            ak: String::new(),
            sk: String::new(),
            original: Some(view.clone()),
        }
    }

    pub fn editing(&self) -> bool {
        self.original.is_some()
    }

    pub fn has_secrets(&self) -> bool {
        self.original.as_ref().is_some_and(|view| view.has_secrets)
    }

    pub fn is_dirty(&self) -> bool {
        match &self.original {
            None => true,
            Some(original) => {
                self.kind != original.kind
                    || self.anchor != original.anchor
                    || self.on_error != original.on_error
                    || self.enabled != original.enabled
                    || parse_budget(&self.budget_ms).ok().flatten() != original.budget_ms
                    || !self.config_text.trim().is_empty()
                    || !self.ak.is_empty()
                    || !self.sk.is_empty()
            }
        }
    }

    /// 构造 put 请求（同名整体覆盖）。字段校验以纯文本规则点名行号/字段，
    /// 不把任何 config/secrets 值拼进错误（凭据只进不出）。
    pub fn to_put(&self) -> Result<CapabilityInstancePutReq, String> {
        if self.name.trim().is_empty() {
            return Err("能力实例名称不能为空".to_owned());
        }
        if self.kind.trim().is_empty() {
            return Err("能力类型（kind）不能为空".to_owned());
        }
        if !matches!(
            self.anchor.as_str(),
            "pre_target" | "pre_body" | "post_body"
        ) {
            return Err(format!(
                "锚点 {:?} 不合法（须为 pre_target / pre_body / post_body）",
                self.anchor
            ));
        }
        if !matches!(self.on_error.as_str(), "fail" | "skip") {
            return Err(format!(
                "错误策略 {:?} 不合法（须为 fail / skip）",
                self.on_error
            ));
        }
        let budget_ms = parse_budget(&self.budget_ms)
            .map_err(|message| format!("预算（budget_ms）：{message}"))?;
        let config = parse_config_text(&self.config_text)?;
        // secrets 留空 = None（put 整体覆盖 = 清空）。两个都空 → None；
        // 任一非空 → 只发送已填的键（缺失的键由后端按 kind 必填校验点名）。
        let secrets = if self.ak.is_empty() && self.sk.is_empty() {
            None
        } else {
            let mut map = BTreeMap::new();
            if !self.ak.is_empty() {
                map.insert("ak".to_owned(), self.ak.clone());
            }
            if !self.sk.is_empty() {
                map.insert("sk".to_owned(), self.sk.clone());
            }
            Some(map)
        };
        Ok(CapabilityInstancePutReq {
            name: self.name.trim().to_owned(),
            kind: self.kind.trim().to_owned(),
            anchor: self.anchor.clone(),
            on_error: Some(self.on_error.clone()),
            enabled: Some(self.enabled),
            budget_ms,
            config: Some(config),
            secrets,
        })
    }
}

impl Default for CapabilityDraft {
    fn default() -> Self {
        Self::new()
    }
}

/// budget_ms 文本解析：空文本 = None；纯数字走 u32；范围由后端实体定
/// （1..=60000），这里只拒非数字 / 溢出，错误不回显原文以外的结构信息。
/// 注意：返回 `Result<Option<u32>, String>` 中内层 Option 的 Some 只用于
/// dirty 比较形状（`original.budget_ms.map(Some)`）；`to_put` 取 `?` 后
/// 的值即请求字段本身（缺省序列化跳过即 None 语义）。
fn parse_budget(raw: &str) -> Result<Option<u32>, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Ok(None);
    }
    trimmed
        .parse::<u32>()
        .map(Some)
        .map_err(|_| "必须是整数毫秒数".to_owned())
}

/// config 文本解析：每行一个 `key=value`（以**第一个** `=` 切分，值可含 `=`）；
/// 空行忽略；键 trim 后不能为空；重复键以最后一行为准（与 BTreeMap insert
/// 语义一致）。错误点名行号（1 起数，含空行）与原因，只带键名结构信息、
/// 不带任何值。
fn parse_config_text(raw: &str) -> Result<BTreeMap<String, String>, String> {
    let mut map = BTreeMap::new();
    for (index, line) in raw.lines().enumerate() {
        let line_no = index + 1;
        if line.trim().is_empty() {
            continue;
        }
        let Some((key, value)) = line.split_once('=') else {
            return Err(format!("第 {line_no} 行缺少 '='（应为 key=value）"));
        };
        let key = key.trim();
        if key.is_empty() {
            return Err(format!("第 {line_no} 行键名为空"));
        }
        map.insert(key.to_owned(), value.trim().to_owned());
    }
    Ok(map)
}

/// 规则导入 / 编辑草稿。编辑时名称只读，正文以账本读回的规范化文本为原始值。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RuleDraft {
    pub name: String,
    pub text: String,
    pub editing: bool,
    pub view_only: bool,
    original_text: String,
}

impl RuleDraft {
    pub fn import() -> Self {
        Self {
            name: String::new(),
            text: String::new(),
            editing: false,
            view_only: false,
            original_text: String::new(),
        }
    }

    pub fn view(name: String, text: String) -> Self {
        Self {
            name,
            original_text: text.clone(),
            text,
            editing: false,
            view_only: true,
        }
    }

    pub fn edit(name: String, text: String) -> Self {
        Self {
            name,
            original_text: text.clone(),
            text,
            editing: true,
            view_only: false,
        }
    }

    pub fn is_dirty(&self) -> bool {
        !self.view_only
            && (!self.editing || self.name.trim() != self.name || self.text != self.original_text)
    }

    pub fn validate(&self) -> Result<(), String> {
        if self.name.trim().is_empty() {
            return Err("规则名称不能为空".to_owned());
        }
        if self.text.trim().is_empty() {
            return Err("hosts 正文不能为空".to_owned());
        }
        Ok(())
    }

    pub fn normalized(&mut self, name: String, text: String) {
        self.name = name;
        self.text = text.clone();
        self.original_text = text;
    }
}

/// `^[a-z][a-z0-9_-]{0,31}$` 的手写判据（与引擎 environment.rs 同规，
/// 输入应先 trim+小写归一化）。
fn valid_prefixed_name(name: &str) -> bool {
    let mut chars = name.chars();
    match chars.next() {
        Some(c) if c.is_ascii_lowercase() => {}
        _ => return false,
    }
    name.len() <= 32
        && chars.all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_' || c == '-')
}

fn parse_port(raw: &str) -> Result<u16, String> {
    let port = raw
        .trim()
        .parse::<u16>()
        .map_err(|_| format!("端口 {raw:?} 不是有效数字"))?;
    if port == 0 {
        return Err("端口必须为 1..=65535".to_owned());
    }
    Ok(port)
}

fn parse_list(raw: &str) -> Vec<String> {
    raw.lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .map(str::to_owned)
        .collect()
}

fn tri_state<T: PartialEq>(next: Option<T>, previous: Option<T>) -> Option<Option<T>> {
    if next == previous { None } else { Some(next) }
}

fn create_credentials(
    user: &str,
    password: &str,
    clear_auth: bool,
) -> Result<(Option<String>, Option<String>), String> {
    if clear_auth {
        return Ok((None, None));
    }
    credential_pair(user, password)
}

fn patch_credentials(
    user: &str,
    password: &str,
    clear_auth: bool,
) -> Result<(TriState, TriState), String> {
    if clear_auth {
        return Ok((Some(None), Some(None)));
    }
    let (user, password) = credential_pair(user, password)?;
    Ok((user.map(Some), password.map(Some)))
}

fn put_credentials(
    user: &str,
    password: &str,
    clear_auth: bool,
) -> Result<(Option<String>, Option<String>), String> {
    if clear_auth {
        return Ok((None, None));
    }
    credential_pair(user, password)
}

fn credential_pair(user: &str, password: &str) -> Result<(Option<String>, Option<String>), String> {
    match (user.is_empty(), password.is_empty()) {
        (true, true) => Ok((None, None)),
        (false, false) => Ok((Some(user.to_owned()), Some(password.to_owned()))),
        _ => Err("用户名与密码必须同时填写".to_owned()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use envboard_protocol::{Desired, Endpoint};

    fn view() -> EnvView {
        EnvView {
            name: "alpha".to_owned(),
            listen: Endpoint {
                host: "127.0.0.1".to_owned(),
                port: 17000,
            },
            rules: Some("corp".to_owned()),
            upstream: Some("proxy".to_owned()),
            capabilities: Vec::new(),
            insecure_hosts: vec!["old.example.com".to_owned()],
            mitm_hosts: vec!["api.example.com".to_owned()],
            description: "old".to_owned(),
            desired: Desired::Stopped,
            health: "stopped".to_owned(),
            health_reason: None,
            rules_count: 1,
            rules_missing: false,
            proxy_command: String::new(),
            proxy_auth_enabled: true,
            capture: false,
        }
    }

    #[test]
    fn unchanged_environment_patch_carries_only_capabilities() {
        // capabilities 在 patch 里一律显式携带（整体替换语义）：未改动的草稿
        // 产出的 patch 除该字段外仍为空——字段缺席=不动的危险默认不靠界面猜。
        let draft = EnvDraft::from_view(&view());
        assert!(!draft.is_dirty());
        let patch = draft.to_patch().unwrap();
        assert_eq!(patch.capabilities, Some(vec![]));
        let expected = EnvPatchReq {
            capabilities: Some(vec![]),
            ..EnvPatchReq::default()
        };
        assert_eq!(patch, expected);
    }

    #[test]
    fn environment_capabilities_round_trip_through_draft() {
        let mut v = view();
        v.capabilities = vec!["signer-a".to_owned(), "signer-b".to_owned()];
        let mut draft = EnvDraft::from_view(&v);
        assert_eq!(draft.capabilities, vec!["signer-a", "signer-b"]);
        assert!(!draft.is_dirty());
        draft.capabilities.swap(0, 1);
        assert!(draft.is_dirty());
        let patch = draft.to_patch().unwrap();
        assert_eq!(
            patch.capabilities,
            Some(vec!["signer-b".to_owned(), "signer-a".to_owned()])
        );
        // 新建同样显式携带（Some(vec![]) 是「不绑定」，不是缺省不动）。
        let mut fresh = EnvDraft::new();
        fresh.name = "gamma".to_owned();
        let request = fresh.to_create().unwrap();
        assert_eq!(request.capabilities, Some(vec![]));
    }

    #[test]
    fn capability_draft_config_text_parsing() {
        // 合法：空行忽略、首个 '=' 切分、值可含 '='、键 trim。
        let map = parse_config_text("header=x-signature\n\n token = a=b \n").unwrap();
        assert_eq!(map.get("header").map(String::as_str), Some("x-signature"));
        assert_eq!(map.get("token").map(String::as_str), Some("a=b"));
        assert_eq!(parse_config_text("").unwrap(), BTreeMap::new());
        assert_eq!(parse_config_text("\n  \n").unwrap(), BTreeMap::new());
        // 坏行点名行号（1 起数，含空行）；错误不回显值。
        let error = parse_config_text("header=ok\nno-equals-here\n").unwrap_err();
        assert!(error.contains("第 2 行"), "{error}");
        assert!(!error.contains("no-equals-here"), "{error}");
        let error = parse_config_text("=value-without-key").unwrap_err();
        assert!(error.contains("第 1 行"), "{error}");
        // 重复键以最后一行为准。
        let map = parse_config_text("header=first\nheader=second").unwrap();
        assert_eq!(map.get("header").map(String::as_str), Some("second"));
    }

    #[test]
    fn capability_draft_secrets_empty_means_clear_and_budget_boundaries() {
        let view = CapabilityInstanceView {
            name: "signer-a".to_owned(),
            kind: "signer".to_owned(),
            anchor: "post_body".to_owned(),
            on_error: "fail".to_owned(),
            enabled: true,
            budget_ms: Some(50),
            has_secrets: true,
            references: vec![],
        };
        // from_view 永不回填凭据/config；留空产出 None 语义（清空）。
        let draft = CapabilityDraft::from_view(&view);
        assert!(draft.ak.is_empty() && draft.sk.is_empty());
        assert!(!draft.is_dirty());
        let put = draft.to_put().unwrap();
        assert_eq!(put.secrets, None, "留空 = 清空凭据（put 整体覆盖）");
        assert_eq!(put.budget_ms, Some(50));
        assert_eq!(put.config, Some(BTreeMap::new()));
        // 填了才发送；单填 ak 只带 ak 一键（缺 sk 由后端必填校验点名）。
        let mut filled = draft.clone();
        filled.ak = "ak-new".to_owned();
        filled.sk = "sk-new".to_owned();
        let put = filled.to_put().unwrap();
        let secrets = put.secrets.expect("filled secrets");
        assert_eq!(secrets.get("ak").map(String::as_str), Some("ak-new"));
        assert_eq!(secrets.get("sk").map(String::as_str), Some("sk-new"));
        // budget 边界：空=None、0 与超上限由后端实体拒（这里只拒非数字）；
        // trim 与纯数字放行。
        assert_eq!(parse_budget("").unwrap(), None);
        assert_eq!(parse_budget("  ").unwrap(), None);
        assert_eq!(parse_budget(" 250 ").unwrap(), Some(250));
        assert!(parse_budget("abc").is_err());
        assert!(parse_budget("-1").is_err());
        assert!(parse_budget("1.5").is_err());
        let mut bad = draft.clone();
        bad.budget_ms = "abc".to_owned();
        let error = bad.to_put().unwrap_err();
        assert!(error.contains("budget_ms"), "{error}");
        // 新建路径：kind/锚点/策略的文本校验点名错误（沿用中文字段名）。
        let mut fresh = CapabilityDraft::new();
        assert!(fresh.to_put().is_err(), "空名称必须拒绝");
        fresh.name = "s1".to_owned();
        fresh.kind = "signer".to_owned();
        fresh.config_text = "header=authorization".to_owned();
        fresh.ak = "ak".to_owned();
        fresh.sk = "sk".to_owned();
        let put = fresh.to_put().unwrap();
        assert_eq!(put.kind, "signer");
        assert_eq!(put.anchor, "post_body");
        assert_eq!(put.on_error.as_deref(), Some("fail"));
        assert_eq!(put.enabled, Some(true));
        assert_eq!(put.budget_ms, None);
    }

    #[test]
    fn environment_patch_preserves_tri_state_and_complete_listen() {
        let mut draft = EnvDraft::from_view(&view());
        draft.listen_port = "17001".to_owned();
        draft.rules = None;
        draft.upstream = None;
        draft.insecure_hosts = "".to_owned();
        draft.clear_auth = true;
        let patch = draft.to_patch().unwrap();
        assert_eq!(patch.listen.unwrap().port, Some(17001));
        assert_eq!(patch.rules, Some(None));
        assert_eq!(patch.upstream, Some(None));
        assert_eq!(patch.insecure_hosts, Some(vec![]));
        assert_eq!(patch.proxy_user, Some(None));
        assert_eq!(patch.proxy_password, Some(None));
    }

    #[test]
    fn blank_credentials_preserve_existing_environment_auth() {
        let draft = EnvDraft::from_view(&view());
        let patch = draft.to_patch().unwrap();
        assert_eq!(patch.proxy_user, None);
        assert_eq!(patch.proxy_password, None);
    }

    #[test]
    fn proxy_put_requires_explicit_auth_clear() {
        let proxy = ProxyView {
            name: "corp".to_owned(),
            host: "proxy.example.com".to_owned(),
            port: 8080,
            has_auth: true,
            references: vec![],
        };
        let draft = ProxyDraft::from_view(&proxy);
        assert!(draft.to_put().is_err());
        let mut cleared = draft;
        cleared.clear_auth = true;
        let request = cleared.to_put().unwrap();
        assert_eq!(request.user, None);
        assert_eq!(request.password, None);
    }

    #[test]
    fn list_and_port_parsing_are_bounded_and_deterministic() {
        assert_eq!(
            parse_list(" a.example \n\n b.example\n"),
            vec!["a.example", "b.example"]
        );
        assert_eq!(parse_port("65535").unwrap(), 65535);
        assert!(parse_port("0").is_err());
        assert!(parse_port("65536").is_err());
    }
}
