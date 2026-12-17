//! 规则与上游代理目录的展示模型。页面不直接依赖 protocol DTO。

use envboard_engine::Error;
use envboard_protocol::ProxyView;

use super::Env;
pub use super::form::{ProxyDraft, RuleDraft};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RuleItem {
    pub name: String,
    pub references: Vec<String>,
}

impl RuleItem {
    pub fn from_name(name: String, envs: &[Env]) -> Self {
        let references = envs
            .iter()
            .filter(|env| env.bound_rules.as_deref() == Some(name.as_str()))
            .map(|env| env.name.clone())
            .collect();
        Self { name, references }
    }
}

/// 规则目录读取态：未进入子页、读取中、已就绪、失败互不混淆。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RulesState {
    Idle,
    Loading,
    Ready(Vec<String>),
    Failed(Error),
}

/// 规则模态的草稿与提交态。关闭确认复用全仓确认框，不改确认框的界面原语。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RuleEditor {
    pub draft: RuleDraft,
    pub busy: bool,
}

impl RuleEditor {
    pub fn new(draft: RuleDraft) -> Self {
        Self { draft, busy: false }
    }
}

/// 搜索同时匹配规则名与引用环境名；引用关系始终由当前环境账本重算。
pub fn filtered_rules(names: &[String], envs: &[Env], needle: &str) -> Vec<RuleItem> {
    let needle = needle.trim().to_ascii_lowercase();
    names
        .iter()
        .map(|name| RuleItem::from_name(name.clone(), envs))
        .filter(|item| {
            needle.is_empty()
                || item.name.to_ascii_lowercase().contains(&needle)
                || item
                    .references
                    .iter()
                    .any(|name| name.to_ascii_lowercase().contains(&needle))
        })
        .collect()
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProxyItem {
    pub name: String,
    pub host: String,
    pub port: u16,
    pub has_auth: bool,
    pub references: Vec<String>,
}

impl From<&ProxyView> for ProxyItem {
    fn from(view: &ProxyView) -> Self {
        Self {
            name: view.name.clone(),
            host: view.host.clone(),
            port: view.port,
            has_auth: view.has_auth,
            references: view.references.clone(),
        }
    }
}

impl ProxyItem {
    /// 列表里的 `host:port` 一列。
    pub fn endpoint(&self) -> String {
        format!("{}:{}", self.host, self.port)
    }

    /// 鉴权只有布尔：视图里没有凭据，这里也不猜用户名。
    pub fn auth_label(&self) -> &'static str {
        if self.has_auth {
            "已鉴权"
        } else {
            "无鉴权"
        }
    }

    /// 引用关系来自门面视图；没有引用就明说，不留一片空白让人以为没算出来。
    pub fn references_label(&self) -> String {
        if self.references.is_empty() {
            "未被引用".to_owned()
        } else {
            format!("被引用：{}", self.references.join("、"))
        }
    }
}

/// 代理目录读取态：未进入子页、读取中、已就绪、失败互不混淆。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ProxiesState {
    Idle,
    Loading,
    Ready(Vec<ProxyItem>),
    Failed(Error),
}

/// 代理模态的草稿与提交态。`editing` / `has_auth` 是打开时从视图拍下的快照：
/// 名称在编辑态只读；只有原本已鉴权的代理才提供「清除鉴权」入口。
#[derive(Debug, Clone, PartialEq)]
pub struct ProxyEditor {
    pub draft: ProxyDraft,
    pub busy: bool,
    pub editing: bool,
    pub has_auth: bool,
}

impl ProxyEditor {
    pub fn new(draft: ProxyDraft, editing: bool, has_auth: bool) -> Self {
        Self {
            draft,
            busy: false,
            editing,
            has_auth,
        }
    }
}

/// 搜索同时匹配代理名、主机、端口与引用环境名。
pub fn filtered_proxies(items: &[ProxyItem], needle: &str) -> Vec<ProxyItem> {
    let needle = needle.trim().to_ascii_lowercase();
    items
        .iter()
        .filter(|item| {
            needle.is_empty()
                || item.name.to_ascii_lowercase().contains(&needle)
                || item.host.to_ascii_lowercase().contains(&needle)
                || item.port.to_string().contains(&needle)
                || item
                    .references
                    .iter()
                    .any(|name| name.to_ascii_lowercase().contains(&needle))
        })
        .cloned()
        .collect()
}

/// 没有宿主时的样张（golden / 截图口径），凭据位一律没有值。
pub fn fixture_proxies() -> Vec<ProxyItem> {
    vec![
        ProxyItem {
            name: "corp".to_owned(),
            host: "proxy.example.com".to_owned(),
            port: 8080,
            has_auth: true,
            references: vec!["proxy-a".to_owned(), "staging".to_owned()],
        },
        ProxyItem {
            name: "lab".to_owned(),
            host: "10.0.0.9".to_owned(),
            port: 3128,
            has_auth: false,
            references: vec![],
        },
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rule_references_come_from_the_environment_ledger() {
        let envs = vec![
            Env {
                name: "alpha".to_owned(),
                bound_rules: Some("corp".to_owned()),
                ..crate::model::fixture().remove(0)
            },
            Env {
                name: "beta".to_owned(),
                bound_rules: Some("corp".to_owned()),
                ..crate::model::fixture().remove(0)
            },
            Env {
                name: "direct".to_owned(),
                bound_rules: None,
                ..crate::model::fixture().remove(0)
            },
        ];
        let item = RuleItem::from_name("corp".to_owned(), &envs);
        assert_eq!(item.references, vec!["alpha", "beta"]);
    }

    #[test]
    fn proxy_search_matches_name_endpoint_and_references() {
        let items = fixture_proxies();
        assert_eq!(filtered_proxies(&items, "CORP").len(), 1);
        assert_eq!(filtered_proxies(&items, "3128").len(), 1);
        assert_eq!(filtered_proxies(&items, "staging").len(), 1);
        assert!(filtered_proxies(&items, "nobody").is_empty());
        assert_eq!(filtered_proxies(&items, "").len(), 2);
    }

    #[test]
    fn proxy_labels_never_carry_credentials() {
        let item = &fixture_proxies()[0];
        assert_eq!(item.endpoint(), "proxy.example.com:8080");
        assert_eq!(item.auth_label(), "已鉴权");
        assert_eq!(item.references_label(), "被引用：proxy-a、staging");
    }
}
