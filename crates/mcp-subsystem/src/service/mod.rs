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
    McpCallResult, McpEvents, McpMode, McpServerDraft, McpServerView, McpServicePort, McpSnapshot,
    McpToolDef, McpTransportConfig, ProbeReport, ServerId, ServerState, parse_tool_name, tool_name,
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

/// 传输配置 → 适配器工厂（默认 `create_adapter`；测试缝可注入假适配器）。
pub type AdapterFactory =
    Arc<dyn Fn(&McpTransportConfig) -> Result<Arc<dyn Adapter>, String> + Send + Sync>;

/// 单服务器运行时状态（配置 + 适配器 + 工具缓存 + 租约）。
struct ServerRuntime {
    cfg: McpServerConfig,
    adapter: Option<Arc<dyn Adapter>>,
    tools: Vec<RemoteTool>,
    state: ServerState,
    shared_holders: HashSet<SessionId>,
    exclusive_holder: Option<SessionId>,
    /// 连接代数（change add-mcp-settings-panel D4）：每次发起连接递增，
    /// 回投结果代数不符即丢弃（防旧结果覆盖新编辑/禁用/删除）。
    connect_gen: u64,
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
            connect_gen: 0,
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
    /// 自身句柄（异步连接结果回投用；`spawn_actor` 装入）。
    me: Option<ActorRef<McpService>>,
    /// 传输 → 适配器工厂（默认 `create_adapter`；测试缝可注入）。
    adapter_factory: AdapterFactory,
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
            me: None,
            adapter_factory: Arc::new(create_adapter),
        }
    }

    pub fn with_skip_connect(mut self) -> Self {
        self.skip_connect = true;
        self
    }

    /// 测试缝：注入适配器工厂（异步 connect / probe 用例用假适配器）。
    pub fn with_adapter_factory(mut self, factory: AdapterFactory) -> Self {
        self.adapter_factory = factory;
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
                    transport_config: s.cfg.transport.clone(),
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
        let cfgs: Vec<McpServerConfig> = self.servers.iter().map(|s| s.cfg.clone()).collect();
        self.persist_cfgs(cfgs)
    }

    /// 落盘给定配置表（校验在 `config::save` 内；无工作区 = 空操作）。
    fn persist_cfgs(&self, servers: Vec<McpServerConfig>) -> Result<(), String> {
        let Some(ws) = &self.workspace else {
            return Ok(());
        };
        crate::config::save(ws, &McpConfig { servers })
    }

    /// 发起一次异步连接（change add-mcp-settings-panel D4）：
    ///
    /// 1. 推进该服务器的 `connect_gen`、清旧适配器/工具、置
    ///    `connecting`/`disabled` 并发布；
    /// 2. `create_adapter` + `list_tools` 整段交给阻塞池（不再卡 actor 信箱），
    ///    结果经 [`ConnectResult`] 回投；
    /// 3. 回投时代数不符 / 已禁用 / 已删除的结果丢弃（防旧结果覆盖新状态）。
    ///
    /// `skip_connect` 测试缝：不进阻塞池，直接同步落 `connected`（保留旧缝
    /// 的同步确定性）。
    fn start_connect(&mut self, idx: usize) {
        if idx >= self.servers.len() {
            return;
        }
        let enabled = self.servers[idx].cfg.enabled;
        let skip = self.skip_connect;
        let (id, connect_gen) = {
            let rt = &mut self.servers[idx];
            rt.connect_gen = rt.connect_gen.wrapping_add(1);
            rt.adapter = None;
            rt.tools.clear();
            rt.state = if !enabled {
                ServerState::Disabled
            } else if skip {
                ServerState::Connected
            } else {
                ServerState::Connecting
            };
            (rt.cfg.id.clone(), rt.connect_gen)
        };
        self.publish();
        if !enabled || skip {
            return;
        }
        let Some(me) = self.me.clone() else {
            let rt = &mut self.servers[idx];
            rt.state = ServerState::Failed {
                reason: "mcp service not attached".into(),
            };
            self.publish();
            return;
        };
        let transport = self.servers[idx].cfg.transport.clone();
        let factory = self.adapter_factory.clone();
        app_core::tokio::spawn(async move {
            let outcome = app_core::tokio::task::spawn_blocking(move || {
                let adapter = factory(&transport)?;
                let tools = adapter.list_tools()?;
                Ok((adapter, tools))
            })
            .await
            .unwrap_or_else(|e| Err(format!("mcp connect task failed: {e}")));
            let _ = me
                .tell(ConnectResult {
                    id,
                    connect_gen,
                    outcome,
                })
                .try_send();
        });
    }

    /// 连接结果回投（D4 竞态守卫）：仅当代数匹配、服务器仍在且仍启用、
    /// 状态仍为 `connecting` 时落地；其余一律丢弃。
    pub fn on_connect_result(&mut self, msg: ConnectResult) {
        let Some(idx) = self.servers.iter().position(|s| s.cfg.id == msg.id) else {
            return;
        };
        {
            let rt = &mut self.servers[idx];
            if rt.connect_gen != msg.connect_gen
                || !rt.cfg.enabled
                || rt.state != ServerState::Connecting
            {
                return;
            }
            match msg.outcome {
                Ok((adapter, tools)) => {
                    rt.adapter = Some(adapter);
                    rt.tools = tools;
                    rt.state = ServerState::Connected;
                }
                Err(reason) => {
                    rt.adapter = None;
                    rt.tools.clear();
                    rt.state = ServerState::Failed { reason };
                }
            }
        }
        self.publish();
    }

    /// 绑定工作区：读配置、连接 enabled 服务器、重置会话与租约。
    pub fn bind_workspace(&mut self, dir: PathBuf) {
        self.workspace = Some(dir.clone());
        self.sessions.clear();
        self.revoked.clear();
        let cfg = crate::config::load(&dir);
        self.servers = cfg.servers.into_iter().map(ServerRuntime::new).collect();
        for idx in 0..self.servers.len() {
            if self.servers[idx].cfg.enabled {
                self.start_connect(idx);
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
        if rt.state == ServerState::Connecting {
            return Err(McpCallResult::error(format!(
                "MCP server `{server}` is connecting — retry once it is connected."
            )));
        }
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
            self.persist()?;
            self.start_connect(idx);
        } else {
            let rt = &mut self.servers[idx];
            // 作废在途连接（迟到结果不得复活已禁用服务器，D4）。
            rt.connect_gen = rt.connect_gen.wrapping_add(1);
            rt.adapter = None;
            rt.tools.clear();
            rt.state = ServerState::Disabled;
            rt.shared_holders.clear();
            rt.exclusive_holder = None;
            self.persist()?;
            self.publish();
        }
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
        let Some(idx) = self.servers.iter().position(|s| s.cfg.id == server) else {
            return Err(format!("unknown MCP server: {server}"));
        };
        self.start_connect(idx);
        Ok(())
    }

    /// 校验一份服务器草稿（与 `config::validate` 同规则，面板预检之外的服务端兜底）。
    fn validate_draft(draft: &McpServerDraft) -> Result<(), String> {
        if !draft.id.is_valid() {
            return Err(format!("invalid server id: {}", draft.id.0));
        }
        if draft.name.trim().is_empty() {
            return Err(format!("empty server name: {}", draft.id.0));
        }
        match &draft.transport {
            McpTransportConfig::Stdio { command, .. } if command.trim().is_empty() => {
                Err(format!("empty stdio command: {}", draft.id.0))
            }
            McpTransportConfig::StreamableHttp { url, .. } if url.trim().is_empty() => {
                Err(format!("empty streamable-http url: {}", draft.id.0))
            }
            _ => Ok(()),
        }
    }

    /// 保存服务器草稿（add-mcp-settings-panel D6）：
    /// 校验 → 先落盘（失败不改内存）→ 插入或替换运行时 → 按需重连 → 发布。
    ///
    /// 编辑保留该服务器的租约；传输切换或重新启用会丢弃旧适配器/工具并重连；
    /// `id` 不可变（按 id 定位现有运行时）。
    pub fn save_server(&mut self, draft: McpServerDraft) -> Result<(), String> {
        Self::validate_draft(&draft)?;
        let existing = self.servers.iter().position(|s| s.cfg.id == draft.id);
        let new_cfg = McpServerConfig {
            id: draft.id.clone(),
            name: draft.name.clone(),
            mode: draft.mode,
            enabled: draft.enabled,
            templates: draft.templates.clone(),
            transport: draft.transport.clone(),
        };
        // 先算出候选配置表并校验/落盘（失败不改内存状态）。
        let mut cfgs: Vec<McpServerConfig> = self.servers.iter().map(|s| s.cfg.clone()).collect();
        match existing {
            Some(i) => cfgs[i] = new_cfg.clone(),
            None => cfgs.push(new_cfg.clone()),
        }
        let next = McpConfig { servers: cfgs };
        let Some(ws) = self.workspace.clone() else {
            next.validate()?;
            return self.apply_saved_server(existing, new_cfg);
        };
        crate::config::save(&ws, &next)?;
        self.apply_saved_server(existing, new_cfg)
    }

    /// `save_server` 的内存侧（落盘已在调用方完成）。
    fn apply_saved_server(
        &mut self,
        existing: Option<usize>,
        cfg: McpServerConfig,
    ) -> Result<(), String> {
        match existing {
            Some(idx) => {
                let transport_changed = self.servers[idx].cfg.transport != cfg.transport;
                let was_enabled = self.servers[idx].cfg.enabled;
                let now_enabled = cfg.enabled;
                self.servers[idx].cfg = cfg;
                if !now_enabled {
                    let rt = &mut self.servers[idx];
                    if was_enabled {
                        rt.connect_gen = rt.connect_gen.wrapping_add(1);
                        rt.shared_holders.clear();
                        rt.exclusive_holder = None;
                    }
                    rt.adapter = None;
                    rt.tools.clear();
                    rt.state = ServerState::Disabled;
                    self.publish();
                    Ok(())
                } else if transport_changed || !was_enabled {
                    self.start_connect(idx);
                    Ok(())
                } else {
                    self.publish();
                    Ok(())
                }
            }
            None => {
                let enabled = cfg.enabled;
                self.servers.push(ServerRuntime::new(cfg));
                let idx = self.servers.len() - 1;
                if enabled {
                    self.start_connect(idx);
                } else {
                    self.publish();
                }
                Ok(())
            }
        }
    }

    /// 删除服务器（add-mcp-settings-panel D6）：摘除运行时（租约随之而亡）→
    /// 落盘 → 发布；在途连接结果因找不到服务器而丢弃。
    pub fn remove_server(&mut self, server: ServerId) -> Result<(), String> {
        let Some(idx) = self.servers.iter().position(|s| s.cfg.id == server) else {
            return Err(format!("unknown MCP server: {server}"));
        };
        let cfgs: Vec<McpServerConfig> = self
            .servers
            .iter()
            .enumerate()
            .filter(|(i, _)| *i != idx)
            .map(|(_, s)| s.cfg.clone())
            .collect();
        self.persist_cfgs(cfgs)?;
        self.servers.remove(idx);
        self.revoked.retain(|(id, _)| id != &server);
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

/// 异步连接结果回投（阻塞池 → actor 信箱）。
pub struct ConnectResult {
    pub id: ServerId,
    pub connect_gen: u64,
    pub outcome: Result<(Arc<dyn Adapter>, Vec<RemoteTool>), String>,
}

/// 保存服务器草稿（ask 形）。
pub struct SaveServerMsg {
    pub draft: McpServerDraft,
    pub reply: oneshot::Sender<Result<(), String>>,
}

/// 删除服务器（ask 形）。
pub struct RemoveServerMsg {
    pub server: ServerId,
    pub reply: oneshot::Sender<Result<(), String>>,
}

/// Connect Check（探测草稿传输；不落盘、不改状态）。
pub struct ProbeMsg {
    pub transport: McpTransportConfig,
    pub reply: oneshot::Sender<Result<ProbeReport, String>>,
}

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

impl Message<ConnectResult> for McpService {
    type Reply = ();
    async fn handle(
        &mut self,
        msg: ConnectResult,
        _ctx: &mut Context<Self, Self::Reply>,
    ) -> Self::Reply {
        self.on_connect_result(msg);
    }
}

impl Message<SaveServerMsg> for McpService {
    type Reply = ();
    async fn handle(
        &mut self,
        msg: SaveServerMsg,
        _ctx: &mut Context<Self, Self::Reply>,
    ) -> Self::Reply {
        let result = self.save_server(msg.draft);
        let _ = msg.reply.send(result);
    }
}

impl Message<RemoveServerMsg> for McpService {
    type Reply = ();
    async fn handle(
        &mut self,
        msg: RemoveServerMsg,
        _ctx: &mut Context<Self, Self::Reply>,
    ) -> Self::Reply {
        let result = self.remove_server(msg.server);
        let _ = msg.reply.send(result);
    }
}

impl Message<ProbeMsg> for McpService {
    type Reply = ();
    async fn handle(
        &mut self,
        msg: ProbeMsg,
        _ctx: &mut Context<Self, Self::Reply>,
    ) -> Self::Reply {
        // Connect Check：阻塞池执行，actor 信箱继续服务（不卡在途探测）。
        // 不碰 servers / connect_gen / 租约 / 配置文件。
        let factory = self.adapter_factory.clone();
        let transport = msg.transport;
        let reply = msg.reply;
        app_core::tokio::spawn(async move {
            let report = app_core::tokio::task::spawn_blocking(move || {
                let adapter = factory(&transport)?;
                let tools = adapter.list_tools()?;
                Ok(ProbeReport {
                    tool_count: tools.len(),
                })
            })
            .await
            .unwrap_or_else(|e| Err(format!("mcp probe task failed: {e}")));
            let _ = reply.send(report);
        });
    }
}

// ---------- 直起工厂 + 端口适配 ----------

pub fn spawn_service(
    handle: &app_core::tokio::runtime::Handle,
    on_crash: impl FnOnce() + Send + 'static,
) -> Result<ActorRef<McpService>, String> {
    spawn_actor(handle, McpService::new(), on_crash)
}

/// 直起给定服务实例（测试缝注入假适配器工厂用）；其余同 [`spawn_service`]。
pub fn spawn_actor(
    handle: &app_core::tokio::runtime::Handle,
    mut actor: McpService,
    on_crash: impl FnOnce() + Send + 'static,
) -> Result<ActorRef<McpService>, String> {
    let pair = mailbox::bounded::<McpService>(SERVICE_MAILBOX_BOUND);
    let prepared = PreparedActor::new(pair);
    let actor_ref = prepared.actor_ref().clone();
    // 自身句柄装入：异步连接结果经它回投信箱。
    actor.me = Some(actor_ref.clone());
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

    fn save_server(&self, draft: McpServerDraft) -> PortFuture<Result<(), String>> {
        let actor = self.0.clone();
        Box::pin(async move {
            let (tx, rx) = oneshot::channel();
            if actor
                .tell(SaveServerMsg { draft, reply: tx })
                .try_send()
                .is_err()
            {
                return Err("MCP service unreachable".into());
            }
            rx.await
                .unwrap_or_else(|_| Err("MCP save reply channel closed".into()))
        })
    }

    fn remove_server(&self, server: ServerId) -> PortFuture<Result<(), String>> {
        let actor = self.0.clone();
        Box::pin(async move {
            let (tx, rx) = oneshot::channel();
            if actor
                .tell(RemoveServerMsg { server, reply: tx })
                .try_send()
                .is_err()
            {
                return Err("MCP service unreachable".into());
            }
            rx.await
                .unwrap_or_else(|_| Err("MCP remove reply channel closed".into()))
        })
    }

    fn probe_transport(
        &self,
        transport: McpTransportConfig,
    ) -> PortFuture<Result<ProbeReport, String>> {
        let actor = self.0.clone();
        Box::pin(async move {
            let (tx, rx) = oneshot::channel();
            if actor
                .tell(ProbeMsg {
                    transport,
                    reply: tx,
                })
                .try_send()
                .is_err()
            {
                return Err("MCP service unreachable".into());
            }
            rx.await
                .unwrap_or_else(|_| Err("MCP probe reply channel closed".into()))
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use app_core::contract::mcp::McpMode;
    use app_core::contract::mcp::McpTransportConfig;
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
            transport: McpTransportConfig::BlenderLab {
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

    // ---------- change add-mcp-settings-panel：异步连接 / 保存 / 删除 / probe ----------

    use app_core::contract::mcp::{McpServerDraft, ProbeReport};
    use std::sync::Condvar;
    use std::sync::atomic::{AtomicUsize, Ordering as AtomOrd};
    use std::time::Duration;

    fn tool(name: &str) -> RemoteTool {
        RemoteTool {
            name: name.to_string(),
            description: format!("tool {name}"),
            parameters: app_core::serde_json::json!({"type": "object"}),
        }
    }

    fn stdio_cfg(command: &str) -> McpTransportConfig {
        McpTransportConfig::Stdio {
            command: command.to_string(),
            args: Vec::new(),
            env: Default::default(),
            cwd: None,
        }
    }

    fn draft(id: &str, command: &str, enabled: bool) -> McpServerDraft {
        McpServerDraft {
            id: ServerId::new(id),
            name: id.to_string(),
            mode: McpMode::Shared,
            enabled,
            transport: stdio_cfg(command),
            templates: vec![0],
        }
    }

    fn temp_ws(tag: &str) -> PathBuf {
        let p = std::env::temp_dir().join(format!("mcp-svc-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&p);
        std::fs::create_dir_all(&p).expect("create temp ws");
        p
    }

    /// 一次性门闩：`list_tools` 进闸门（`enter`）后等 `release`。
    #[derive(Clone, Default)]
    struct Block {
        state: Arc<(Mutex<(bool, bool)>, Condvar)>,
    }

    impl Block {
        fn enter(&self) {
            let (m, cv) = &*self.state;
            let mut g = m.lock().expect("block");
            g.0 = true;
            cv.notify_all();
            while !g.1 {
                g = cv.wait(g).expect("block wait");
            }
        }
        fn is_started(&self) -> bool {
            self.state.0.lock().expect("block").0
        }
        fn release(&self) {
            let (m, cv) = &*self.state;
            let mut g = m.lock().expect("block");
            g.1 = true;
            cv.notify_all();
        }
    }

    struct BlockingAdapter {
        tools: Vec<RemoteTool>,
        block: Block,
        calls: Arc<AtomicUsize>,
    }

    impl Adapter for BlockingAdapter {
        fn list_tools(&self) -> Result<Vec<RemoteTool>, String> {
            self.block.enter();
            Ok(self.tools.clone())
        }
        fn call_tool(&self, _: &str, _: &app_core::serde_json::Value) -> Result<String, String> {
            self.calls.fetch_add(1, AtomOrd::SeqCst);
            Ok("ran".into())
        }
    }

    #[derive(Clone, Default)]
    struct TestKit {
        block: Block,
        block_calls: Arc<AtomicUsize>,
    }

    /// 假传输工厂（按 stdio command 名选行为）：
    /// `slow` 卡在 list_tools（返回旧工具 `old`）、`fast` 立即成功（2 工具）、
    /// `fail` 失败（boom）、`block` 卡住等待释放（probe 用）。
    fn test_factory(kit: &TestKit) -> AdapterFactory {
        let block = kit.block.clone();
        let calls = kit.block_calls.clone();
        Arc::new(
            move |transport: &McpTransportConfig| -> Result<Arc<dyn Adapter>, String> {
                let cmd = match transport {
                    McpTransportConfig::Stdio { command, .. } => command.as_str(),
                    _ => "other",
                };
                match cmd {
                    "slow" => Ok(Arc::new(BlockingAdapter {
                        tools: vec![tool("old")],
                        block: block.clone(),
                        calls: calls.clone(),
                    })),
                    "block" => Ok(Arc::new(BlockingAdapter {
                        tools: vec![tool("p")],
                        block: block.clone(),
                        calls: calls.clone(),
                    })),
                    "fast" => Ok(FakeAdapter::new(&["a", "b"]) as Arc<dyn Adapter>),
                    "fail" => Ok(FakeAdapter::failing() as Arc<dyn Adapter>),
                    other => Err(format!("unknown transport: {other}")),
                }
            },
        )
    }

    struct Rec(Mutex<Vec<McpSnapshot>>);
    impl Rec {
        fn new() -> Arc<Self> {
            Arc::new(Self(Mutex::new(Vec::new())))
        }
        fn count(&self) -> usize {
            self.0.lock().expect("rec").len()
        }
        fn last_state(&self, id: &str) -> Option<ServerState> {
            self.0.lock().expect("rec").last().and_then(|s| {
                s.servers
                    .iter()
                    .find(|x| x.id.0 == id)
                    .map(|x| x.state.clone())
            })
        }
        fn last_tool_count(&self, id: &str) -> Option<usize> {
            self.0.lock().expect("rec").last().and_then(|s| {
                s.servers
                    .iter()
                    .find(|x| x.id.0 == id)
                    .map(|x| x.tool_count)
            })
        }
        fn ever_saw(&self, id: &str, want: &ServerState) -> bool {
            self.0
                .lock()
                .expect("rec")
                .iter()
                .any(|s| s.servers.iter().any(|x| x.id.0 == id && &x.state == want))
        }
    }
    impl McpEvents for Rec {
        fn on_snapshot(&self, snapshot: McpSnapshot) {
            self.0.lock().expect("rec").push(snapshot);
        }
    }

    fn spawn_with_factory(kit: &TestKit) -> ActorRef<McpService> {
        let handle = app_core::tokio::runtime::Handle::current();
        spawn_actor(
            &handle,
            McpService::new().with_adapter_factory(test_factory(kit)),
            || {},
        )
        .expect("spawn actor")
    }

    async fn wait_until(mut pred: impl FnMut() -> bool) {
        for _ in 0..400 {
            if pred() {
                return;
            }
            app_core::tokio::time::sleep(Duration::from_millis(5)).await;
        }
        panic!("condition not met in time");
    }

    async fn wait_state(
        rec: &Arc<Rec>,
        id: &str,
        want: impl Fn(&ServerState) -> bool,
    ) -> ServerState {
        for _ in 0..400 {
            if let Some(st) = rec.last_state(id)
                && want(&st)
            {
                return st;
            }
            app_core::tokio::time::sleep(Duration::from_millis(5)).await;
        }
        panic!("state for {id} not reached");
    }

    #[app_core::tokio::test(crate = "app_core::tokio", flavor = "multi_thread", worker_threads = 2)]
    async fn async_connect_reports_connecting_then_connected_and_failed() {
        let kit = TestKit::default();
        let actor = spawn_with_factory(&kit);
        let rec = Rec::new();
        let _ = actor
            .tell(WatchReq {
                deliver: rec.clone(),
            })
            .try_send();
        let port = McpServiceAdapter(actor.clone());

        port.save_server(draft("fast-srv", "fast", true))
            .await
            .expect("save fast");
        wait_state(&rec, "fast-srv", |s| *s == ServerState::Connected).await;
        assert!(
            rec.ever_saw("fast-srv", &ServerState::Connecting),
            "connecting 必须先于 connected 发布"
        );
        assert_eq!(rec.last_tool_count("fast-srv"), Some(2));

        port.save_server(draft("fail-srv", "fail", true))
            .await
            .expect("save fail");
        let st = wait_state(&rec, "fail-srv", |s| {
            matches!(s, ServerState::Failed { .. })
        })
        .await;
        assert!(format!("{st:?}").contains("boom"), "{st:?}");
    }

    #[app_core::tokio::test(crate = "app_core::tokio", flavor = "multi_thread", worker_threads = 2)]
    async fn superseded_connect_result_is_ignored() {
        let kit = TestKit::default();
        let actor = spawn_with_factory(&kit);
        let rec = Rec::new();
        let _ = actor
            .tell(WatchReq {
                deliver: rec.clone(),
            })
            .try_send();
        let port = McpServiceAdapter(actor.clone());

        port.save_server(draft("srv", "slow", true))
            .await
            .expect("save slow");
        wait_until(|| kit.block.is_started()).await;
        assert_eq!(rec.last_state("srv"), Some(ServerState::Connecting));

        port.save_server(draft("srv", "fast", true))
            .await
            .expect("save fast");
        wait_state(&rec, "srv", |s| *s == ServerState::Connected).await;
        assert_eq!(rec.last_tool_count("srv"), Some(2));

        kit.block.release();
        app_core::tokio::time::sleep(Duration::from_millis(150)).await;
        assert_eq!(
            rec.last_state("srv"),
            Some(ServerState::Connected),
            "迟到结果不得覆盖新连接"
        );
        assert_eq!(rec.last_tool_count("srv"), Some(2));
    }

    #[app_core::tokio::test(crate = "app_core::tokio", flavor = "multi_thread", worker_threads = 2)]
    async fn disabling_while_connecting_stays_disabled() {
        let kit = TestKit::default();
        let actor = spawn_with_factory(&kit);
        let rec = Rec::new();
        let _ = actor
            .tell(WatchReq {
                deliver: rec.clone(),
            })
            .try_send();
        let port = McpServiceAdapter(actor.clone());

        port.save_server(draft("srv", "slow", true))
            .await
            .expect("save slow");
        wait_until(|| kit.block.is_started()).await;
        assert!(port.set_enabled(ServerId::new("srv"), false));
        wait_state(&rec, "srv", |s| *s == ServerState::Disabled).await;

        kit.block.release();
        app_core::tokio::time::sleep(Duration::from_millis(150)).await;
        assert_eq!(rec.last_state("srv"), Some(ServerState::Disabled));
        assert_eq!(rec.last_tool_count("srv"), Some(0));
    }

    #[app_core::tokio::test(crate = "app_core::tokio", flavor = "multi_thread", worker_threads = 2)]
    async fn calls_during_connecting_are_refused_without_upstream_contact() {
        let kit = TestKit::default();
        let actor = spawn_with_factory(&kit);
        let rec = Rec::new();
        let _ = actor
            .tell(WatchReq {
                deliver: rec.clone(),
            })
            .try_send();
        let port = McpServiceAdapter(actor.clone());

        port.save_server(draft("srv", "slow", true))
            .await
            .expect("save slow");
        wait_until(|| kit.block.is_started()).await;
        let tools = port.attach_session(SessionId(1), 0).await;
        assert!(tools.is_empty(), "connecting 期无工具声明");
        assert_eq!(
            port.snapshot().await.servers[0].state,
            ServerState::Connecting
        );

        let res = port
            .call_tool(
                SessionId(1),
                "mcp__srv__old".into(),
                app_core::serde_json::json!({}),
            )
            .await;
        assert!(res.is_error);
        assert!(res.text.contains("connecting"), "{}", res.text);
        assert_eq!(kit.block_calls.load(AtomOrd::SeqCst), 0, "未触达上游");

        kit.block.release();
        wait_state(&rec, "srv", |s| *s == ServerState::Connected).await;
    }

    #[app_core::tokio::test(crate = "app_core::tokio", flavor = "multi_thread", worker_threads = 2)]
    async fn probe_reports_tools_or_reason_without_touching_state_or_config() {
        let kit = TestKit::default();
        let ws = temp_ws("probe");
        let actor = spawn_with_factory(&kit);
        let rec = Rec::new();
        let _ = actor
            .tell(WatchReq {
                deliver: rec.clone(),
            })
            .try_send();
        let port = McpServiceAdapter(actor.clone());
        assert!(port.bind_workspace(ws.clone()));
        wait_until(|| rec.count() > 0).await;
        port.save_server(draft("srv", "fast", false))
            .await
            .expect("seed");
        wait_state(&rec, "srv", |s| *s == ServerState::Disabled).await;

        let file = crate::config::path(&ws);
        let before = std::fs::read(&file).expect("config written");
        let n_before = rec.count();

        let report = port
            .probe_transport(stdio_cfg("fast"))
            .await
            .expect("probe ok");
        assert_eq!(report, ProbeReport { tool_count: 2 });

        let err = port
            .probe_transport(stdio_cfg("fail"))
            .await
            .expect_err("probe fail");
        assert!(err.contains("boom"), "{err}");
        let err = port
            .probe_transport(stdio_cfg("nope"))
            .await
            .expect_err("unknown transport");
        assert!(err.contains("unknown transport"), "{err}");

        assert_eq!(
            std::fs::read(&file).expect("config still there"),
            before,
            "probe 不得改写配置"
        );
        assert_eq!(rec.count(), n_before, "probe 不得发布快照/改状态");
        assert_eq!(
            port.snapshot().await.servers[0].state,
            ServerState::Disabled
        );
        let _ = std::fs::remove_dir_all(&ws);
    }

    #[app_core::tokio::test(crate = "app_core::tokio", flavor = "multi_thread", worker_threads = 2)]
    async fn probe_in_flight_does_not_stall_other_operations() {
        let kit = TestKit::default();
        let actor = spawn_with_factory(&kit);
        let rec = Rec::new();
        let _ = actor
            .tell(WatchReq {
                deliver: rec.clone(),
            })
            .try_send();
        let port = McpServiceAdapter(actor.clone());
        port.save_server(draft("srv", "fast", false))
            .await
            .expect("seed");
        wait_until(|| rec.count() > 0).await;

        let probe_port = McpServiceAdapter(actor.clone());
        let task =
            app_core::tokio::spawn(
                async move { probe_port.probe_transport(stdio_cfg("block")).await },
            );
        wait_until(|| kit.block.is_started()).await;

        let snap = app_core::tokio::time::timeout(Duration::from_secs(2), port.snapshot())
            .await
            .expect("探测在途时 actor 仍应应答");
        assert_eq!(snap.servers.len(), 1);

        kit.block.release();
        let report = app_core::tokio::time::timeout(Duration::from_secs(2), task)
            .await
            .expect("probe join")
            .expect("join")
            .expect("probe ok");
        assert_eq!(report, ProbeReport { tool_count: 1 });
    }

    #[test]
    fn save_server_adds_persists_and_edits_keep_leases() {
        let ws = temp_ws("save");
        let mut svc = McpService::new().with_skip_connect();
        svc.workspace = Some(ws.clone());

        svc.save_server(draft("srv", "cmd", true))
            .expect("save new");
        let loaded = crate::config::load(&ws);
        assert_eq!(loaded.servers.len(), 1);
        assert_eq!(loaded.servers[0].id, ServerId::new("srv"));
        assert_eq!(svc.build_snapshot().servers.len(), 1);

        let _ = svc.attach(SessionId(1), 0);
        assert_eq!(svc.holders_of("srv"), vec![SessionId(1)]);
        let state_before = svc.build_snapshot().servers[0].state.clone();

        let mut edit = draft("srv", "cmd", true);
        edit.name = "Renamed".into();
        svc.save_server(edit).expect("save edit");
        assert_eq!(svc.holders_of("srv"), vec![SessionId(1)], "编辑保留租约");
        assert_eq!(svc.build_snapshot().servers[0].name, "Renamed");
        assert_eq!(
            svc.build_snapshot().servers[0].state,
            state_before,
            "仅改名不重连"
        );
        assert_eq!(crate::config::load(&ws).servers[0].name, "Renamed");

        // 新增第二台服务器：落盘 + 列表出现，第一台状态不变
        let state_first = svc.build_snapshot().servers[0].state.clone();
        svc.save_server(draft("second", "cmd2", true))
            .expect("save second");
        let snap = svc.build_snapshot();
        assert_eq!(snap.servers.len(), 2);
        assert_eq!(snap.servers[0].state, state_first, "其他服务器状态不变");
        assert_eq!(crate::config::load(&ws).servers.len(), 2);
        let _ = std::fs::remove_dir_all(&ws);
    }

    #[test]
    fn save_server_transport_switch_drops_old_adapter_and_tools() {
        let ws = temp_ws("switch");
        let mut svc = svc_with(vec![
            (
                cfg("srv", McpMode::Shared, vec![0]),
                FakeAdapter::new(&["ping"]) as Arc<dyn Adapter>,
            ),
            (
                cfg("other", McpMode::Shared, vec![0]),
                FakeAdapter::new(&["keep"]) as Arc<dyn Adapter>,
            ),
        ]);
        svc.workspace = Some(ws.clone());
        let _ = svc.attach(SessionId(1), 0);
        assert_eq!(svc.build_snapshot().servers[0].tool_count, 1);
        let other_before = svc.build_snapshot().servers[1].clone();

        svc.save_server(draft("srv", "fast", true))
            .expect("switch transport");
        let snap = svc.build_snapshot();
        assert_eq!(snap.servers[0].tool_count, 0, "旧适配器工具被丢弃");
        assert_eq!(
            snap.servers[0].transport,
            app_core::contract::mcp::McpTransportKind::Stdio
        );
        assert_eq!(svc.holders_of("srv"), vec![SessionId(1)], "租约保留");
        assert_eq!(snap.servers[1], other_before, "其他服务器状态不变");
        assert_eq!(
            crate::config::load(&ws).servers[0].transport,
            stdio_cfg("fast")
        );
        let _ = std::fs::remove_dir_all(&ws);
    }

    #[test]
    fn save_server_rejects_invalid_draft_without_touching_file_or_state() {
        let ws = temp_ws("invalid");
        let mut svc = McpService::new().with_skip_connect();
        svc.workspace = Some(ws.clone());
        svc.save_server(draft("ok-srv", "cmd", true)).expect("seed");
        let file = crate::config::path(&ws);
        let before = std::fs::read(&file).expect("seed 后应有配置文件");

        let err = svc
            .save_server(draft("Bad__Id", "cmd", true))
            .expect_err("非法 id");
        assert!(err.contains("invalid server id"), "{err}");

        let mut noname = draft("new-srv", "cmd", true);
        noname.name = "   ".into();
        let err = svc.save_server(noname).expect_err("空名字");
        assert!(err.contains("empty server name"), "{err}");

        let err = svc
            .save_server(draft("new-srv", "", true))
            .expect_err("空 command");
        assert!(err.contains("empty stdio command"), "{err}");

        assert_eq!(
            std::fs::read(&file).expect("file"),
            before,
            "非法草稿不写盘"
        );
        assert_eq!(svc.build_snapshot().servers.len(), 1, "内存列表不变");
        let _ = std::fs::remove_dir_all(&ws);
    }

    #[test]
    fn remove_server_persists_and_drops_leases() {
        let ws = temp_ws("remove");
        let mut svc = svc_with(vec![
            (
                cfg("srv", McpMode::Shared, vec![0]),
                FakeAdapter::new(&["ping"]) as Arc<dyn Adapter>,
            ),
            (
                cfg("keep", McpMode::Shared, vec![0]),
                FakeAdapter::new(&["ping"]) as Arc<dyn Adapter>,
            ),
        ]);
        svc.workspace = Some(ws.clone());
        let _ = svc.attach(SessionId(1), 0);
        assert_eq!(svc.holders_of("srv"), vec![SessionId(1)]);

        svc.remove_server(ServerId::new("srv")).expect("remove");
        let snap = svc.build_snapshot();
        assert!(snap.servers.iter().all(|s| s.id.0 != "srv"));
        assert!(svc.holders_of("srv").is_empty(), "租约随运行时而亡");
        let loaded = crate::config::load(&ws);
        assert_eq!(loaded.servers.len(), 1);
        assert_eq!(loaded.servers[0].id, ServerId::new("keep"));

        let err = svc
            .prepare_call(
                SessionId(1),
                "mcp__srv__ping",
                app_core::serde_json::json!({}),
            )
            .expect_err("已删除服务器的调用被拒");
        assert!(err.text.contains("Unknown MCP server"), "{}", err.text);
        assert!(svc.remove_server(ServerId::new("nope")).is_err());
        let _ = std::fs::remove_dir_all(&ws);
    }
}
