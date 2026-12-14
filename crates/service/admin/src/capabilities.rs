//! 扩展能力实例账本域（门面直转发，语义见 manager `capabilities` 域）。

use envboard_engine::Error;
use envboard_protocol::{CapabilityInstancePutReq, CapabilityInstanceView};

use super::AdminService;

impl AdminService {
    pub fn capability_instance_list(&self) -> Result<Vec<CapabilityInstanceView>, Error> {
        self.manager.capability_instance_list()
    }

    pub fn capability_instance_get(&self, name: &str) -> Result<CapabilityInstanceView, Error> {
        self.manager.capability_instance_get(name)
    }

    /// `POST /api/capability-instances`（put 语义，同名整体覆盖）：
    /// `secrets` 缺席 = 清空（见 `CapabilityInstancePutReq` rustdoc）。
    pub fn capability_instance_put(
        &self,
        request: &CapabilityInstancePutReq,
    ) -> Result<CapabilityInstanceView, Error> {
        let body = Self::ledger_value(request)?;
        self.manager.capability_instance_put(&body)
    }

    pub fn capability_instance_delete(&self, name: &str) -> Result<(), Error> {
        self.manager.capability_instance_delete(name)
    }

    /// 已注册能力 kind 清单（宿主装配期注入 Manager 的同一份集合快照）。
    /// 只回 kind 名，不带任何实例/config/secrets 数据；空 = 无可用 kind。
    pub fn capability_kinds(&self) -> Vec<String> {
        self.manager.registered_capability_kinds()
    }
}
