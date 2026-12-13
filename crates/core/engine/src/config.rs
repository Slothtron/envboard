//! 引擎配置的编译与快照。
//!
//! 配置只在进入引擎时编译一次：归一化输入 → 规则解析 → 凭据校验 →
//! 不可变快照（ArcSwap 换入即生效，数据面每请求取快照）。非法配置在编译期
//! 响亮失败（invalid_config 附字段路径），线上旧快照继续服务 —— v2 的
//! "失败保留旧快照 + config_error"语义在此延续，差别只剩"旧快照"在内存里。
//!
//! 输入假定已由管理面归一化（domain 模块是唯一归一化者，引擎不再做
//! 第二份默认值）；引擎只增加"编译"这一步：解析规则文本、校验凭据成对。

use std::collections::BTreeMap;

use serde::Serialize;

use crate::proxy::Listen;
use crate::sha256;
use crate::{Error, ErrorCode, UpstreamSpec};

use std::sync::Arc;

use crate::hosts;
use crate::http::MAX_BODY_BYTES;
use crate::pipeline::Pipeline;

/// 引擎实例的完整输入（环境的外部字段 + 进程内的装配素材）。无环境名 ——
/// 实例不知道自己是哪个环境，这条 v2 纪律保留：环境身份只属于管理面。
#[derive(Clone)]
pub struct EngineConfig {
    pub listen: Listen,
    /// 已归一化的完整域名清单（空 = 全部严格校验）。
    pub insecure_hosts: Vec<String>,
    /// MITM 白名单（空 = 全部解密；非空 = 只解密名单内的域名，其余 CONNECT 直通）。
    pub mitm_hosts: Vec<String>,
    pub proxy_user: Option<String>,
    pub proxy_password: Option<String>,
    /// 上游二级代理绑定（None = 直连）。凭据成对由这里再校验一道。
    pub upstream: Option<UpstreamSpec>,
    /// hosts 风格规则文本（crate::rules 模块文档 的 BNF）；None = 不带规则。
    pub rules_text: Option<String>,
    /// 缓冲体上限的显式值（None = 引擎默认 MAX_BODY_BYTES）。
    pub max_buffered_body: Option<usize>,
    /// 抓包开关（只控记录：关 = 停止记录新请求，不清空已有记录）。
    pub capture: bool,
    /// 抓包缓冲字节预算（0 = 默认 256 MiB）。
    pub capture_budget: usize,
    /// 抓包入队通知（S3）：每入队一条记录回调一次，给同进程读侧做「有新行」的提醒。
    /// None = 不通知（桌面/测试不需要）。
    pub capture_notify: Option<crate::capture::CaptureNotify>,
    /// 扩展能力工厂注册表（后端注入，同 capture_notify 先例）。不进
    /// CompiledConfig（快照只留编译产物 pipeline）。
    pub capability_registry: Arc<crate::pipeline::CapabilityRegistry>,
    /// 扩展能力实例清单（按数组原序进摘要；enabled=false 不建造）。
    pub capabilities: Vec<crate::pipeline::CapabilityInstanceSpec>,
    /// 能力实例缓存（start 先行建、移入 Shared；apply 入口以
    /// Shared 的缓存覆盖本字段——见 engine::EngineInstance）。
    pub capability_cache: crate::pipeline::CapabilityCache,
}

impl Default for EngineConfig {
    fn default() -> Self {
        EngineConfig {
            listen: Listen::localhost(0),
            insecure_hosts: Vec::new(),
            mitm_hosts: Vec::new(),
            proxy_user: None,
            proxy_password: None,
            upstream: None,
            rules_text: None,
            max_buffered_body: None,
            capture: false,
            capture_budget: 0,
            capture_notify: None,
            capability_registry: Arc::new(crate::pipeline::CapabilityRegistry::new()),
            capabilities: Vec::new(),
            capability_cache: crate::pipeline::new_capability_cache(),
        }
    }
}

/// 编译后的不可变快照：ArcSwap 换入的就是它。
pub struct CompiledConfig {
    pub listen: Listen,
    pub insecure_hosts: Vec<String>,
    /// MITM 白名单（空 = 全部解密）。
    pub mitm_hosts: Vec<String>,
    /// 上游二级代理（None = 直连）；每请求播种进 ConnectTarget。
    pub upstream: Option<UpstreamSpec>,
    /// 抓包开关（快照值；apply 热切换生效）。
    pub capture: bool,
    /// hosts 规则查找表（connect 路径直调改写）。
    pub rules: BTreeMap<String, String>,
    pub max_buffered_body: usize,
    /// 步进管道（compile 末尾 assemble 内置三步，随快照原子换入）。
    pub pipeline: Arc<Pipeline>,
    /// 凭据对；None = 不启用鉴权。secret 只在比对时读取。
    auth: Option<(String, Vec<u8>)>,
    pub config_hash: String,
}

impl CompiledConfig {
    pub fn auth_required(&self) -> bool {
        self.auth.is_some()
    }

    /// 按域名放宽判定：SNI 优先、无 SNI 回退上连地址、SNI 存在未命中不回退。
    /// 判定与 v2 同一份实现（rules 的 insecure_matches）。
    /// 内核能力：放宽只经这个一等字段，没有任何全局开关。
    pub fn is_insecure(&self, sni: Option<&str>, address: Option<&str>) -> bool {
        crate::rules::insecure_matches(&self.insecure_hosts, sni, address)
    }

    /// MITM 白名单判定：空名单 = 全部解密（默认）；非空 = **完全等于**名单里的
    /// 某一项才解密，其余一律直通。与 `insecure_hosts` 共用归一化与匹配规则
    /// （逐条点名、不接受通配符）。
    pub fn mitm_allowed(&self, host: &str) -> bool {
        self.mitm_hosts.is_empty()
            || crate::rules::insecure_matches(&self.mitm_hosts, Some(host), None)
    }

    /// 比对凭据：user 与 secret 都是定长时间比较。
    pub fn check_credentials(&self, user: &str, password: &[u8]) -> bool {
        match &self.auth {
            None => true,
            Some((expected_user, expected)) => {
                sha256::digest(user.as_bytes()) == sha256::digest(expected_user.as_bytes())
                    && constant_time_eq(expected, password)
            }
        }
    }
}

fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let mut acc = 0u8;
    for (left, right) in a.iter().zip(b) {
        acc |= left ^ right;
    }
    acc == 0
}

/// 编译：校验凭据成对 → 解析规则 → config_hash。任何一步失败即 Err，
/// 调用方保留旧快照。
pub fn compile(config: &EngineConfig) -> Result<CompiledConfig, Error> {
    let auth = match (&config.proxy_user, &config.proxy_password) {
        (None, None) => None,
        (Some(user), Some(password)) => {
            if user.is_empty() {
                return Err(Error::new(
                    ErrorCode::InvalidConfig,
                    "proxy_user: empty user name is not a credential".to_string(),
                ));
            }
            Some((user.clone(), password.clone().into_bytes()))
        }
        (Some(_), None) => {
            return Err(Error::new(
                ErrorCode::InvalidConfig,
                "proxy_user is set without proxy_password: credentials come in pairs".to_string(),
            ));
        }
        (None, Some(_)) => {
            return Err(Error::new(
                ErrorCode::InvalidConfig,
                "proxy_password is set without proxy_user: credentials come in pairs".to_string(),
            ));
        }
    };

    let rules = hosts::rules_table(config.rules_text.as_deref());

    let max_buffered_body = config.max_buffered_body.unwrap_or(MAX_BODY_BYTES);
    if max_buffered_body == 0 {
        return Err(Error::new(
            ErrorCode::InvalidConfig,
            "max_buffered_body must be positive; drop-to-zero buffering is not a mode".to_string(),
        ));
    }
    // 上游代理凭据成对（管理面已校验，这里防御第二道）。
    if let Some(upstream) = &config.upstream
        && upstream.user.is_some() != upstream.password.is_some()
    {
        return Err(Error::new(
            ErrorCode::InvalidConfig,
            "upstream proxy credentials come in pairs: user and password must be \
             set or absent together"
                .to_string(),
        ));
    }
    #[derive(Serialize)]
    struct HashUpstream<'a> {
        host: &'a str,
        port: u16,
        user: Option<&'a str>,
        secret_digest: Option<String>,
    }
    #[derive(Serialize)]
    struct HashShape<'a> {
        listen: &'a Listen,
        insecure_hosts: &'a [String],
        mitm_hosts: &'a [String],
        rules: &'a BTreeMap<String, String>,
        max_buffered_body: usize,
        auth: Option<(&'a str, String)>,
        upstream: Option<HashUpstream<'a>>,
        // capabilities 只进摘要，与 api::EngineSpec::hashable_json 同构
        // （同一 CapabilityHashShape）：原序、无 seq 键、明文不进序列化。
        capabilities: Vec<crate::pipeline::CapabilityHashShape<'a>>,
    }
    let shape = HashShape {
        listen: &config.listen,
        insecure_hosts: &config.insecure_hosts,
        mitm_hosts: &config.mitm_hosts,
        rules: &rules,
        max_buffered_body,
        auth: auth
            .as_ref()
            .map(|(user, secret)| (user.as_str(), sha256::hex(secret))),
        upstream: config.upstream.as_ref().map(|upstream| HashUpstream {
            host: &upstream.host,
            port: upstream.port,
            user: upstream.user.as_deref(),
            secret_digest: upstream
                .password
                .as_deref()
                .map(|password| sha256::hex(password.as_bytes())),
        }),
        capabilities: crate::pipeline::capability_hash_shapes(&config.capabilities),
    };
    let canonical = serde_json::to_vec(&shape).map_err(|e| {
        Error::new(
            ErrorCode::InternalError,
            format!("config is not serializable: {e}"),
        )
    })?;
    let config_hash = sha256::hex(&canonical);
    // 管道在编译末尾组装（纯函数，失败响亮、旧快照保留）：内置三步 +
    // enabled 扩展实例经 build_from_specs 单次 assemble；未知 kind 整次
    // 编译失败。HashShape 不含 pipeline 本身，config_hash 口径不变
    // （capabilities 只以摘要条目进哈希）。
    let pipeline = Arc::new(
        crate::pipeline::build_from_specs(
            &config.capabilities,
            &config.capability_registry,
            &config.capability_cache,
        )
        .map_err(|reason| Error::new(ErrorCode::InvalidConfig, reason))?,
    );

    Ok(CompiledConfig {
        listen: config.listen,
        insecure_hosts: config.insecure_hosts.clone(),
        mitm_hosts: config.mitm_hosts.clone(),
        upstream: config.upstream.clone(),
        capture: config.capture,
        rules,
        max_buffered_body,
        pipeline,
        auth,
        config_hash,
    })
}
