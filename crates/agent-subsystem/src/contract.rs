//! `agent` 域契约（阶段 A：数据与端口 trait 迁 `app_core::contract::agent`；
//! 本模块保留 kameo 内部消息/订阅握手与既有路径 re-export）。

use std::path::PathBuf;
use std::sync::Arc;

pub use app_core::contract::agent::*;

use app_core::kameo::actor::ActorRef;
use pi_shell_rs::gpui_agent::actor::RpcActor;
use pi_shell_rs::rpc::client::CommandSender;

use crate::pairing::TerminalSink;

/// agent 契约类标记。
pub struct AgentContract;

/// 订阅投影（tell；注册即推当前快照）。
pub struct Watch {
    pub deliver: Arc<dyn AgentEvents>,
}

/// 状态轮询自投。
pub struct StatusTick;

/// 切换 active（ask）。
pub struct Select(pub SessionId);

/// 创建会话（ask）。
pub struct Create {
    pub root: PathBuf,
    pub template_id: TemplateId,
    pub location: SessionLocation,
}

/// 查询模板列表（ask）。
pub struct QueryTemplates;

/// 订阅模板列表（tell；注册即推当前快照）。
pub struct WatchTemplates {
    pub deliver: Arc<dyn AgentEvents>,
}

/// 绑定工作区目录（ask）。
pub struct BindWorkspace(pub PathBuf);

/// 保存模板（ask）。
pub struct SaveTemplate(pub TemplateDraft);

/// 删除自定义模板（ask）。
pub struct DeleteTemplate(pub TemplateId);

/// 关闭会话（ask）。
pub struct Close(pub SessionId);

/// 退出会话进程、保留注册表行（ask）。
pub struct Quit(pub SessionId);

/// 会话 idle 查询（ask）。
pub struct IsIdle(pub SessionId);

/// 查询会话（ask）。
pub struct QueryAgents(pub AgentFilter);

/// attach 配对登记（ask）。
pub struct Attach(pub AttachReq);

/// attach 请求（GUI → 服务，ask）。
#[derive(Clone)]
pub struct AttachReq {
    pub id: SessionId,
    pub sink: ActorRef<TerminalSink>,
}

/// attach 回执三件（组件 `from_parts` 入参，全 Clone）。
#[derive(Clone)]
pub struct AttachOk {
    pub rpc_actor: ActorRef<RpcActor>,
    pub commander: CommandSender,
    pub probe: app_core::serde_json::Value,
}

impl std::fmt::Debug for AttachOk {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AttachOk")
            .field("rpc_actor", &self.rpc_actor)
            .field("commander", &"<CommandSender>")
            .field("probe", &self.probe)
            .finish()
    }
}

impl AttachOk {
    /// 从 core 的 `SessionAttach`（不透明句柄）还原 typed 三件；类型不符 → None。
    pub fn from_session_attach(att: app_core::contract::agent::SessionAttach) -> Option<AttachOk> {
        let rpc_actor = att
            .rpc_actor
            .downcast::<ActorRef<RpcActor>>()
            .ok()
            .map(|a| (*a).clone())?;
        let commander = att
            .commander
            .downcast::<CommandSender>()
            .ok()
            .map(|c| (*c).clone())?;
        Some(AttachOk {
            rpc_actor,
            commander,
            probe: att.probe,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn template_contract_payloads_round_trip_and_error_payload_shape() {
        let mut tools = ToolSwitches::default();
        tools.read = true;
        tools.ask_user = true;
        let draft = TemplateDraft::new("Reader", TemplateKind::Reviewer, "prompt", tools, true);
        let value = app_core::serde_json::to_value(&draft).expect("serialize draft");
        assert_eq!(
            value["id"],
            app_core::serde_json::Value::Null,
            "id: None 形态"
        );
        assert_eq!(value["name"], "Reader");
        assert_eq!(value["kind"], "reviewer");
        assert_eq!(value["tools"]["read"], true);
        assert_eq!(value["tools"]["ask_user"], true);
        let back: TemplateDraft = app_core::serde_json::from_value(value).expect("draft roundtrip");
        assert_eq!(back, draft);

        let mut t = crate::template::default_template();
        t.id = TemplateId(3);
        t.name = "Reader".into();
        let view = TemplateView::from_template(&t, false);
        let snap = TemplatesSnapshot {
            templates: vec![view].into(),
        };
        let text = app_core::serde_json::to_string(&snap).expect("snapshot");
        let back: TemplatesSnapshot = app_core::serde_json::from_str(&text).expect("snapshot back");
        assert_eq!(back, snap);
        assert_eq!(back.templates[0].id, TemplateId(3));
        assert!(!back.templates[0].read_only);

        let default = TemplatesSnapshot::default();
        assert_eq!(default.templates.len(), 1);
        assert!(default.templates[0].read_only);
        assert_eq!(default.templates[0].id, TemplateId::DEFAULT);

        let err = ControlErr("no workspace bound".to_string());
        assert_eq!(err.0, "no workspace bound");
        let res: ControlResult<()> = Err(err.clone());
        assert_eq!(res, Err(err));
    }
}
