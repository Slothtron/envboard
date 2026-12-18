//! 表单草稿的纯语义：dirty 计算、三态 PATCH 构造与凭据“只进不出”。
//!
//! 页面只持有草稿，不直接改实时 `Env`；快照轮询因此不会覆盖用户正在输入的内容。

use envboard_protocol::{EnvCreateReq, EnvPatchReq, EnvView, ListenReq, ProxyPutReq, ProxyView};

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
            // 新建草稿以 `new()` 的默认值为基线：什么都没改就关闭不该弹放弃确认。
            None => {
                !self.name.is_empty()
                    || self.listen_host != "127.0.0.1"
                    || !self.listen_port.is_empty()
                    || !self.auto_port
                    || self.rules.is_some()
                    || self.upstream.is_some()
                    || !self.description.is_empty()
                    || !parse_list(&self.insecure_hosts).is_empty()
                    || !parse_list(&self.mitm_hosts).is_empty()
                    || self.capture
                    || !self.proxy_user.is_empty()
                    || !self.proxy_password.is_empty()
                    || self.clear_auth
            }
            Some(original) => {
                self.name != original.name
                    || self.listen_host != original.listen.host
                    || self.listen_port != original.listen.port.to_string()
                    || self.rules != original.rules
                    || self.upstream != original.upstream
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
            // 新建草稿与 `new()` 的默认值比较，未编辑关闭不提示放弃。
            None => {
                !self.name.is_empty()
                    || !self.host.is_empty()
                    || self.port != "8080"
                    || self.clear_auth
                    || !self.user.is_empty()
                    || !self.password.is_empty()
            }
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

/// 规则导入 / 编辑草稿。编辑时名称只读，正文以账本读回的规范化文本为原始值。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RuleDraft {
    pub name: String,
    pub text: String,
    pub editing: bool,
    pub view_only: bool,
    original_name: String,
    original_text: String,
}

impl RuleDraft {
    pub fn import() -> Self {
        Self {
            name: String::new(),
            text: String::new(),
            editing: false,
            view_only: false,
            original_name: String::new(),
            original_text: String::new(),
        }
    }

    pub fn view(name: String, text: String) -> Self {
        Self {
            name: name.clone(),
            original_name: name,
            original_text: text.clone(),
            text,
            editing: false,
            view_only: true,
        }
    }

    pub fn edit(name: String, text: String) -> Self {
        Self {
            name: name.clone(),
            original_name: name,
            original_text: text.clone(),
            text,
            editing: true,
            view_only: false,
        }
    }

    pub fn is_dirty(&self) -> bool {
        // 导入草稿的基线是空草稿，编辑草稿的基线是读回的名称与规范化正文：
        // 两种都只比「与基线有没有差」，什么都没改就关闭不弹放弃确认。
        !self.view_only && (self.name != self.original_name || self.text != self.original_text)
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
        self.original_name = name.clone();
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
        return Err("端口必须在 1-65535 之间".to_owned());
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
    fn fresh_drafts_are_clean_until_edited() {
        // 新建草稿以默认值为基线：什么都没改就关闭不该弹放弃确认。
        assert!(!EnvDraft::new().is_dirty());
        assert!(!ProxyDraft::new().is_dirty());
        assert!(!RuleDraft::import().is_dirty());

        let mut env = EnvDraft::new();
        env.name = "work".to_owned();
        assert!(env.is_dirty(), "已填的名称仍是改动");

        let mut proxy = ProxyDraft::new();
        proxy.host = "proxy.example.com".to_owned();
        assert!(proxy.is_dirty());

        let mut rule = RuleDraft::import();
        rule.name = "corp".to_owned();
        assert!(rule.is_dirty());
        rule.name.clear();
        assert!(!rule.is_dirty());
        rule.text = "10.0.0.1 api.example.com".to_owned();
        assert!(rule.is_dirty());
    }

    #[test]
    fn saved_rule_draft_returns_to_clean_baseline() {
        let mut draft = RuleDraft::import();
        draft.name = "corp".to_owned();
        draft.text = "10.0.0.1 api.example.com".to_owned();
        assert!(draft.is_dirty());
        draft.normalized("corp".to_owned(), "10.0.0.1 api.example.com\n".to_owned());
        assert!(!draft.is_dirty(), "保存规范化后草稿应回到干净基线");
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
