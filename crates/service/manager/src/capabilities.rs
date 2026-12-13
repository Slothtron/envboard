//! 域：扩展能力实例账本（capability instance library）—— 清单、读取、保存与删除。
//!
//! 收什么：`capability_instance_list` / `capability_instance_get` /
//! `capability_instance_put` / `capability_instance_delete`，以及本域私有的
//! 视图构造与引用查询。
//!
//! 与代理账本同构：账本是唯一真相；同名即整体覆盖；引用它的运行中环境经
//! `hot_update_engine` 当场换快照；被引用时删除一律拒绝并点名引用方。
//! 凭据只进不出：事件只带 `{name, kind}`，日志只打 name/kind 与 has_secrets
//! 布尔，视图只有 `has_secrets` 布尔。kind 注册校验分工（B9 双保险）：
//! `put` 在写入账本前按宿主注入的已注册 kind 集合前置拒绝（错误只点名
//! kind）；账本载入**不**校验（`Manager::new` 只做实体形状校验，手改状态
//! 文件带进来的未知 kind 由装配期整次拒绝、旧快照保留——D16）。

use envboard_engine::domain::{CapabilityInstanceRecord, Environment, validate_upstream_name};
use envboard_engine::{Error, ErrorCode, LogLevel};
use envboard_protocol::CapabilityInstanceView;
use serde_json::{Value, json};

use crate::manager::Manager;
use crate::state::PersistedState;
use envboard_events::ControlEvent;

impl Manager {
    /// 能力实例清单（按名字序，与账本存储顺序一致）。
    pub fn capability_instance_list(&self) -> Result<Vec<CapabilityInstanceView>, Error> {
        let state = self.state.lock().unwrap();
        Ok(state
            .capabilities
            .iter()
            .filter_map(|raw| self.capability_view_of(&state, raw).ok())
            .collect())
    }

    pub fn capability_instance_get(&self, name: &str) -> Result<CapabilityInstanceView, Error> {
        validate_upstream_name(name)
            .map_err(|error| retitle_field(error, "capability_instance.name"))?;
        let state = self.state.lock().unwrap();
        let raw = state
            .capability_instance_entry(name)
            .cloned()
            .ok_or_else(|| self.capability_not_found(name))?;
        self.capability_view_of(&state, &raw)
    }

    /// 保存（创建/整体替换）一条能力实例：校验 → 账本 → 持久化 → 热应用引用环境。
    ///
    /// put = 整体覆盖（secrets 缺席=清空，见 `CapabilityInstancePutReq` rustdoc）。
    /// 热应用失败只留 invalid_config 标记、旧快照继续服务——返回成功不等于已生效。
    pub fn capability_instance_put(&self, body: &Value) -> Result<CapabilityInstanceView, Error> {
        let record = CapabilityInstanceRecord::from_json(body)?;
        // B9 前置拒绝：kind 不在宿主注入的已注册集合里，建实例即拒——
        // 不等装配期才整次失败、更不让环境启动/热更被它拖垮。错误只点名
        // kind，绝不回显 config/secrets 的任何值（凭据只进不出）。
        let kind = record.kind();
        let registered = self
            .registered_capability_kinds
            .lock()
            .unwrap()
            .contains(kind);
        if !registered {
            return Err(Error::invalid_config(
                "capability_instance.kind",
                format!("capability instance kind {kind:?} is not registered"),
            ));
        }
        let json = record.to_json();
        let name = record.name().to_string();
        let kind = record.kind().to_string();
        let has_secrets = record.has_secrets();

        let affected = {
            let state = self.state.lock().unwrap();
            self.environments_bound_capability_locked(&state, &name)
        };
        let affected: Vec<&str> = affected.iter().map(String::as_str).collect();
        let _lifecycle = self.try_lock_lifecycle(&affected)?;
        let event_name = name.clone();
        let event_kind = kind.clone();
        self.transact(
            |_| ControlEvent::Custom {
                kind: "capability/saved".to_string(),
                payload: json!({ "name": event_name, "kind": event_kind }),
            },
            |state| {
                match state
                    .capabilities
                    .iter_mut()
                    .find(|raw| raw.get("name").and_then(Value::as_str) == Some(name.as_str()))
                {
                    Some(existing) => *existing = json.clone(),
                    None => state.capabilities.push(json.clone()),
                }
                state.capabilities.sort_by_key(|raw| {
                    raw.get("name")
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .to_string()
                });
                Ok(())
            },
        )?;

        self.logger.log(
            LogLevel::Info,
            &format!(
                "saved capability instance {name} ({kind}, secrets: {}); {} referencing \
                 environment(s) hot-applied",
                if has_secrets { "yes" } else { "no" },
                affected.len(),
            ),
        );
        for env in affected {
            self.hot_update_engine(env)?;
        }
        self.capability_instance_get(&name)
    }

    /// 删除能力实例。被任何环境引用时拒绝并**点名全部引用方**：
    /// 静默摘除会让引用方悄悄失去已装配的扩展步。
    pub fn capability_instance_delete(&self, name: &str) -> Result<(), Error> {
        validate_upstream_name(name)
            .map_err(|error| retitle_field(error, "capability_instance.name"))?;
        let name = name.to_string();
        self.transact(
            |_| ControlEvent::Custom {
                kind: "capability/deleted".to_string(),
                payload: json!({ "name": name }),
            },
            |state| {
                let referencing = self.environments_bound_capability_locked(state, &name);
                if !referencing.is_empty() {
                    return Err(Error::new(
                        ErrorCode::Conflict,
                        format!(
                            "capability instance {name:?} is referenced by environment(s) \
                             {referencing:?}; unbind them first"
                        ),
                    ));
                }
                if state.capability_instance_entry(&name).is_none() {
                    return Err(self.capability_not_found(&name));
                }
                state
                    .capabilities
                    .retain(|raw| raw.get("name").and_then(Value::as_str) != Some(name.as_str()));
                Ok(())
            },
        )?;
        self.logger.log(
            LogLevel::Info,
            &format!("deleted capability instance {name}"),
        );
        Ok(())
    }

    fn capability_view_of(
        &self,
        state: &PersistedState,
        raw: &Value,
    ) -> Result<CapabilityInstanceView, Error> {
        let record = CapabilityInstanceRecord::from_json(raw)?;
        Ok(CapabilityInstanceView {
            name: record.name().to_string(),
            kind: record.kind().to_string(),
            anchor: record.anchor().name().to_string(),
            on_error: record.on_error().name().to_string(),
            enabled: record.enabled(),
            budget_ms: record.budget_ms(),
            has_secrets: record.has_secrets(),
            references: self.environments_bound_capability_locked(state, record.name()),
        })
    }

    fn capability_not_found(&self, name: &str) -> Error {
        Error::at(
            ErrorCode::NotFound,
            "capability_instance",
            format!("capability instance {name:?} does not exist"),
        )
    }

    /// 引用某条能力实例的全部环境名（热应用的影响面）。
    fn environments_bound_capability_locked(
        &self,
        state: &PersistedState,
        name: &str,
    ) -> Vec<String> {
        state
            .environments
            .iter()
            .filter_map(|raw| Environment::from_json(raw).ok())
            .filter(|environment| environment.capabilities().iter().any(|bound| bound == name))
            .map(|environment| environment.name().to_string())
            .collect()
    }
}

/// domain 层的名字白名单报错带着 `environment.upstream` 字段路径；实体侧
/// 校验语义相同，只把路径改到 `capability_instance.name`。
fn retitle_field(mut error: Error, field: &str) -> Error {
    error.field = Some(field.to_string());
    error
}
