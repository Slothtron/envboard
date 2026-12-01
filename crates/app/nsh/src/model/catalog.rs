//! 规则与上游代理目录的展示模型。页面不直接依赖 protocol DTO。

use envboard_engine::Error;
use envboard_protocol::ProxyView;

use super::Env;
pub use super::form::RuleDraft;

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
}
