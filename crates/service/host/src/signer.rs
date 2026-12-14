//! 第一个真实扩展能力 kind：`signer`（通用请求头签名）。
//!
//! 为什么住在 host：装配符号只许出现在本 crate（AGENTS.md 第 5 条），而真实
//! kind 的工厂产物属于装配面——engine 只留纯机制（trait / runner / 写集），
//! 不认识任何具体签名业务。`pipeline.rs` 文件头的「形态追认」已预告 host 侧
//! 工厂产物据 ctx 能力面写头的定位，这里就是那份产物。
//!
//! ## 签名算法契约（kind 是代码，版本化；改算法 = 改 kind 契约）
//!
//! 对每一次进入管道的请求，在实例自持的锚点上现算：
//!
//! ```text
//! canonical = METHOD "\n" PATH "\n" sha256hex(body) "\n" ak
//! sig       = hex( HMAC-SHA256(key = sk, msg = canonical) )   // 小写十六进制
//! header[header_name] = sig                                      // Replace 语义
//! ```
//!
//! - `METHOD`：[`RequestCtx::method`]（构造期已大写）；
//! - `PATH`：[`RequestCtx::path`]（含 query 的原始路径串）；
//! - `body`：[`RequestCtx::request_body`]——锚点在 io 之前（pre_body /
//!   pre_target）时 body 尚未读到，按**空体**签（规范串里是空串的 sha256）；
//!   post_body 时是读到的请求体。调用方要用体签名就把锚点选 post_body，
//!   这是实例配置（anchor）的语义，不是工厂的默认；
//! - `ak`：实例凭据 `ak`，原样拼进规范串末段（已绑进签名，不单独成头）；
//! - `sk`：实例凭据 `sk`，只作 HMAC 密钥，永不出现在任何头、日志、轨迹或
//!   错误里（凭据只进不出）。
//!
//! `config` 仅认一个键 `header`：目标头名（缺省 `authorization`，小写化，须是
//! 合法 token 头名，否则工厂拒绝建造）。其余 config 键放行不读——kind 演进
//! 时加键不破旧账本。
//!
//! HMAC 不引新 crate：直接用 engine 既有 `sha256::digest` 手写（key 超 64
//! 字节先哈希、ipad/opad 异或、两段哈希），实现就在本文件私有函数里。
//!
//! ## 错误纪律
//!
//! 工厂 `build` 的 Err 原文会被 `build_from_specs` 丢弃、只发固定文案
//! （「factory rejected this instance configuration」），所以本文件任何错误
//! 文本都不拼 secret 值；必填凭据（`ak` / `sk`）缺失或为空同样由
//! `build_from_specs` 按 `required_secrets` 点名拒绝（只报键名，不回显值）。

use std::sync::Arc;

use async_trait::async_trait;

use envboard_engine::pipeline::{
    Anchor, Capability, CapabilityFactory, CapabilityInstanceSpec, Control, Fault, Field, Mode,
    OnError, RequestCtx, WriteClaim, WriteSet,
};

/// kind 注册名（进轨迹、账本与装配错误点名）。
pub const KIND: &str = "signer";

/// `header` 缺省目标头。
const DEFAULT_HEADER: &str = "authorization";

/// RFC 7230 token 特殊字符（头名合法字符，减去字母数字与 `!#$%&'*+-.^_`|~`）。
const TOKEN_SPECIALS: &[u8] = b"!#$%&'*+-.^_`|~";

/// 通用头签名步：自持 ak/sk/头名/锚点/失败策略，建造时与 spec 对齐后 immutable。
///
/// `anchor` / `on_error` 是工厂建造时从 spec 自持的声明——`build_from_specs`
/// 逐项核对产物与 spec 相等，不等整次拒绝，所以这里没有任何「回退默认」的
/// 余地：spec 给什么就持什么。
struct HeaderSigner {
    header_name: String,
    anchor: Anchor,
    on_error: OnError,
    ak: String,
    sk: String,
}

impl HeaderSigner {
    /// 规范串（算法契约的唯一实现；测试与整链期望值都从这里独立复算对照）。
    /// body 的 sha256 先摘要再拼接：规范串不含体明文，签名不回显体内容。
    fn canonical(&self, method: &str, path: &str, body: &[u8]) -> String {
        format!(
            "{method}\n{path}\n{}\n{}",
            envboard_engine::sha256::hex(body),
            self.ak
        )
    }

    fn signature(&self, method: &str, path: &str, body: &[u8]) -> String {
        let canonical = self.canonical(method, path, body);
        hex_lower(&hmac_sha256(self.sk.as_bytes(), canonical.as_bytes()))
    }
}

#[async_trait]
impl Capability for HeaderSigner {
    fn kind(&self) -> &str {
        KIND
    }

    fn writes(&self) -> WriteSet {
        WriteSet::new(vec![WriteClaim::keyed(
            Field::Header,
            &self.header_name,
            Mode::Replace,
        )])
    }

    fn anchor(&self) -> Anchor {
        self.anchor
    }

    fn error_policy(&self) -> OnError {
        self.on_error
    }

    async fn on_request(&self, ctx: &mut RequestCtx<'_>) -> Result<Control, Fault> {
        // 先把三个签名输入物化（借用期与 set_header 的 &mut 不重叠）。
        let method = ctx.method().to_owned();
        let path = ctx.path().to_owned();
        // io 之前 body 未读：按空体签（见模块文档契约）。
        let body: Vec<u8> = ctx.request_body().unwrap_or(&[]).to_vec();
        let sig = self.signature(&method, &path, &body);
        ctx.set_header(&self.header_name, &sig)
            .map_err(|undeclared| Fault::new(502, undeclared.to_string()))?;
        Ok(Control::Continue)
    }
}

/// `signer` 工厂：只做头名校验与 spec 取材；ak/sk 必填由
/// `build_from_specs` 按 [`CapabilityFactory::required_secrets`] 统一拒绝。
#[derive(Debug, Default)]
pub struct SignerFactory;

impl CapabilityFactory for SignerFactory {
    fn build(&self, spec: &CapabilityInstanceSpec) -> Result<Arc<dyn Capability>, String> {
        let header_name = normalize_header_name(spec.config.get("header").map(String::as_str))?;
        // required_secrets 已保证 ak/sk 非空（build_from_specs 前置拒绝）；
        // 这里取不到也只回固定文案，绝不把值拼进错误。
        let ak = spec
            .secrets
            .get("ak")
            .ok_or_else(|| "signer: missing ak".to_owned())?;
        let sk = spec
            .secrets
            .get("sk")
            .ok_or_else(|| "signer: missing sk".to_owned())?;
        Ok(Arc::new(HeaderSigner {
            header_name,
            anchor: spec.anchor,
            on_error: spec.on_error,
            ak: ak.to_owned(),
            sk: sk.to_owned(),
        }))
    }

    fn required_secrets(&self) -> &'static [&'static str] {
        &["ak", "sk"]
    }
}

/// 目标头名归一：缺省 `authorization`；给了则 trim + 小写化后按 RFC 7230
/// token 校验（非空、每个字节是 `tchar`）。错误只回结构信息（长度/是否合法），
/// 不回显非法值本身以外的东西——调用方原文本来就会丢弃，这里保持防御性
/// 纪律即可。
fn normalize_header_name(raw: Option<&str>) -> Result<String, String> {
    let name = raw
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .unwrap_or(DEFAULT_HEADER)
        .to_ascii_lowercase();
    if !is_token(&name) {
        return Err(format!(
            "signer: header name is not a valid token ({} chars)",
            name.chars().count()
        ));
    }
    Ok(name)
}

fn is_token(name: &str) -> bool {
    !name.is_empty()
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || TOKEN_SPECIALS.contains(&b))
}

/// HMAC-SHA-256（RFC 2104）：借 engine 既有 `sha256::digest`，不引新 crate。
/// key 长于块大小（64）先哈希；不足补零到 64；inner = (key⊕ipad)‖msg，
/// outer = (key⊕opad)‖inner_digest。
fn hmac_sha256(key: &[u8], message: &[u8]) -> [u8; 32] {
    let mut block = [0u8; 64];
    if key.len() > 64 {
        block[..32].copy_from_slice(&envboard_engine::sha256::digest(key));
    } else {
        block[..key.len()].copy_from_slice(key);
    }
    let mut inner: Vec<u8> = Vec::with_capacity(64 + message.len());
    inner.extend(block.iter().map(|byte| byte ^ 0x36));
    inner.extend_from_slice(message);
    let inner_digest = envboard_engine::sha256::digest(&inner);
    let mut outer: Vec<u8> = Vec::with_capacity(64 + 32);
    outer.extend(block.iter().map(|byte| byte ^ 0x5c));
    outer.extend_from_slice(&inner_digest);
    envboard_engine::sha256::digest(&outer)
}

fn hex_lower(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        out.push_str(&format!("{byte:02x}"));
    }
    out
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use super::*;
    use envboard_engine::pipeline::{CapabilityRegistry, CapabilitySecrets, build_from_specs};

    /// RFC 4231 测试用例 1：key = 20 × 0x0b，data = "Hi There"。
    /// 期望值出自 RFC 4231 §4.2（HMAC-SHA-256）。
    #[test]
    fn hmac_rfc4231_case1() {
        let key = [0x0bu8; 20];
        assert_eq!(
            hex_lower(&hmac_sha256(&key, b"Hi There")),
            concat!(
                "b0344c61d8db38535ca8afceaf0bf12b881dc200c9833",
                "da726e9376c2e32cff7"
            )
        );
    }

    /// RFC 4231 测试用例 2：key = "Jefe"，data = "what do ya want for nothing?".
    /// 期望值出自 RFC 4231 §4.3（HMAC-SHA-256）。
    #[test]
    fn hmac_rfc4231_case2_jefe() {
        assert_eq!(
            hex_lower(&hmac_sha256(b"Jefe", b"what do ya want for nothing?")),
            concat!(
                "5bdcc146bf60754e6a042426089575c75a003f089d2739839",
                "dec58b964ec3843"
            )
        );
    }

    /// RFC 4231 测试用例 6：key = 131 × 0xaa（长于块大小，须先哈希），
    /// data = "Test Using Larger Than Block-Size Key - Hash Key First"。
    /// 期望值出自 RFC 4231 §4.7（HMAC-SHA-256）——覆盖 key>64 先哈希分支。
    #[test]
    fn hmac_rfc4231_case6_long_key() {
        let key = [0xaau8; 131];
        assert_eq!(
            hex_lower(&hmac_sha256(
                &key,
                b"Test Using Larger Than Block-Size Key - Hash Key First"
            )),
            concat!(
                "60e431591ee0b67f0d8a26aacbf5b77f8e0bc6213728c5140546",
                "040f0ee37f54"
            )
        );
    }

    fn spec_with(
        header: Option<&str>,
        ak: Option<&str>,
        sk: Option<&str>,
    ) -> CapabilityInstanceSpec {
        let mut config = BTreeMap::new();
        if let Some(header) = header {
            config.insert("header".to_owned(), header.to_owned());
        }
        let mut secrets = BTreeMap::new();
        if let Some(ak) = ak {
            secrets.insert("ak".to_owned(), ak.to_owned());
        }
        if let Some(sk) = sk {
            secrets.insert("sk".to_owned(), sk.to_owned());
        }
        CapabilityInstanceSpec {
            kind: KIND.to_owned(),
            instance: "signer-a".to_owned(),
            anchor: Anchor::PostBody,
            on_error: OnError::Fail,
            enabled: true,
            seq: 0,
            budget_ms: None,
            config,
            secrets: CapabilitySecrets::new(secrets),
        }
    }

    fn claims_of(capability: &dyn Capability) -> String {
        capability
            .writes()
            .claims()
            .iter()
            .map(|claim| format!("{:?}/{:?}/{:?}", claim.field, claim.key, claim.mode))
            .collect::<Vec<_>>()
            .join(",")
    }

    #[test]
    fn build_defaults_header_and_keeps_spec_anchor_policy() {
        let factory = SignerFactory;
        let built = factory
            .build(&spec_with(None, Some("ak-1"), Some("sk-1")))
            .expect("build with default header");
        assert_eq!(built.kind(), "signer");
        assert_eq!(built.anchor(), Anchor::PostBody);
        assert_eq!(built.error_policy(), OnError::Fail);
        assert_eq!(
            claims_of(built.as_ref()),
            "Header/Some(\"authorization\")/Replace"
        );
    }

    #[test]
    fn build_lowercases_header_name() {
        let factory = SignerFactory;
        let built = factory
            .build(&spec_with(Some("X-Signature"), Some("ak"), Some("sk")))
            .unwrap();
        assert_eq!(
            claims_of(built.as_ref()),
            "Header/Some(\"x-signature\")/Replace"
        );
    }

    #[test]
    fn build_rejects_illegal_header_names() {
        let factory = SignerFactory;
        for bad in ["bad header", "bad:name", "bad/name", "bad\u{0}name"] {
            assert!(
                factory
                    .build(&spec_with(Some(bad), Some("ak"), Some("sk")))
                    .is_err(),
                "{bad:?} must be rejected"
            );
        }
        // 空串配置走缺省（trim 后空视为没给），不算非法。
        assert!(
            factory
                .build(&spec_with(Some("  "), Some("ak"), Some("sk")))
                .is_ok()
        );
    }

    /// ak/sk 必填由 build_from_specs 统一拒绝：错误只点名 kind/instance 与
    /// 缺失键名，绝不回显任何 secret 值（哨兵值断言）。
    #[test]
    fn missing_secrets_rejected_by_build_from_specs_without_echo() {
        let mut registry = CapabilityRegistry::new();
        registry.register(KIND, Arc::new(SignerFactory)).unwrap();
        let cache = envboard_engine::pipeline::new_capability_cache();
        // 缺 ak（只有哨兵 sk）。
        let error = build_from_specs(
            &[spec_with(None, None, Some("sentinel-sk-xyz"))],
            &registry,
            &cache,
        )
        .unwrap_err();
        assert!(error.contains("signer/signer-a"), "{error}");
        assert!(error.contains("ak"), "{error}");
        assert!(
            !error.contains("sentinel-sk-xyz"),
            "错误不得回显 secret：{error}"
        );
        // 缺 sk（只有哨兵 ak）。
        let error = build_from_specs(
            &[spec_with(None, Some("sentinel-ak-xyz"), None)],
            &registry,
            &cache,
        )
        .unwrap_err();
        assert!(error.contains("signer/signer-a"), "{error}");
        assert!(error.contains("sk"), "{error}");
        assert!(
            !error.contains("sentinel-ak-xyz"),
            "错误不得回显 secret：{error}"
        );
        // 空值同样算缺失。
        assert!(
            build_from_specs(&[spec_with(None, Some(""), Some("sk"))], &registry, &cache).is_err()
        );
    }

    /// 非法头名经 build_from_specs：工厂 Err 原文被丢弃，只发固定文案并点名实例。
    #[test]
    fn illegal_header_rejected_through_build_from_specs_with_fixed_text() {
        let mut registry = CapabilityRegistry::new();
        registry.register(KIND, Arc::new(SignerFactory)).unwrap();
        let error = build_from_specs(
            &[spec_with(Some("bad header"), Some("ak"), Some("sk"))],
            &registry,
            &cache(),
        )
        .unwrap_err();
        assert_eq!(
            error,
            "capability signer/signer-a: factory rejected this instance configuration"
        );
    }

    fn cache() -> envboard_engine::pipeline::CapabilityCache {
        envboard_engine::pipeline::new_capability_cache()
    }

    /// 双实例同环境异头装配通过；同头 Replace 冲突由 assemble 点名双方拒绝
    /// （机制本身在 engine pipeline 测试已有用例，这里只证真实工厂的写集）。
    #[test]
    fn dual_instances_distinct_headers_pass_same_header_conflicts() {
        let factory = SignerFactory;
        let a = factory
            .build(&spec_with(
                Some("authorization"),
                Some("ak-a"),
                Some("sk-a"),
            ))
            .unwrap();
        let mut spec_b = spec_with(Some("x-signature"), Some("ak-b"), Some("sk-b"));
        spec_b.instance = "signer-b".to_owned();
        spec_b.seq = 1;
        let b = factory.build(&spec_b).unwrap();
        let steps = vec![
            envboard_engine::pipeline::Step::extension("signer", "signer-a", 0, None, a),
            envboard_engine::pipeline::Step::extension("signer", "signer-b", 1, None, b),
        ];
        assert!(envboard_engine::pipeline::assemble(steps).is_ok());

        // 同头：两实例同写 authorization/Replace → assemble 响亮点名双方。
        let mut registry = CapabilityRegistry::new();
        registry.register(KIND, Arc::new(SignerFactory)).unwrap();
        let mut spec_b2 = spec_with(Some("Authorization"), Some("ak-b"), Some("sk-b"));
        spec_b2.instance = "signer-b".to_owned();
        spec_b2.seq = 1;
        let error = build_from_specs(
            &[
                spec_with(Some("authorization"), Some("ak-a"), Some("sk-a")),
                spec_b2,
            ],
            &registry,
            &cache(),
        )
        .unwrap_err();
        assert!(error.contains("signer/signer-a"), "{error}");
        assert!(error.contains("signer/signer-b"), "{error}");
        assert!(error.contains("authorization"), "{error}");
    }

    /// 规范串与签名对固定输入钉死（独立复算口径与整链测试同源）：
    /// canonical = "GET\n/path?x=1\n<sha256hex(body)>\nak-1"，sig = HMAC(sk)。
    #[test]
    fn canonical_and_signature_are_pinned() {
        let signer = HeaderSigner {
            header_name: "authorization".to_owned(),
            anchor: Anchor::PostBody,
            on_error: OnError::Fail,
            ak: "ak-1".to_owned(),
            sk: "sk-1".to_owned(),
        };
        let body = b"hello";
        let expected_canonical = format!(
            "GET\n/path?x=1\n{}\nak-1",
            envboard_engine::sha256::hex(body)
        );
        assert_eq!(
            signer.canonical("GET", "/path?x=1", body),
            expected_canonical
        );
        let expected = hex_lower(&hmac_sha256(b"sk-1", expected_canonical.as_bytes()));
        assert_eq!(signer.signature("GET", "/path?x=1", body), expected);
        assert_eq!(expected.len(), 64);
    }
}
