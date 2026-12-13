//! 内置业务步三件（设计 §4.6）：HostsRewrite / TlsPolicy / Capture。
//!
//! 业务步只经 [`RequestCtx`] 视图读写；发射时机（RequestUpstream +
//! tls/insecure、capture/saved 之后接 ResponseHead）由 runner 固定位置
//! 与出站序定版，步本身只写槽/组装记录。

use std::sync::Arc;

use async_trait::async_trait;
use envboard_events::DataEvent;

use super::{
    Anchor, Capability, Control, Fault, Field, OnError, Outcome, RequestCtx, Step, TargetPatch,
    WriteClaim, WriteSet,
};
use crate::target::TlsPolicy;

/// hosts 规则修订：PreTarget、seq=0、独占写 Target。命中改 resolved_addr；
/// 脏规则（非 IP 字面量）以 Fault{502, reason 逐字} 失败（fail-closed）。
pub struct HostsRewrite;

#[async_trait]
impl Capability for HostsRewrite {
    fn kind(&self) -> &str {
        "hosts-rewrite"
    }
    fn writes(&self) -> WriteSet {
        WriteSet::new(vec![WriteClaim::exclusive(Field::Target)])
    }
    fn anchor(&self) -> Anchor {
        Anchor::PreTarget
    }
    async fn on_request(&self, ctx: &mut RequestCtx<'_>) -> Result<Control, Fault> {
        // hosts::apply 直接吃 ConnectTarget：ctx 内部以 Arc 持有，经克隆
        // 修订后只把 resolved_addr 意图写回（其余字段不经此步变动）。
        let mut target = ctx.target_arc().as_ref().clone();
        crate::hosts::apply(&ctx.cfg().rules, &mut target)
            .map_err(|reason| Fault::new(502, reason))?;
        ctx.set_target(TargetPatch {
            resolved_addr: Some(target.resolved_addr),
        })
        .map_err(|undeclared| Fault::new(502, undeclared.to_string()))?;
        Ok(Control::Continue)
    }
}

/// TLS 策略判定：PreTarget、seq=1（须在 HostsRewrite 之后吃终址）、独占写
/// TlsPolicy；永不失败。RequestUpstream 与 tls/insecure 的发射时机定版在
/// runner 的 PreTarget 步序后统一发，步本身只写槽并提供 address_text。
pub struct TlsPolicyStep;

#[async_trait]
impl Capability for TlsPolicyStep {
    fn kind(&self) -> &str {
        "tls-policy"
    }
    fn writes(&self) -> WriteSet {
        WriteSet::new(vec![WriteClaim::exclusive(Field::TlsPolicy)])
    }
    fn anchor(&self) -> Anchor {
        Anchor::PreTarget
    }
    async fn on_request(&self, ctx: &mut RequestCtx<'_>) -> Result<Control, Fault> {
        let view = ctx.target();
        let address_text = address_text_of(&view);
        let policy = if ctx
            .cfg()
            .is_insecure(ctx.origin().sni.as_deref(), Some(&address_text))
        {
            TlsPolicy::Insecure
        } else {
            TlsPolicy::Verify
        };
        ctx.set_tls_policy(policy)
            .map_err(|undeclared| Fault::new(502, undeclared.to_string()))?;
        Ok(Control::Continue)
    }
}

/// 终址文本（与现行 serve_request 同源）：resolved_addr 的 IP，或 origin host。
pub(crate) fn address_text_of(view: &super::TargetView) -> String {
    view.resolved_addr
        .map(|addr| addr.ip().to_string())
        .unwrap_or_else(|| view.host.clone())
}

/// 抓包落盘：PostBody、seq=0、零写集。入站空（只占逆序回收位），出站仅
/// Forwarded 且 capture 开时组装 Record 并 push（头经 ctx.head 克隆）。
pub struct CaptureStep;

#[async_trait]
impl Capability for CaptureStep {
    fn kind(&self) -> &str {
        "capture"
    }
    fn anchor(&self) -> Anchor {
        Anchor::PostBody
    }
    fn error_policy(&self) -> OnError {
        // 观察层失败永不把已成功的事实翻成失败；但装配期 OnError 只决定
        // 入站处置，本步入站恒 Ok，故 Fail/Skip 无实际分叉。
        OnError::Fail
    }
    async fn on_response(&self, ctx: &RequestCtx<'_>, outcome: &Outcome) -> Result<(), Fault> {
        let Outcome::Forwarded(view) = outcome else {
            return Ok(());
        };
        if !ctx.cfg().capture {
            return Ok(());
        }
        let request_body = ctx.request_body().unwrap_or(&[]);
        let (capture_path, capture_query) = crate::http::split_request_target(ctx.path());
        let record = envboard_protocol::Record {
            version: 2,
            session: ctx.shared().capture.session_id(),
            request_id: ctx.request_id,
            time: ctx.started_ms,
            duration_ms: ctx.clock.elapsed().as_millis() as u64,
            request: envboard_protocol::RecordRequest {
                method: ctx.method().to_string(),
                path: capture_path,
                query: capture_query,
                authority: ctx.authority().to_string(),
                scheme: if ctx.origin().with_tls {
                    "https".to_owned()
                } else {
                    "http".to_owned()
                },
                headers: ctx.head().headers.clone(),
                body: Some(crate::capture::encode_body(request_body)),
            },
            response: Some(envboard_protocol::RecordResponse {
                status: Some(view.status),
                headers: view.headers.clone(),
                body: Some(crate::capture::encode_response_body(
                    &view.body.preview,
                    view.body.bytes,
                    view.body.truncated,
                )),
            }),
            error: None,
        };
        ctx.shared().capture.push(
            ctx.request_id,
            Arc::new(record),
            request_body.len() + view.body.preview.len() + 512,
        );
        ctx.trajectory().record(DataEvent::Custom {
            kind: "capture/saved".to_string(),
            payload: serde_json::json!({ "request_id": ctx.request_id, "session": ctx.shared().capture.session_id() }),
        });
        Ok(())
    }
}

/// 内置三步（seq 定版：hosts-rewrite=0、tls-policy=1、capture=0）。
/// [`super::build_from_specs`] 已实现：先 `builtin_steps()` 再逐条追加
/// 扩展步、单次 `assemble`，空注册表不得零步合成的口径在
/// [`super::assemble`] 语义上钉死。
pub fn builtin_steps() -> Vec<Step> {
    vec![
        Step::builtin("hosts-rewrite", 0, Arc::new(HostsRewrite)),
        Step::builtin("tls-policy", 1, Arc::new(TlsPolicyStep)),
        Step::builtin("capture", 0, Arc::new(CaptureStep)),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pipeline::tests::fixture_for_layers;

    #[test]
    fn builtin_steps_have_fixed_kinds_anchors_and_seqs() {
        let steps = builtin_steps();
        assert_eq!(steps.len(), 3);
        assert_eq!(steps[0].id.kind.as_ref(), "hosts-rewrite");
        assert_eq!(steps[0].seq, 0);
        assert_eq!(steps[0].anchor(), Anchor::PreTarget);
        assert_eq!(steps[1].id.kind.as_ref(), "tls-policy");
        assert_eq!(steps[1].seq, 1);
        assert_eq!(steps[2].id.kind.as_ref(), "capture");
        assert_eq!(steps[2].seq, 0);
        assert_eq!(steps[2].anchor(), Anchor::PostBody);
        assert!(steps.iter().all(|s| s.id.instance.as_ref() == "default"));
        assert!(steps[2].writes().claims().is_empty());
    }

    #[tokio::test]
    async fn hosts_rewrite_applies_rule() {
        let fx = fixture_for_layers("hosts", Some("127.0.0.1 svc.test"), Vec::new());
        let mut ctx = fx.ctx("GET /x HTTP/1.1");
        ctx.enter(
            crate::pipeline::CapabilityId::builtin("hosts-rewrite"),
            WriteSet::new(vec![WriteClaim::exclusive(Field::Target)]),
        );
        let control = HostsRewrite.on_request(&mut ctx).await.unwrap();
        assert!(matches!(control, Control::Continue));
        assert_eq!(
            ctx.target().resolved_addr.unwrap().ip().to_string(),
            "127.0.0.1"
        );
    }

    /// 裁决 7：脏规则经 HostsRewrite 步本身断言 Fault{502, reason 逐字}
    /// （ctx_with_dirty_rules 在 compile 后注入非 IP 目标值）。
    #[tokio::test]
    async fn dirty_rule_faults_502_through_hosts_rewrite_step() {
        let fx = fixture_for_layers("hosts-dirty", None, Vec::new());
        let mut ctx = fx.ctx_with_dirty_rules();
        ctx.enter(
            crate::pipeline::CapabilityId::builtin("hosts-rewrite"),
            WriteSet::new(vec![WriteClaim::exclusive(Field::Target)]),
        );
        let fault = HostsRewrite
            .on_request(&mut ctx)
            .await
            .expect_err("dirty rule must fault through the step");
        assert_eq!(fault.status, 502);
        assert!(
            fault.reason.contains("not-an-ip") && fault.reason.contains("not an IP literal"),
            "{}",
            fault.reason
        );
    }

    #[tokio::test]
    async fn tls_policy_step_flips_only_on_host_listed_insecure() {
        let fx = fixture_for_layers("tls", None, vec!["svc.test".to_string()]);
        let mut ctx = fx.ctx("GET /x HTTP/1.1");
        ctx.enter(
            crate::pipeline::CapabilityId::builtin("tls-policy"),
            WriteSet::new(vec![WriteClaim::exclusive(Field::TlsPolicy)]),
        );
        TlsPolicyStep.on_request(&mut ctx).await.unwrap();
        assert_eq!(ctx.tls_policy(), TlsPolicy::Insecure);
    }
}
