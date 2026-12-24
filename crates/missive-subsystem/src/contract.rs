//! `missive` 域契约（阶段 A：数据/端口 trait 迁 `app_core::contract::missive`；
//! 本模块保留 kameo 内部消息/订阅握手与既有路径 re-export）。

use std::sync::Arc;

pub use app_core::contract::missive::*;

/// 视图订阅握手（tell；单订阅者推口）。
#[derive(Clone)]
pub struct WatchReq {
    pub vm: Arc<dyn MissiveEvents>,
}

/// 读当前视图（ask）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GetState;

/// 读整条链（ask）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GetChain {
    pub id: i64,
}

/// 结构化操作调用（tell + 嵌入式回执通道）。
pub struct OpCall {
    pub op: ParsedRequest,
    pub reply: app_core::tokio::sync::oneshot::Sender<OpResult>,
}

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

    /// CreateReq 的体裁 wire 名 = `type`（serde rename），且旧调用方载荷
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
        let schema = app_core::serde_json::to_value(app_core::schemars::schema_for!(CreateReq))
            .expect("schema json");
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
        let legacy: CreateReq =
            app_core::serde_json::from_value(legacy_value).expect("legacy parses");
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
        let value =
            app_core::serde_json::to_value(MissiveType::HandoffToImplement).expect("serialize");
        assert_eq!(value, app_core::serde_json::json!("handoff_to_implement"));
        let back: MissiveType =
            app_core::serde_json::from_value(app_core::serde_json::json!("handoff_to_implement"))
                .expect("parse");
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
        let schema = app_core::serde_json::to_value(app_core::schemars::schema_for!(CreateReq))
            .expect("schema json");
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
            app_core::serde_json::from_value(app_core::serde_json::json!("default"))
                .expect("legacy alias parses");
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
