//! 扩展能力实例账本实体 —— 纯逻辑，不碰 fs / 网络 / 宿主。
//!
//! 契约见 envboard-manager crate 文档「能力实例账本」。一条实例 =
//! `{name, kind, anchor, on_error, enabled, budget_ms, config, secrets}`：
//! 环境按名**有序引用**（数组序 = 执行序，保序不去重由引用侧拒重把关），
//! 凭据（secrets）挂在实体上、服务端与视图**永不回显**——视图只有
//! `has_secrets` 布尔，日志/事件只带 kind/name 与布尔，错误文本只报键名。
//!
//! `anchor` / `on_error` 在管道无 serde 派生，这里手工映射字符串
//! （`pre_target` / `pre_body` / `post_body`，`fail` / `skip`）。
//! `kind` 只校验形状（白名单名），**是否已注册**由装配期裁决（D16），
//! 本实体不拦截未知 kind——账本层拦截会与「装配响亮拒绝 + 旧快照保留」冲突。

use std::collections::BTreeMap;

use crate::Error;
use crate::pipeline::{Anchor, OnError};

/// 对外 JSON 形状里的路径前缀 —— 实体级错误的 `field` 都从它开始。
pub const CAPABILITY_PATH: &str = "capability_instance";

/// 对外 JSON 形状里的字段名（未知字段判定用同一张表）。恒 8 键。
pub const CAPABILITY_KNOWN_FIELDS: &[&str] = &[
    "name",
    "kind",
    "anchor",
    "on_error",
    "enabled",
    "budget_ms",
    "config",
    "secrets",
];

/// `budget_ms` 取值域：1..=60000 毫秒（0 不是无限制，是非法值）。
pub const BUDGET_MS_MIN: u32 = 1;
pub const BUDGET_MS_MAX: u32 = 60_000;

/// config / secrets 条目数上限。
pub const ENTRIES_MAX: usize = 32;

/// config / secrets 键名上限（字符数，trim 后）。
pub const KEY_MAX_CHARS: usize = 64;

/// config / secrets 值上限（字符数）。
pub const VALUE_MAX_CHARS: usize = 4096;

/// 一条扩展能力实例定义。`config` / `secrets` 均为键 → 字符串值映射
/// （BTree 序）；`secrets` 值另须非空。不实现 Debug 派生——凭据值不得
/// 进任何 `{:?}` 落点（视图与日志各走专用形状）。
#[derive(Clone, PartialEq, Eq)]
pub struct CapabilityInstanceRecord {
    name: String,
    kind: String,
    anchor: Anchor,
    on_error: OnError,
    enabled: bool,
    budget_ms: Option<u32>,
    config: BTreeMap<String, String>,
    secrets: BTreeMap<String, String>,
}

impl CapabilityInstanceRecord {
    pub fn name(&self) -> &str {
        &self.name
    }

    pub fn kind(&self) -> &str {
        &self.kind
    }

    pub fn anchor(&self) -> Anchor {
        self.anchor
    }

    pub fn on_error(&self) -> OnError {
        self.on_error
    }

    pub fn enabled(&self) -> bool {
        self.enabled
    }

    pub fn budget_ms(&self) -> Option<u32> {
        self.budget_ms
    }

    pub fn config(&self) -> &BTreeMap<String, String> {
        &self.config
    }

    pub fn secrets(&self) -> &BTreeMap<String, String> {
        &self.secrets
    }

    /// 是否带凭据。视图/日志**只**能用这个布尔，禁止回显键值。
    pub fn has_secrets(&self) -> bool {
        !self.secrets.is_empty()
    }

    /// 归一化后的完整记录 —— 可直接持久化。**八个键永远都在**：
    /// `on_error`/`enabled` 给缺省值、`budget_ms` 缺省为 `null`、
    /// `config`/`secrets` 缺省为 `{}`。secrets 明文只落这里，状态文件
    /// 必须 0600（由持久化层保证）。
    pub fn to_json(&self) -> serde_json::Value {
        serde_json::json!({
            "name": self.name,
            "kind": self.kind,
            "anchor": self.anchor.name(),
            "on_error": self.on_error.name(),
            "enabled": self.enabled,
            "budget_ms": self.budget_ms,
            "config": self.config,
            "secrets": self.secrets,
        })
    }

    /// 校验并归一化一条能力实例定义。手写理由与上游实体相同：错误要带
    /// **精确的点分字段路径**（`capability_instance.anchor` 等），且任何
    /// 错误文本都不回显 config/secrets 的值（只报键名）。
    pub fn from_json(value: &serde_json::Value) -> Result<Self, Error> {
        let object = value.as_object().ok_or_else(|| {
            Error::invalid_config(
                CAPABILITY_PATH,
                format!("{CAPABILITY_PATH} must be an object (no value is echoed back)"),
            )
        })?;
        for key in object.keys() {
            if !CAPABILITY_KNOWN_FIELDS.contains(&key.as_str()) {
                return Err(Error::invalid_config(
                    format!("{CAPABILITY_PATH}.{key}"),
                    format!(
                        "unknown field {key:?}: the model has only {CAPABILITY_KNOWN_FIELDS:?}"
                    ),
                ));
            }
        }

        let name = parse_name_field(object.get("name"), "name")?;
        let kind = parse_name_field(object.get("kind"), "kind")?;
        let anchor = parse_anchor(object.get("anchor"))?;
        let on_error = parse_on_error(object.get("on_error"))?;
        let enabled = parse_enabled(object.get("enabled"))?;
        let budget_ms = parse_budget_ms(object.get("budget_ms"))?;
        let config = parse_entries(object.get("config"), "config", false)?;
        let secrets = parse_entries(object.get("secrets"), "secrets", true)?;

        Ok(Self {
            name,
            kind,
            anchor,
            on_error,
            enabled,
            budget_ms,
            config,
            secrets,
        })
    }
}

/// 手工 Debug 只列键名与非敏感字段：派生 Debug 会把 secrets 值写进任何
/// `{:?}` 落点（日志、panic 信息、视图调试打印）。
impl std::fmt::Debug for CapabilityInstanceRecord {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CapabilityInstanceRecord")
            .field("name", &self.name)
            .field("kind", &self.kind)
            .field("anchor", &self.anchor.name())
            .field("on_error", &self.on_error.name())
            .field("enabled", &self.enabled)
            .field("budget_ms", &self.budget_ms)
            .field("config_keys", &self.config.keys().collect::<Vec<_>>())
            .field("secret_keys", &self.secrets.keys().collect::<Vec<_>>())
            .finish()
    }
}

/// name/kind 解析：必填字符串，trim + 小写后过白名单
/// `^[a-z][a-z0-9_-]{0,31}$`（与环境名同形，复用
/// `validate_upstream_name` 后按 `capability_instance.<字段>` 改口）。
fn parse_name_field(value: Option<&serde_json::Value>, key: &str) -> Result<String, Error> {
    let field = format!("{CAPABILITY_PATH}.{key}");
    let raw = match value {
        Some(serde_json::Value::String(text)) => text.clone(),
        Some(_) => {
            return Err(Error::invalid_config(
                &field,
                format!("{key} must be a string (no value is echoed back)"),
            ));
        }
        None => return Err(Error::invalid_config(&field, format!("{key} is required"))),
    };
    let name = raw.trim().to_lowercase();
    // validate 的文案带名字面量（非凭据），只把 field 改口到实体路径。
    crate::domain::environment::validate_upstream_name(&name).map_err(|mut error| {
        error.field = Some(field);
        error
    })?;
    Ok(name)
}

fn parse_anchor(value: Option<&serde_json::Value>) -> Result<Anchor, Error> {
    let field = format!("{CAPABILITY_PATH}.anchor");
    let raw = match value {
        Some(serde_json::Value::String(text)) => text.trim(),
        Some(_) => {
            return Err(Error::invalid_config(
                &field,
                "anchor must be a string (no value is echoed back)".to_string(),
            ));
        }
        None => {
            return Err(Error::invalid_config(
                &field,
                "anchor is required".to_string(),
            ));
        }
    };
    match raw {
        "pre_target" => Ok(Anchor::PreTarget),
        "pre_body" => Ok(Anchor::PreBody),
        "post_body" => Ok(Anchor::PostBody),
        other => Err(Error::invalid_config(
            &field,
            format!("unknown anchor {other:?}: expected pre_target, pre_body or post_body"),
        )),
    }
}

fn parse_on_error(value: Option<&serde_json::Value>) -> Result<OnError, Error> {
    let field = format!("{CAPABILITY_PATH}.on_error");
    match value {
        // 缺省 = fail（与管道默认一致）。
        None => Ok(OnError::Fail),
        Some(serde_json::Value::String(raw)) => match raw.trim() {
            "fail" => Ok(OnError::Fail),
            "skip" => Ok(OnError::Skip),
            other => Err(Error::invalid_config(
                &field,
                format!("unknown on_error {other:?}: expected fail or skip"),
            )),
        },
        Some(_) => Err(Error::invalid_config(
            &field,
            "on_error must be a string (no value is echoed back)".to_string(),
        )),
    }
}

fn parse_enabled(value: Option<&serde_json::Value>) -> Result<bool, Error> {
    let field = format!("{CAPABILITY_PATH}.enabled");
    match value {
        None => Ok(true),
        Some(serde_json::Value::Bool(flag)) => Ok(*flag),
        Some(_) => Err(Error::invalid_config(
            &field,
            "enabled must be a boolean (no value is echoed back)".to_string(),
        )),
    }
}

fn parse_budget_ms(value: Option<&serde_json::Value>) -> Result<Option<u32>, Error> {
    let field = format!("{CAPABILITY_PATH}.budget_ms");
    match value {
        None | Some(serde_json::Value::Null) => Ok(None),
        Some(serde_json::Value::Number(number)) => {
            if number.is_f64() {
                return Err(Error::invalid_config(
                    &field,
                    "budget_ms must be an integer (no value is echoed back)".to_string(),
                ));
            }
            let raw = if let Some(unsigned) = number.as_u64() {
                i64::try_from(unsigned).unwrap_or(i64::MAX)
            } else if let Some(signed) = number.as_i64() {
                signed
            } else {
                return Err(Error::invalid_config(
                    &field,
                    "budget_ms must be an integer (no value is echoed back)".to_string(),
                ));
            };
            let budget = u32::try_from(raw)
                .ok()
                .filter(|budget| (BUDGET_MS_MIN..=BUDGET_MS_MAX).contains(budget));
            budget.map(Some).ok_or_else(|| {
                Error::invalid_config(
                    &field,
                    format!("budget_ms must be in {BUDGET_MS_MIN}..={BUDGET_MS_MAX}"),
                )
            })
        }
        Some(_) => Err(Error::invalid_config(
            &field,
            "budget_ms must be an integer or null (no value is echoed back)".to_string(),
        )),
    }
}

/// config/secrets 解析：缺省/null = `{}`；须对象、条目 ≤32、键 trim 后
/// 非空且 ≤64 字符且 trim 后不重复、值须字符串 ≤4096 字符（secrets 值
/// 另须非空）。错误只报键名，绝不回显值。
fn parse_entries(
    value: Option<&serde_json::Value>,
    key: &str,
    is_secrets: bool,
) -> Result<BTreeMap<String, String>, Error> {
    let field = format!("{CAPABILITY_PATH}.{key}");
    let Some(value) = value else {
        return Ok(BTreeMap::new());
    };
    if value.is_null() {
        return Ok(BTreeMap::new());
    }
    let object = value.as_object().ok_or_else(|| {
        Error::invalid_config(
            &field,
            format!("{key} must be an object (no value is echoed back)"),
        )
    })?;
    if object.len() > ENTRIES_MAX {
        return Err(Error::invalid_config(
            &field,
            format!(
                "{key} has {} entries; the limit is {ENTRIES_MAX}",
                object.len()
            ),
        ));
    }
    let mut out = BTreeMap::new();
    for (raw_key, raw_value) in object {
        let trimmed_key = raw_key.trim();
        if trimmed_key.is_empty() {
            return Err(Error::invalid_config(
                &field,
                format!("{key} key must be non-empty after trimming (no value is echoed back)"),
            ));
        }
        if trimmed_key.chars().count() > KEY_MAX_CHARS {
            return Err(Error::invalid_config(
                &field,
                format!("{key} key {trimmed_key:?} is longer than {KEY_MAX_CHARS} characters"),
            ));
        }
        if out.contains_key(trimmed_key) {
            return Err(Error::invalid_config(
                &field,
                format!("{key} has a duplicate key {trimmed_key:?} after trimming"),
            ));
        }
        let text = raw_value.as_str().ok_or_else(|| {
            Error::invalid_config(
                &field,
                format!("{key}.{trimmed_key} must be a string (no value is echoed back)"),
            )
        })?;
        if is_secrets && text.is_empty() {
            return Err(Error::invalid_config(
                &field,
                format!("{key}.{trimmed_key} must be non-empty (no value is echoed back)"),
            ));
        }
        if text.chars().count() > VALUE_MAX_CHARS {
            return Err(Error::invalid_config(
                &field,
                format!("{key}.{trimmed_key} is longer than {VALUE_MAX_CHARS} characters"),
            ));
        }
        out.insert(trimmed_key.to_string(), text.to_string());
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_valid_instance_round_trips_with_eight_keys() {
        let record = CapabilityInstanceRecord::from_json(&json!({
            "name": "  Signer-A ",
            "kind": "SIGNER",
            "anchor": "post_body",
            "on_error": "skip",
            "enabled": false,
            "budget_ms": 250,
            "config": {"header": "authorization"},
            "secrets": {"sk": "sentinel-secret-xyz"}
        }))
        .unwrap();
        assert_eq!(record.name(), "signer-a");
        assert_eq!(record.kind(), "signer");
        assert_eq!(record.anchor(), Anchor::PostBody);
        assert_eq!(record.on_error(), OnError::Skip);
        assert!(!record.enabled());
        assert_eq!(record.budget_ms(), Some(250));
        assert!(record.has_secrets());
        let json = record.to_json();
        for key in CAPABILITY_KNOWN_FIELDS {
            assert!(json.get(key).is_some(), "{key} must always be present");
        }
        let round = CapabilityInstanceRecord::from_json(&json).unwrap();
        assert_eq!(round, record);
    }

    #[test]
    fn defaults_fill_on_error_enabled_and_empty_maps() {
        let record = CapabilityInstanceRecord::from_json(&json!({
            "name": "signer-a", "kind": "signer", "anchor": "pre_body"
        }))
        .unwrap();
        assert_eq!(record.on_error(), OnError::Fail);
        assert!(record.enabled());
        assert_eq!(record.budget_ms(), None);
        assert!(!record.has_secrets());
        let json = record.to_json();
        assert_eq!(json["on_error"], json!("fail"));
        assert_eq!(json["budget_ms"], json!(null));
        assert_eq!(json["config"], json!({}));
        assert_eq!(json["secrets"], json!({}));
    }

    #[test]
    fn invalid_shapes_fail_with_field_paths_and_without_secret_echo() {
        let base = |patch: serde_json::Value| {
            let mut input = json!({
                "name": "signer-a", "kind": "signer", "anchor": "post_body",
                "secrets": {"sk": "sentinel-secret-xyz"}
            });
            input
                .as_object_mut()
                .unwrap()
                .extend(patch.as_object().unwrap().clone());
            input
        };
        for (input, expected_field) in [
            (
                json!({"kind": "signer", "anchor": "post_body"}),
                "capability_instance.name",
            ),
            (
                json!({"name": "signer-a", "anchor": "post_body"}),
                "capability_instance.kind",
            ),
            (
                json!({"name": "1bad", "kind": "signer", "anchor": "post_body"}),
                "capability_instance.name",
            ),
            (
                json!({"name": "signer-a", "kind": "bad/kind", "anchor": "post_body"}),
                "capability_instance.kind",
            ),
            (
                json!({"name": "signer-a", "kind": "signer"}),
                "capability_instance.anchor",
            ),
            (
                base(json!({"anchor": "nowhere"})),
                "capability_instance.anchor",
            ),
            (base(json!({"anchor": 3})), "capability_instance.anchor"),
            (
                base(json!({"on_error": "explode"})),
                "capability_instance.on_error",
            ),
            (
                base(json!({"enabled": "yes"})),
                "capability_instance.enabled",
            ),
            (
                base(json!({"budget_ms": 0})),
                "capability_instance.budget_ms",
            ),
            (
                base(json!({"budget_ms": 60001})),
                "capability_instance.budget_ms",
            ),
            (
                base(json!({"budget_ms": -5})),
                "capability_instance.budget_ms",
            ),
            (
                base(json!({"budget_ms": 1.5})),
                "capability_instance.budget_ms",
            ),
            (
                base(json!({"budget_ms": "100"})),
                "capability_instance.budget_ms",
            ),
            (base(json!({"config": []})), "capability_instance.config"),
            (
                base(json!({"config": {"k": 7}})),
                "capability_instance.config",
            ),
            (
                base(json!({"secrets": {"sk": ""}})),
                "capability_instance.secrets",
            ),
            (
                base(json!({"secrets": {" sk ": "x", "sk": "y"}})),
                "capability_instance.secrets",
            ),
            (base(json!({"bogus": 1})), "capability_instance.bogus"),
        ] {
            let error = CapabilityInstanceRecord::from_json(&input)
                .err()
                .unwrap_or_else(|| panic!("case {input} unexpectedly passed"));
            assert_eq!(error.field.as_deref(), Some(expected_field), "{input}");
            assert!(
                !error.message.contains("sentinel-secret-xyz"),
                "secret echoed: {input}"
            );
        }
    }

    #[test]
    fn entry_limits_are_enforced_without_echoing_values() {
        let many: serde_json::Map<String, serde_json::Value> =
            (0..33).map(|i| (format!("k{i}"), json!("v"))).collect();
        let error = CapabilityInstanceRecord::from_json(&json!({
            "name": "signer-a", "kind": "signer", "anchor": "post_body",
            "config": many, "secrets": {"sk": "sentinel-secret-xyz"}
        }))
        .unwrap_err();
        assert_eq!(error.field.as_deref(), Some("capability_instance.config"));
        assert!(!error.message.contains("sentinel-secret-xyz"));

        let long_value = "v".repeat(4097);
        let error = CapabilityInstanceRecord::from_json(&json!({
            "name": "signer-a", "kind": "signer", "anchor": "post_body",
            "secrets": {"sk": long_value}
        }))
        .unwrap_err();
        assert_eq!(error.field.as_deref(), Some("capability_instance.secrets"));
    }
}
