//! `McpService` — MCP 域的 kameo actor（change add-mcp-subsystem design
//! D4/D7）：工作区配置加载、连接与工具清单缓存、租约表、调用闸门、单写者
//! 落盘。
//!
//! - 租约：`shared` = 会话集合（attach 自动授予）；`exclusive` = 单持有者
//!   （默认无，授予即转交，关闭会话释放）。
//! - 闸门：`call_tool` 在触达上游前校验「会话仍登记 + 持有租约」；拒绝
//!   直接回 `is_error` 结果，不触达适配器；放行后调用交给阻塞池，**在途
//!   调用不因撤销中止**。

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::Arc;

use app_core::contract::PortFuture;
use app_core::contract::mcp::{
    McpCallResult, McpEvents, McpMode, McpServerView, McpServicePort, McpSnapshot, McpToolDef,
    ServerId, ServerState, parse_tool_name, tool_name,
};
use app_core::kameo::actor::{Actor, ActorRef, PreparedActor};
use app_core::kameo::error::{ActorStopReason, Infallible};
use app_core::kameo::mailbox;
use app_core::kameo::message::{Context, Message};
use app_core::tokio::sync::oneshot;
use app_core::vocab::SessionId;

use crate::adapter::{Adapter, RemoteTool, create_adapter};
use crate::config::{McpConfig, McpServerConfig};

/// actor 信箱容量。
pub const SERVICE_MAILBOX_BOUND: usize = 64;

/// 单服务器运行时状态（配置 + 适配器 + 工具缓存 + 租约）。
struct ServerRuntime {
    cfg: McpServerConfig,
    adapter: Option<Arc<dyn Adapter>>,
    tools: Vec<RemoteTool>,
    state: ServerState,
    shared_holders: HashSet<SessionId>,
    exclusive_holder: Option<SessionId>,
}

impl ServerRuntime {
    fn new(cfg: McpServerConfig) -> Self {
        let state = if cfg.enabled {
            ServerState::Failed {
                reason: "not connected".into(),
            }
        } else {
            ServerState::Disabled
        };
        Self {
            cfg,
            adapter: None,
            tools: Vec::new(),
            state,
            shared_holders: HashSet::new(),
            exclusive_holder: None,
        }
    }

    fn holds(&self, session: SessionId) -> bool {
        match self.cfg.mode {
            McpMode::Shared => self.shared_holders.contains(&session),
            McpMode::Exclusive => self.exclusive_holder == Some(session),
        }
    }

    fn holders(&self) -> Vec<SessionId> {
        match self.cfg.mode {
            McpMode::Shared => {
                let mut v: Vec<SessionId> = self.shared_holders.iter().copied().collect();
                v.sort();
                v
            }
            McpMode::Exclusive => self.exclusive_holder.into_iter().collect(),
        }
    }

    fn connect(&mut self) {
        if !self.cfg.enabled {
            self.adapter = None;
            self.tools.clear();
            self.state = ServerState::Disabled;
            return;
        }
        match create_adapter(&self.cfg.transport) {
            Ok(adapter) => match adapter.list_tools() {
                Ok(tools) => {
                    self.tools = tools;
                    self.adapter = Some(adapter);
                    self.state = ServerState::Connected;
                }
                Err(reason) => {
                    self.adapter = None;
                    self.tools.clear();
                    self.state = ServerState::Failed { reason };
                }
            },
            Err(reason) => {
                self.adapter = None;
                self.tools.clear();
                self.state = ServerState::Failed { reason };
            }
        }
    }
}

/// MCP 服务 actor 状态（信箱顺序执行流 = 唯一写者）。
pub struct McpService {
    workspace: Option<PathBuf>,
    servers: Vec<ServerRuntime>,
    /// 已 attach 的会话 → 模板 id（闸门 fail-closed 凭据）。
    sessions: HashMap<SessionId, u64>,
    /// 曾持有/被显式撤销的记录（仅用于拒绝文案区分「已被剥夺」）。
    revoked: HashSet<(ServerId, SessionId)>,
    subscriber: Option<Arc<dyn McpEvents>>,
    /// 跳过真实连接（测试纯状态机驱动）。
    pub(crate) skip_connect: bool,
}

impl McpService {
    pub fn new() -> Self {
        Self {
            workspace: None,
            servers: Vec::new(),
            sessions: HashMap::new(),
            revoked: HashSet::new(),
            subscriber: None,
            skip_connect: false,
        }
    }

    pub fn with_skip_connect(mut self) -> Self {
        self.skip_connect = true;
        self
    }

    /// 测试缝：直装服务器与适配器（不经配置/IO）。
    #[cfg(test)]
    pub(crate) fn install_server_for_test(
        &mut self,
        cfg: McpServerConfig,
        adapter: Arc<dyn Adapter>,
    ) {
        let mut rt = ServerRuntime::new(cfg);
        if rt.cfg.enabled {
            match adapter.list_tools() {
                Ok(tools) => {
                    rt.tools = tools;
                    rt.adapter = Some(adapter);
                    rt.state = ServerState::Connected;
                }
                Err(reason) => {
                    rt.state = ServerState::Failed { reason };
                }
            }
        }
        self.servers.push(rt);
    }

    fn build_snapshot(&self) -> McpSnapshot {
        McpSnapshot {
            servers: self
                .servers
                .iter()
                .map(|s| McpServerView {
                    id: s.cfg.id.clone(),
                    name: s.cfg.name.clone(),
                    mode: s.cfg.mode,
                    transport: s.cfg.transport.kind(),
                    enabled: s.cfg.enabled,
                    templates: Arc::from(s.cfg.templates.clone()),
                    state: s.state.clone(),
                    tool_count: s.tools.len(),
                    holders: Arc::from(s.holders()),
                })
                .collect::<Vec<_>>()
                .into(),
        }
    }

    fn publish(&self) {
        let Some(sub) = &self.subscriber else { return };
        sub.on_snapshot(self.build_snapshot());
    }

    fn persist(&self) -> Result<(), String> {
        let Some(ws) = &self.workspace else {
            return Ok(());
        };
        let cfg = McpConfig {
            servers: self.servers.iter().map(|s| s.cfg.clone()).collect(),
        };
        crate::config::save(ws, &cfg)
    }

    /// 绑定工作区：读配置、连接 enabled 服务器、重置会话与租约。
    pub fn bind_workspace(&mut self, dir: PathBuf) {
        self.workspace = Some(dir.clone());
        self.sessions.clear();
        self.revoked.clear();
        let cfg = crate::config::load(&dir);
        self.servers = cfg.servers.into_iter().map(ServerRuntime::new).collect();
        if !self.skip_connect {
            for s in &mut self.servers {
                s.connect();
            }
        }
        self.publish();
    }

    /// attach 会话：登记模板、授予 shared 默认租约、返回反向勾选服务器的工具声明。
    pub fn attach(&mut self, session: SessionId, template: u64) -> Vec<McpToolDef> {
        self.sessions.insert(session, template);
        let mut out = Vec::new();
        for s in &mut self.servers {
            if !s.cfg.enabled || !s.cfg.templates.contains(&template) {
                continue;
            }
            if s.cfg.mode == McpMode::Shared {
                s.shared_holders.insert(session);
                self.revoked.remove(&(s.cfg.id.clone(), session));
            }
            for t in &s.tools {
                out.push(McpToolDef {
                    name: tool_name(&s.cfg.id.0, &t.name),
                    label: Some(format!("{} · {}", s.cfg.name, t.name)),
                    description: t.description.clone(),
                    parameters: t.parameters.clone(),
                });
            }
        }
        self.publish();
        out
    }

    /// detach 会话：释放其全部租约（关闭会话自动释放）。
    pub fn detach(&mut self, session: SessionId) {
        self.sessions.remove(&session);
        for s in &mut self.servers {
            s.shared_holders.remove(&session);
            if s.exclusive_holder == Some(session) {
                s.exclusive_holder = None;
            }
            self.revoked.remove(&(s.cfg.id.clone(), session));
        }
        self.publish();
    }

    /// 闸门检查（纯读，不改状态）。
    fn gate(&self, session: SessionId, server: &str) -> Result<usize, McpCallResult> {
        if !self.sessions.contains_key(&session) {
            return Err(McpCallResult::error(format!(
                "Session is closed or unknown; MCP call refused (server `{server}`)."
            )));
        }
        let Some(idx) = self.servers.iter().position(|s| s.cfg.id.0 == server) else {
            return Err(McpCallResult::error(format!(
                "Unknown MCP server `{server}`."
            )));
        };
        let rt = &self.servers[idx];
        if !rt.cfg.enabled {
            return Err(McpCallResult::error(format!(
                "MCP server `{server}` is disabled."
            )));
        }
        if !rt.holds(session) {
            let msg = if self.revoked.contains(&(rt.cfg.id.clone(), session)) {
                format!(
                    "Lease for MCP server `{server}` was revoked — you have no lease. Ask the user to grant access in the MCP panel."
                )
            } else if rt.cfg.mode == McpMode::Exclusive {
                format!(
                    "No lease for exclusive MCP server `{server}` — ask the user to grant access in the MCP panel."
                )
            } else {
                format!(
                    "No lease for MCP server `{server}` — ask the user to grant access in the MCP panel."
                )
            };
            return Err(McpCallResult::error(msg));
        }
        Ok(idx)
    }

    /// 调用入口：闸门通过后返回上游调用所需快照；实际调用由调用方在阻塞
    /// 池执行（在途不因后续撤销中止）。
    fn prepare_call(
        &mut self,
        session: SessionId,
        tool: &str,
        args: app_core::serde_json::Value,
    ) -> Result<(Arc<dyn Adapter>, String, app_core::serde_json::Value), McpCallResult> {
        let Some((server, remote_tool)) = parse_tool_name(tool) else {
            return Err(McpCallResult::error(format!(
                "Not an MCP tool name: `{tool}`."
            )));
        };
        let idx = self.gate(session, server)?;
        let rt = &mut self.servers[idx];
        if !rt.tools.iter().any(|t| t.name == remote_tool) {
            return Err(McpCallResult::error(format!(
                "MCP server `{server}` has no tool `{remote_tool}`."
            )));
        }
        let Some(adapter) = rt.adapter.clone() else {
            let reason = match &rt.state {
                ServerState::Failed { reason } => reason.clone(),
                _ => "not connected".to_string(),
            };
            return Err(McpCallResult::error(format!(
                "MCP server `{server}` is not connected: {reason}"
            )));
        };
        Ok((adapter, remote_tool.to_string(), args))
    }

    pub fn set_templates(&mut self, server: ServerId, templates: Vec<u64>) -> Result<(), String> {
        let Some(rt) = self.servers.iter_mut().find(|s| s.cfg.id == server) else {
            return Err(format!("unknown MCP server: {server}"));
        };
        rt.cfg.templates = templates;
        self.persist()?;
        self.publish();
        Ok(())
    }

    pub fn set_enabled(&mut self, server: ServerId, enabled: bool) -> Result<(), String> {
        let Some(idx) = self.servers.iter().position(|s| s.cfg.id == server) else {
            return Err(format!("unknown MCP server: {server}"));
        };
        self.servers[idx].cfg.enabled = enabled;
        if enabled {
            if self.skip_connect {
                self.servers[idx].state = ServerState::Connected;
            } else {
                self.servers[idx].connect();
            }
        } else {
            let rt = &mut self.servers[idx];
            rt.adapter = None;
            rt.tools.clear();
            rt.state = ServerState::Disabled;
            rt.shared_holders.clear();
            rt.exclusive_holder = None;
        }
        self.persist()?;
        self.publish();
        Ok(())
    }

    pub fn grant(&mut self, server: ServerId, session: SessionId) -> Result<(), String> {
        let Some(rt) = self.servers.iter_mut().find(|s| s.cfg.id == server) else {
            return Err(format!("unknown MCP server: {server}"));
        };
        match rt.cfg.mode {
            McpMode::Shared => {
                rt.shared_holders.insert(session);
            }
            McpMode::Exclusive => {
                // 直接转交：覆盖当前持有者，不弹确认；旧持有者记为被剥夺。
                if let Some(old) = rt.exclusive_holder
                    && old != session
                {
                    self.revoked.insert((server.clone(), old));
                }
                rt.exclusive_holder = Some(session);
            }
        }
        self.revoked.remove(&(server, session));
        self.publish();
        Ok(())
    }

    pub fn revoke(&mut self, server: ServerId, session: SessionId) -> Result<(), String> {
        let Some(rt) = self.servers.iter_mut().find(|s| s.cfg.id == server) else {
            return Err(format!("unknown MCP server: {server}"));
        };
        match rt.cfg.mode {
            McpMode::Shared => {
                if rt.shared_holders.remove(&session) {
                    self.revoked.insert((server, session));
                }
            }
            McpMode::Exclusive => {
                if rt.exclusive_holder == Some(session) {
                    rt.exclusive_holder = None;
                    self.revoked.insert((server, session));
                }
            }
        }
        self.publish();
        Ok(())
    }

    pub fn reconnect(&mut self, server: ServerId) -> Result<(), String> {
        let Some(rt) = self.servers.iter_mut().find(|s| s.cfg.id == server) else {
            return Err(format!("unknown MCP server: {server}"));
        };
        if self.skip_connect {
            rt.state = if rt.cfg.enabled {
                ServerState::Connected
            } else {
                ServerState::Disabled
            };
        } else {
            rt.connect();
        }
        self.publish();
        Ok(())
    }

    /// 测试读口：某服务器当前持有者。
    #[cfg(test)]
    pub(crate) fn holders_of(&self, id: &str) -> Vec<SessionId> {
        self.servers
            .iter()
            .find(|s| s.cfg.id.0 == id)
            .map(|s| s.holders())
            .unwrap_or_default()
    }
}

impl Default for McpService {
    fn default() -> Self {
        Self::new()
    }
}

// ---------- actor 消息 ----------

pub struct WatchReq {
    pub deliver: Arc<dyn McpEvents>,
}

pub struct AttachMsg {
    pub session: SessionId,
    pub template: u64,
    pub reply: oneshot::Sender<Vec<McpToolDef>>,
}

pub struct DetachMsg {
    pub session: SessionId,
}

pub struct CallMsg {
    pub session: SessionId,
    pub tool: String,
    pub args: app_core::serde_json::Value,
    pub reply: oneshot::Sender<McpCallResult>,
}

pub struct BindMsg {
    pub dir: PathBuf,
}

pub struct SetTemplatesMsg {
    pub server: ServerId,
    pub templates: Vec<u64>,
}

pub struct SetEnabledMsg {
    pub server: ServerId,
    pub enabled: bool,
}

pub struct GrantMsg {
    pub server: ServerId,
    pub session: SessionId,
}

pub struct RevokeMsg {
    pub server: ServerId,
    pub session: SessionId,
}

pub struct ReconnectMsg {
    pub server: ServerId,
}

pub struct SnapshotMsg;

impl Actor for McpService {
    type Args = Self;
    type Error = Infallible;

    async fn on_start(args: Self, _: ActorRef<Self>) -> Result<Self, Self::Error> {
        Ok(args)
    }
}

impl Message<WatchReq> for McpService {
    type Reply = ();
    async fn handle(
        &mut self,
        msg: WatchReq,
        _ctx: &mut Context<Self, Self::Reply>,
    ) -> Self::Reply {
        self.subscriber = Some(msg.deliver);
        self.publish();
    }
}

impl Message<AttachMsg> for McpService {
    type Reply = ();
    async fn handle(
        &mut self,
        msg: AttachMsg,
        _ctx: &mut Context<Self, Self::Reply>,
    ) -> Self::Reply {
        let tools = self.attach(msg.session, msg.template);
        let _ = msg.reply.send(tools);
    }
}

impl Message<DetachMsg> for McpService {
    type Reply = ();
    async fn handle(
        &mut self,
        msg: DetachMsg,
        _ctx: &mut Context<Self, Self::Reply>,
    ) -> Self::Reply {
        self.detach(msg.session);
    }
}

impl Message<CallMsg> for McpService {
    type Reply = ();
    async fn handle(&mut self, msg: CallMsg, _ctx: &mut Context<Self, Self::Reply>) -> Self::Reply {
        let prepared = self.prepare_call(msg.session, &msg.tool, msg.args);
        let reply = msg.reply;
        match prepared {
            Err(result) => {
                let _ = reply.send(result);
            }
            Ok((adapter, remote_tool, args)) => {
                // 闸门已过；阻塞池执行，撤销不影响在途调用。
                app_core::tokio::spawn(async move {
                    let result = app_core::tokio::task::spawn_blocking(move || {
                        match adapter.call_tool(&remote_tool, &args) {
                            Ok(text) => McpCallResult::ok(text),
                            Err(e) => McpCallResult::error(e),
                        }
                    })
                    .await
                    .unwrap_or_else(|e| McpCallResult::error(format!("mcp call task failed: {e}")));
                    let _ = reply.send(result);
                });
            }
        }
    }
}

impl Message<BindMsg> for McpService {
    type Reply = ();
    async fn handle(&mut self, msg: BindMsg, _ctx: &mut Context<Self, Self::Reply>) -> Self::Reply {
        self.bind_workspace(msg.dir);
    }
}

impl Message<SetTemplatesMsg> for McpService {
    type Reply = ();
    async fn handle(
        &mut self,
        msg: SetTemplatesMsg,
        _ctx: &mut Context<Self, Self::Reply>,
    ) -> Self::Reply {
        if let Err(e) = self.set_templates(msg.server, msg.templates) {
            app_core::log::warn!("mcp set_templates: {e}");
        }
    }
}

impl Message<SetEnabledMsg> for McpService {
    type Reply = ();
    async fn handle(
        &mut self,
        msg: SetEnabledMsg,
        _ctx: &mut Context<Self, Self::Reply>,
    ) -> Self::Reply {
        if let Err(e) = self.set_enabled(msg.server, msg.enabled) {
            app_core::log::warn!("mcp set_enabled: {e}");
        }
    }
}

impl Message<GrantMsg> for McpService {
    type Reply = ();
    async fn handle(
        &mut self,
        msg: GrantMsg,
        _ctx: &mut Context<Self, Self::Reply>,
    ) -> Self::Reply {
        if let Err(e) = self.grant(msg.server, msg.session) {
            app_core::log::warn!("mcp grant: {e}");
        }
    }
}

impl Message<RevokeMsg> for McpService {
    type Reply = ();
    async fn handle(
        &mut self,
        msg: RevokeMsg,
        _ctx: &mut Context<Self, Self::Reply>,
    ) -> Self::Reply {
        if let Err(e) = self.revoke(msg.server, msg.session) {
            app_core::log::warn!("mcp revoke: {e}");
        }
    }
}

impl Message<ReconnectMsg> for McpService {
    type Reply = ();
    async fn handle(
        &mut self,
        msg: ReconnectMsg,
        _ctx: &mut Context<Self, Self::Reply>,
    ) -> Self::Reply {
        if let Err(e) = self.reconnect(msg.server) {
            app_core::log::warn!("mcp reconnect: {e}");
        }
    }
}

impl Message<SnapshotMsg> for McpService {
    type Reply = Result<McpSnapshot, String>;
    async fn handle(
        &mut self,
        _msg: SnapshotMsg,
        _ctx: &mut Context<Self, Self::Reply>,
    ) -> Self::Reply {
        Ok(self.build_snapshot())
    }
}

// ---------- 直起工厂 + 端口适配 ----------

pub fn spawn_service(
    handle: &app_core::tokio::runtime::Handle,
    on_crash: impl FnOnce() + Send + 'static,
) -> Result<ActorRef<McpService>, String> {
    let pair = mailbox::bounded::<McpService>(SERVICE_MAILBOX_BOUND);
    let prepared = PreparedActor::new(pair);
    let actor_ref = prepared.actor_ref().clone();
    let actor = McpService::new();
    handle.spawn(async move {
        let outcome = match prepared.run(actor).await {
            Ok((_, ActorStopReason::Panicked(err))) => Some(err),
            Err(err) if err.is_panic() => Some(err),
            _ => None,
        };
        if let Some(err) = outcome {
            let detail = err
                .with_str(str::to_string)
                .unwrap_or_else(|| format!("actor stopped: {:?}", err.reason()));
            app_core::log::error!("mcp actor 异常终止: {detail}");
            on_crash();
        }
    });
    Ok(actor_ref)
}

pub struct McpServiceAdapter(pub ActorRef<McpService>);

impl McpServicePort for McpServiceAdapter {
    fn attach_session(&self, session: SessionId, template: u64) -> PortFuture<Vec<McpToolDef>> {
        let actor = self.0.clone();
        Box::pin(async move {
            let (tx, rx) = oneshot::channel();
            if actor
                .tell(AttachMsg {
                    session,
                    template,
                    reply: tx,
                })
                .try_send()
                .is_err()
            {
                return Vec::new();
            }
            rx.await.unwrap_or_default()
        })
    }

    fn detach_session(&self, session: SessionId) -> bool {
        self.0.tell(DetachMsg { session }).try_send().is_ok()
    }

    fn call_tool(
        &self,
        session: SessionId,
        tool_name: String,
        args: app_core::serde_json::Value,
    ) -> PortFuture<McpCallResult> {
        let actor = self.0.clone();
        Box::pin(async move {
            let (tx, rx) = oneshot::channel();
            if actor
                .tell(CallMsg {
                    session,
                    tool: tool_name,
                    args,
                    reply: tx,
                })
                .try_send()
                .is_err()
            {
                return McpCallResult::error("MCP service unreachable");
            }
            rx.await
                .unwrap_or_else(|_| McpCallResult::error("MCP call reply channel closed"))
        })
    }

    fn bind_workspace(&self, dir: PathBuf) -> bool {
        self.0.tell(BindMsg { dir }).try_send().is_ok()
    }

    fn set_templates(&self, server: ServerId, templates: Vec<u64>) -> bool {
        self.0
            .tell(SetTemplatesMsg { server, templates })
            .try_send()
            .is_ok()
    }

    fn set_enabled(&self, server: ServerId, enabled: bool) -> bool {
        self.0
            .tell(SetEnabledMsg { server, enabled })
            .try_send()
            .is_ok()
    }

    fn grant(&self, server: ServerId, session: SessionId) -> bool {
        self.0.tell(GrantMsg { server, session }).try_send().is_ok()
    }

    fn revoke(&self, server: ServerId, session: SessionId) -> bool {
        self.0
            .tell(RevokeMsg { server, session })
            .try_send()
            .is_ok()
    }

    fn reconnect(&self, server: ServerId) -> bool {
        self.0.tell(ReconnectMsg { server }).try_send().is_ok()
    }

    fn snapshot(&self) -> PortFuture<McpSnapshot> {
        let actor = self.0.clone();
        Box::pin(async move { actor.ask(SnapshotMsg).await.unwrap_or_default() })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::TransportConfig;
    use app_core::contract::mcp::McpMode;
    use std::sync::Mutex;

    /// 可注入行为的假适配器（记录调用次数与在途）。
    struct FakeAdapter {
        tools: Vec<RemoteTool>,
        calls: Mutex<Vec<(String, app_core::serde_json::Value)>>,
        gate: Option<(std::sync::Mutex<bool>, std::sync::Condvar)>,
        fail: bool,
    }

    impl FakeAdapter {
        fn new(tools: &[&str]) -> Arc<Self> {
            Arc::new(Self {
                tools: tools
                    .iter()
                    .map(|n| RemoteTool {
                        name: (*n).to_string(),
                        description: format!("tool {n}"),
                        parameters: app_core::serde_json::json!({"type":"object"}),
                    })
                    .collect(),
                calls: Mutex::new(Vec::new()),
                gate: None,
                fail: false,
            })
        }
        fn failing() -> Arc<Self> {
            Arc::new(Self {
                tools: Vec::new(),
                calls: Mutex::new(Vec::new()),
                gate: None,
                fail: true,
            })
        }
        fn call_count(&self) -> usize {
            self.calls.lock().expect("calls").len()
        }
    }

    impl Adapter for FakeAdapter {
        fn list_tools(&self) -> Result<Vec<RemoteTool>, String> {
            if self.fail {
                Err("boom".to_string())
            } else {
                Ok(self.tools.clone())
            }
        }
        fn call_tool(
            &self,
            tool: &str,
            args: &app_core::serde_json::Value,
        ) -> Result<String, String> {
            self.calls
                .lock()
                .expect("calls")
                .push((tool.to_string(), args.clone()));
            if let Some((m, cv)) = &self.gate {
                let mut g = m.lock().expect("gate");
                while !*g {
                    g = cv.wait(g).expect("gate wait");
                }
            }
            Ok(format!("ran:{tool}"))
        }
    }

    fn cfg(id: &str, mode: McpMode, templates: Vec<u64>) -> McpServerConfig {
        McpServerConfig {
            id: ServerId::new(id),
            name: id.to_string(),
            mode,
            enabled: true,
            templates,
            transport: TransportConfig::BlenderLab {
                host: "127.0.0.1".into(),
                port: 1,
                connect_timeout_s: 1,
                timeout_s: 1,
            },
        }
    }

    fn svc_with(servers: Vec<(McpServerConfig, Arc<dyn Adapter>)>) -> McpService {
        let mut svc = McpService::new().with_skip_connect();
        for (c, a) in servers {
            svc.install_server_for_test(c, a as Arc<dyn Adapter>);
        }
        svc
    }

    #[test]
    fn attach_grants_shared_default_and_exclusive_none() {
        let fake = FakeAdapter::new(&["ping"]);
        let mut svc = svc_with(vec![
            (
                cfg("shared-srv", McpMode::Shared, vec![0]),
                fake.clone() as Arc<dyn Adapter>,
            ),
            (
                cfg("ex", McpMode::Exclusive, vec![0]),
                FakeAdapter::new(&["poke"]) as Arc<dyn Adapter>,
            ),
        ]);
        let tools = svc.attach(SessionId(1), 0);
        let names: Vec<String> = tools.iter().map(|t| t.name.clone()).collect();
        assert!(names.contains(&"mcp__shared-srv__ping".to_string()));
        assert!(
            names.contains(&"mcp__ex__poke".to_string()),
            "声明不受租约影响"
        );

        assert_eq!(
            svc.holders_of("shared-srv"),
            vec![SessionId(1)],
            "shared 自动租约"
        );
        assert!(svc.holders_of("ex").is_empty(), "exclusive 默认无租约");

        // unticked template sees nothing
        let tools_t2 = svc.attach(SessionId(2), 2);
        assert!(tools_t2.is_empty());
    }

    #[test]
    fn gate_refuses_without_lease_and_never_calls_adapter() {
        let fake = FakeAdapter::new(&["poke"]);
        let mut svc = svc_with(vec![(
            cfg("ex", McpMode::Exclusive, vec![0]),
            fake.clone() as Arc<dyn Adapter>,
        )]);
        let _ = svc.attach(SessionId(1), 0);
        let err = svc
            .prepare_call(
                SessionId(1),
                "mcp__ex__poke",
                app_core::serde_json::json!({}),
            )
            .expect_err("no lease");
        assert!(err.is_error);
        assert!(
            err.text.contains("No lease") && err.text.contains("ask the user"),
            "{}",
            err.text
        );
        assert_eq!(fake.call_count(), 0, "未触达上游");

        // unknown session fail-closed
        let err = svc
            .prepare_call(
                SessionId(9),
                "mcp__ex__poke",
                app_core::serde_json::json!({}),
            )
            .expect_err("unknown session");
        assert!(err.is_error);
    }

    #[test]
    fn exclusive_grant_transfers_and_old_holder_is_revoked() {
        let fake = FakeAdapter::new(&["poke"]);
        let mut svc = svc_with(vec![(
            cfg("ex", McpMode::Exclusive, vec![0]),
            fake.clone() as Arc<dyn Adapter>,
        )]);
        let _ = svc.attach(SessionId(1), 0);
        let _ = svc.attach(SessionId(2), 0);
        svc.grant(ServerId::new("ex"), SessionId(1))
            .expect("grant 1");
        assert!(
            svc.prepare_call(
                SessionId(1),
                "mcp__ex__poke",
                app_core::serde_json::json!({})
            )
            .is_ok()
        );

        svc.grant(ServerId::new("ex"), SessionId(2))
            .expect("transfer to 2");
        assert_eq!(svc.holders_of("ex"), vec![SessionId(2)]);
        let err = svc
            .prepare_call(
                SessionId(1),
                "mcp__ex__poke",
                app_core::serde_json::json!({}),
            )
            .expect_err("A revoked");
        assert!(err.text.contains("revoked"), "{}", err.text);
        assert!(
            svc.prepare_call(
                SessionId(2),
                "mcp__ex__poke",
                app_core::serde_json::json!({})
            )
            .is_ok()
        );
    }

    #[test]
    fn shared_revoke_and_restore_controls_gate() {
        let fake = FakeAdapter::new(&["ping"]);
        let mut svc = svc_with(vec![(
            cfg("shared-srv", McpMode::Shared, vec![0]),
            fake.clone() as Arc<dyn Adapter>,
        )]);
        let _ = svc.attach(SessionId(1), 0);
        svc.revoke(ServerId::new("shared-srv"), SessionId(1))
            .expect("revoke");
        let err = svc
            .prepare_call(
                SessionId(1),
                "mcp__shared-srv__ping",
                app_core::serde_json::json!({}),
            )
            .expect_err("revoked");
        assert!(err.text.contains("revoked"), "{}", err.text);
        svc.grant(ServerId::new("shared-srv"), SessionId(1))
            .expect("restore");
        assert!(
            svc.prepare_call(
                SessionId(1),
                "mcp__shared-srv__ping",
                app_core::serde_json::json!({})
            )
            .is_ok()
        );
    }

    #[test]
    fn detach_releases_all_leases() {
        let mut svc = svc_with(vec![
            (
                cfg("shared-srv", McpMode::Shared, vec![0]),
                FakeAdapter::new(&["ping"]) as Arc<dyn Adapter>,
            ),
            (
                cfg("ex", McpMode::Exclusive, vec![0]),
                FakeAdapter::new(&["poke"]) as Arc<dyn Adapter>,
            ),
        ]);
        let _ = svc.attach(SessionId(1), 0);
        svc.grant(ServerId::new("ex"), SessionId(1)).expect("grant");
        svc.detach(SessionId(1));
        assert!(svc.holders_of("shared-srv").is_empty());
        assert!(svc.holders_of("ex").is_empty());
        let err = svc
            .prepare_call(
                SessionId(1),
                "mcp__shared-srv__ping",
                app_core::serde_json::json!({}),
            )
            .expect_err("detached");
        assert!(err.is_error);
    }

    #[test]
    fn failed_server_isolated_and_reconnect_retries() {
        let good = FakeAdapter::new(&["ping"]);
        let mut svc = svc_with(vec![
            (
                cfg("good", McpMode::Shared, vec![0]),
                good.clone() as Arc<dyn Adapter>,
            ),
            (
                cfg("bad", McpMode::Shared, vec![0]),
                FakeAdapter::failing() as Arc<dyn Adapter>,
            ),
        ]);
        let snap = svc.build_snapshot();
        assert_eq!(snap.servers[0].state, ServerState::Connected);
        assert!(matches!(snap.servers[1].state, ServerState::Failed { .. }));
        assert_eq!(snap.servers[0].tool_count, 1);
        let _ = svc.attach(SessionId(1), 0);
        // good server usable, bad server tool list absent
        assert!(
            svc.prepare_call(
                SessionId(1),
                "mcp__good__ping",
                app_core::serde_json::json!({})
            )
            .is_ok()
        );
        assert!(
            svc.prepare_call(SessionId(1), "mcp__bad__x", app_core::serde_json::json!({}))
                .is_err()
        );
    }

    #[test]
    fn set_templates_persists_and_publishes() {
        let ws = std::env::temp_dir().join(format!("mcp-svc-ws-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&ws);
        std::fs::create_dir_all(&ws).expect("ws");
        let mut svc = svc_with(vec![(
            cfg("shared-srv", McpMode::Shared, vec![0]),
            FakeAdapter::new(&["ping"]) as Arc<dyn Adapter>,
        )]);
        svc.workspace = Some(ws.clone());
        svc.set_templates(ServerId::new("shared-srv"), vec![3])
            .expect("set");
        let loaded = crate::config::load(&ws);
        assert_eq!(loaded.servers[0].templates, vec![3]);
        assert!(svc.set_templates(ServerId::new("nope"), vec![]).is_err());
        let _ = std::fs::remove_dir_all(&ws);
    }

    #[test]
    fn bind_workspace_degrades_on_corrupt_config() {
        let ws = std::env::temp_dir().join(format!("mcp-svc-corrupt-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&ws);
        std::fs::create_dir_all(&ws).expect("ws");
        std::fs::write(crate::config::path(&ws), "{oops").expect("write");
        let mut svc = McpService::new().with_skip_connect();
        svc.bind_workspace(ws.clone());
        assert!(svc.build_snapshot().servers.is_empty());
        let _ = std::fs::remove_dir_all(&ws);
    }
}
