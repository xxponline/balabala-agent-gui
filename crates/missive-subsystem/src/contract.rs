//! `missive` 域契约（阶段 A：数据词汇已迁 `app_core::contract::missive`；
//! 本模块保留 app_core::kameo 消息/推口适配与既有路径 re-export）。

use std::sync::Arc;

pub use app_core::contract::missive::{
    ACTION_COMPLETE, ACTION_FORWARD, ACTION_OPEN, Actor, ActorType, ChainResult, ClaimReq,
    CompleteReq, CreateReq, DeleteReq, FinalizeReq, KIND_CLAIM, KIND_COMPLETE, KIND_CREATE,
    KIND_DELETE, KIND_FINALIZE, KIND_UPDATE, MissiveInfo, MissiveSnapshot, MissivesChanged,
    MissiveType, OpError, OpResult, SetWorkspaceReq, Status, UpdateReq, missive_actions,
};

/// 视图订阅握手（tell；对齐 asset 的单订阅者推口形态）。
#[derive(Clone)]
pub struct WatchReq {
    /// 订阅者推口（VM actor 句柄包装）。
    pub vm: VmHandle,
}

/// 读当前视图（ask，冷启动补读；无载荷）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GetState;

/// 读整条链（ask，链中任意成员 id —— detail-content 链详情签的取链面，
/// change add-missive-chain-detail design D1）。
///
/// 真 ask + `ctx.spawn` 延迟直答：链读要碰存储，handler 立即返回、走链在
/// `spawn_blocking` 内完成（spec: Message handler never blocks on storage），
/// 回执随 future 结算直答调用方 —— 调用方自持截止时限（`VM_ASK_TIMEOUT`
/// 同款，detail-content design D7）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GetChain {
    /// 链中任意成员 id（未知 id → [`OpError::NotFound`]）。
    pub id: i64,
}

/// 结构化操作调用（tell + **嵌入式回执通道**，clean-batch design D3/D5）：
/// 存储 offload 期间信箱不阻塞（spec: Message handler never blocks on
/// storage），结果经 `reply` oneshot 直答调用方（调用方自持截止时限）。
pub struct OpCall {
    /// 已校验的强类型操作（与 debug 视图分发同一词汇）。
    pub op: crate::ops::ParsedRequest,
    /// 回执通道（服务落地/拒绝后发送；接收端 drop = 调用方已走，静默弃）。
    pub reply: app_core::tokio::sync::oneshot::Sender<OpResult>,
}

// ---------- VM 推口（依赖方向钉死：service 不认识 vm） ----------

/// 视图推送口（asset `PushPort` 同款）：服务侧只依赖本 trait，
/// 不认识 VM actor 类型。
pub trait PushPort: Send + Sync + 'static {
    /// 推一帧视图变更（tell 语义，无回执）。
    fn push(&self, event: MissivesChanged);
}

/// 订阅者句柄（`WatchReq` 携带；不透明推口）。
#[derive(Clone)]
pub struct VmHandle(pub std::sync::Arc<dyn PushPort>);

/// 通用实现：VM actor 侧直接以 `ActorRef<Vm>` 包进来（Vm 实现
/// `Message<MissivesChanged, Reply = ()>`）。
impl<Vm> PushPort for app_core::kameo::actor::ActorRef<Vm>
where
    Vm: app_core::kameo::Actor + app_core::kameo::message::Message<MissivesChanged, Reply = ()> + Send + Sync + 'static,
{
    fn push(&self, event: MissivesChanged) {
        // fail-fast: try_send 满即弃（快照单调，下一条必达 ⇒ 无旧态残留）
        let _ = self.tell(event).try_send();
    }
}

// ---------- 契约面测试（change add-missive-chain-detail task 1.1） ----------

#[cfg(test)]
mod tests {
    use super::*;
    use app_core::vocab::ExecutedBy;

    /// 链回执保持调用方给定的 head→tail 顺序与全字段记录。
    #[test]
    fn chain_receipt_preserves_order_and_fields() {
        let head = MissiveInfo {
            id: 1,
            title: "head".into(),
            content: "c1".into(),
            missive_type: MissiveType::AskQuestions,
            from: Actor {
                kind: ActorType::Agent,
                id: "a".into(),
            },
            to: Actor {
                kind: ActorType::User,
                id: "u".into(),
            },
            from_session: Some("project:///p\x1fmain".into()),
            to_session: Some("project:///p\x1fmain".into()),
            status: Status::PhaseDone,
            solution: None,
            project: None,
            prev: None,
            created_at: 0,
            updated_at: 0,
            actions: missive_actions(MissiveType::AskQuestions, Status::New),
        };
        let tail = MissiveInfo {
            id: 2,
            title: "tail".into(),
            status: Status::New,
            prev: Some(1),
            ..head.clone()
        };
        let chain: ChainResult = Ok(vec![head.clone(), tail]);
        let chain = chain.expect("chain ok");
        assert_eq!(chain.len(), 2);
        assert_eq!(chain[0].id, 1, "head first");
        assert_eq!(chain[1].id, 2, "tail last");
        assert_eq!(chain[0].title, "head", "成员保留全字段");
        assert_eq!(chain[1].prev, Some(1), "成员保留全字段");
        assert_eq!(
            chain[0].missive_type,
            MissiveType::AskQuestions,
            "体裁随回执保留"
        );
        assert_eq!(
            chain[0].from_session.as_deref(),
            Some("project:///p\x1fmain"),
            "会话对随回执保留"
        );
    }

    /// CreateReq 的体裁 wire 名 = `type`（app_core::serde rename），且旧调用方载荷
    /// （无 type / 会话对）仍可解析为缺省值。
    #[test]
    fn create_req_type_wire_name_and_legacy_common() {
        let req = CreateReq {
            title: "t".into(),
            content: "c".into(),
            missive_type: MissiveType::AskQuestions,
            from: Actor {
                kind: ActorType::Agent,
                id: "a".into(),
            },
            to: Actor {
                kind: ActorType::User,
                id: "u".into(),
            },
            from_session: Some("s".into()),
            to_session: None,
            solution: None,
            project: None,
            prev: None,
        };
        let value = app_core::serde_json::to_value(&req).expect("serialize");
        assert_eq!(
            value.get("type").and_then(|v| v.as_str()),
            Some("ask_questions"),
            "wire 名是 type"
        );
        // app_core::schemars 规格沿用同一 rename（debug 视图/工具共享这份规格）。
        let schema = app_core::serde_json::to_value(app_core::schemars::schema_for!(CreateReq)).expect("schema json");
        assert!(
            schema
                .get("properties")
                .is_some_and(|p| p.get("type").is_some()),
            "schema 属性含 type"
        );
        // 旧调用方载荷：无 type / 会话对 → 缺省 common + None。
        let legacy_value = app_core::serde_json::json!({
            "title": "t", "content": "c",
            "from": {"type": "agent", "id": "a"},
            "to": {"type": "user", "id": "u"}
        });
        let legacy: CreateReq = app_core::serde_json::from_value(legacy_value).expect("legacy parses");
        assert_eq!(legacy.missive_type, MissiveType::Common);
        assert_eq!(legacy.from_session, None);
        assert_eq!(legacy.to_session, None);
    }

    /// 链读错误族归因文案（spec: fail explicitly —— 点名原因）。
    #[test]
    fn chain_error_attribution_display() {
        assert_eq!(OpError::NotFound(7).to_string(), "missive 7 not found");
        assert_eq!(OpError::NoWorkspace.to_string(), "no workspace bound");
        assert_eq!(
            OpError::Store("disk full".into()).to_string(),
            "store failure: disk full"
        );
    }

    /// `GetChain` 为轻量值消息（Clone/Copy/Debug/PartialEq，ask 链路可搬）。
    #[test]
    fn get_chain_is_a_lightweight_value_message() {
        let a = GetChain { id: 42 };
        let b = a;
        assert_eq!(a, b);
        assert_eq!(format!("{a:?}"), "GetChain { id: 42 }");
    }

    /// change add-handoff-to-implement 1.1（spec: Missive record shape）：
    /// 体裁 wire 名 `handoff_to_implement` round-trip；旧数据（无 type）
    /// 缺省 `common` 不受影响。
    #[test]
    fn handoff_type_round_trips_and_legacy_stays_common() {
        let value = app_core::serde_json::to_value(MissiveType::HandoffToImplement).expect("serialize");
        assert_eq!(value, app_core::serde_json::json!("handoff_to_implement"));
        let back: MissiveType =
            app_core::serde_json::from_value(app_core::serde_json::json!("handoff_to_implement")).expect("parse");
        assert_eq!(back, MissiveType::HandoffToImplement);
        assert_eq!(back.to_string(), "handoff_to_implement");
        // 旧调用方载荷无 type → 缺省 common（既有语义不破）。
        let legacy: CreateReq = app_core::serde_json::from_value(app_core::serde_json::json!({
            "title": "t", "content": "c",
            "from": {"type": "agent", "id": "a"},
            "to": {"type": "user", "id": "u"}
        }))
        .expect("legacy parses");
        assert_eq!(legacy.missive_type, MissiveType::Common);
        // app_core::schemars 规格同样携带新词（debug 视图/工具共享这份规格）。
        let schema = app_core::serde_json::to_value(app_core::schemars::schema_for!(CreateReq)).expect("schema json");
        assert!(
            schema.to_string().contains("handoff_to_implement"),
            "schema 枚举词表须含 handoff_to_implement"
        );
    }

    /// change add-common-missive 1.1（spec: Missive type vocabulary and
    /// legacy fallback）：体裁 wire 名 `common` round-trip；旧值 `default`
    /// 兼容读作 `common`。
    #[test]
    fn common_type_round_trips_and_accepts_legacy_default() {
        let value = app_core::serde_json::to_value(MissiveType::Common).expect("serialize");
        assert_eq!(value, app_core::serde_json::json!("common"));
        let back: MissiveType =
            app_core::serde_json::from_value(app_core::serde_json::json!("common")).expect("parse");
        assert_eq!(back, MissiveType::Common);
        assert_eq!(back.to_string(), "common");
        let legacy: MissiveType =
            app_core::serde_json::from_value(app_core::serde_json::json!("default")).expect("legacy alias parses");
        assert_eq!(legacy, MissiveType::Common);
        assert_eq!(MissiveType::default(), MissiveType::Common);
    }

    /// change add-common-missive 2.1（spec: Published missive rows carry
    /// action descriptors / Forward and complete descriptors follow type and
    /// status）：动作描述符全矩阵 —— 每行恒附 `打开`；`new` 的
    /// `handoff_to_implement` 与 `common` 行附 `转发`；`new` 的 `common`
    /// 行另附 `完成`；其余行只有 `打开`。label 归服务、view-executed。
    #[test]
    fn action_descriptors_follow_type_and_status() {
        let labels = |m: MissiveType, s: Status| -> Vec<String> {
            missive_actions(m, s)
                .iter()
                .map(|d| d.label.clone())
                .collect()
        };
        // common + new → 打开 / 转发 / 完成
        assert_eq!(
            labels(MissiveType::Common, Status::New),
            vec!["打开", "转发", "完成"],
            "common-new 行三项"
        );
        // handoff + new → 打开 / 转发
        assert_eq!(
            labels(MissiveType::HandoffToImplement, Status::New),
            vec!["打开", "转发"],
            "handoff-new 行两项"
        );
        // 其余一切组合 → 只有 打开
        for m in [
            MissiveType::Common,
            MissiveType::HandoffToImplement,
            MissiveType::AskQuestions,
            MissiveType::AckQuestions,
        ] {
            for s in [Status::Processing, Status::PhaseDone, Status::Done] {
                assert_eq!(labels(m, s), vec!["打开"], "{m} / {s} 只有打开");
            }
        }
        for m in [MissiveType::AskQuestions, MissiveType::AckQuestions] {
            assert_eq!(labels(m, Status::New), vec!["打开"], "{m} / new 只有打开");
        }
        // 描述符语义面：id 稳定、label 归服务、全部 view-executed（激活不发 invoke）。
        let common_new = missive_actions(MissiveType::Common, Status::New);
        assert_eq!(common_new[0].id, ACTION_OPEN);
        assert_eq!(common_new[1].id, ACTION_FORWARD);
        assert_eq!(common_new[2].id, ACTION_COMPLETE);
        for m in [
            MissiveType::Common,
            MissiveType::HandoffToImplement,
            MissiveType::AskQuestions,
            MissiveType::AckQuestions,
        ] {
            for s in [
                Status::New,
                Status::Processing,
                Status::PhaseDone,
                Status::Done,
            ] {
                assert!(
                    missive_actions(m, s)
                        .iter()
                        .all(|d| d.execution == ExecutedBy::View && d.checked.is_none()),
                    "{m} / {s} 描述符必须 view-executed"
                );
            }
        }
        // 无附加动作的行共享同一份 Arc（零分配锚）。
        assert!(
            std::ptr::eq(
                Arc::as_ptr(&missive_actions(MissiveType::AskQuestions, Status::New)),
                Arc::as_ptr(&missive_actions(MissiveType::Common, Status::Processing))
            ),
            "无附加动作行共享打开描述符"
        );
        assert!(
            std::ptr::eq(
                Arc::as_ptr(&missive_actions(MissiveType::Common, Status::New)),
                Arc::as_ptr(&missive_actions(MissiveType::Common, Status::New))
            ),
            "common-new 行共享同一份描述符"
        );
    }
}
