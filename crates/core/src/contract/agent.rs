//! `agent` 域契约（阶段 A 迁移）：跨域共享词汇 re-export + 模板/启动配方
//! 词汇 + 会话 IO 端口（三方类型已收窄为 core 词汇/不透明句柄，本文件不
//! 依赖 pi-shell-rs / kameo / tokio）。

use std::any::Any;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use super::PortFuture;

/// 会话身份/投影/位置词汇（原 shared-vocab，现 `core::vocab`）。
pub use crate::vocab::{
    SessionId, SessionInfo, SessionLocation, SessionStatus, SessionView, display_label,
};

use serde::{Deserialize, Serialize};

/// 模板身份：0 保留给 Default，自定义模板 id >= 1。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(transparent)]
pub struct TemplateId(pub u64);

impl TemplateId {
    /// Default 模板的保留 id。
    pub const DEFAULT: TemplateId = TemplateId(0);

    pub fn is_default(self) -> bool {
        self.0 == 0
    }
}

impl std::fmt::Display for TemplateId {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.0)
    }
}

/// 模板类型：仅分类标签，不施加任何预设。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum TemplateKind {
    Explorer,
    Implementer,
    Reviewer,
    #[default]
    Customization,
}

impl TemplateKind {
    pub const ALL: [TemplateKind; 4] = [
        TemplateKind::Explorer,
        TemplateKind::Implementer,
        TemplateKind::Reviewer,
        TemplateKind::Customization,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            TemplateKind::Explorer => "explorer",
            TemplateKind::Implementer => "implementer",
            TemplateKind::Reviewer => "reviewer",
            TemplateKind::Customization => "customization",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            TemplateKind::Explorer => "Explorer",
            TemplateKind::Implementer => "Implementer",
            TemplateKind::Reviewer => "Reviewer",
            TemplateKind::Customization => "Customization",
        }
    }
}

/// 模板工具开关（三类：pi 内置 8 个 + pi 扩展 `codemode` + 外部注入 3 个）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct ToolSwitches {
    pub read: bool,
    pub bash: bool,
    pub powershell: bool,
    pub edit: bool,
    pub write: bool,
    pub grep: bool,
    pub find: bool,
    pub ls: bool,
    pub ask_user: bool,
    pub handoff_to_implement: bool,
    /// change add-common-missive 3.1：`common_missive` 注入工具开关；
    /// serde default 让旧配置文件（无此字段）加载为关闭。
    #[serde(default)]
    pub common_missive: bool,
    /// change add-codemode-tool-switch 1.1：pi 内置扩展工具 `codemode`
    /// 开关（第三类 "pi 扩展工具" 首个成员）；serde default 让旧配置
    /// 文件（无此字段）加载为关闭。
    #[serde(default)]
    pub codemode: bool,
}

impl Default for ToolSwitches {
    fn default() -> Self {
        Self {
            read: false,
            bash: false,
            powershell: false,
            edit: false,
            write: false,
            grep: false,
            find: false,
            ls: false,
            ask_user: false,
            handoff_to_implement: false,
            common_missive: false,
            codemode: false,
        }
    }
}

impl ToolSwitches {
    /// 内置工具（按稳定顺序）。
    pub fn builtin_tool_names(&self) -> Vec<&'static str> {
        let mut out = Vec::new();
        for (on, name) in [
            (self.read, "read"),
            (self.bash, "bash"),
            (self.powershell, "powershell"),
            (self.edit, "edit"),
            (self.write, "write"),
            (self.grep, "grep"),
            (self.find, "find"),
            (self.ls, "ls"),
        ] {
            if on {
                out.push(name);
            }
        }
        out
    }

    /// 外部注入工具（按稳定顺序）。
    pub fn injected_tool_names(&self) -> Vec<&'static str> {
        let mut out = Vec::new();
        if self.ask_user {
            out.push("ask_user");
        }
        if self.handoff_to_implement {
            out.push("handoff_to_implement");
        }
        if self.common_missive {
            out.push("common_missive");
        }
        out
    }

    /// pi 扩展工具（按稳定顺序；change add-codemode-tool-switch D1 第三类，
    /// `tool_search` 等后续扩展工具在此留位）。
    pub fn extension_tool_names(&self) -> Vec<&'static str> {
        let mut out = Vec::new();
        if self.codemode {
            out.push("codemode");
        }
        out
    }

    /// `--tools` 允许列表：内置工具在前，扩展工具居中，注入工具在后
    /// （change add-codemode-tool-switch D3 排序）。
    pub fn allowlist(&self) -> Vec<&'static str> {
        let mut out = self.builtin_tool_names();
        out.extend(self.extension_tool_names());
        out.extend(self.injected_tool_names());
        out
    }

    /// 是否没有任何工具启用。
    pub fn all_off(&self) -> bool {
        self.allowlist().is_empty()
    }
}

/// 模板（完整启动配方）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AgentTemplate {
    pub id: TemplateId,
    pub name: String,
    pub kind: TemplateKind,
    /// 空串 = 不加 --system-prompt，沿用 pi 默认。
    pub system_prompt: String,
    pub tools: ToolSwitches,
    pub trusted: bool,
}

/// 服务解析模板后交给会话工厂的启动配方（consumed at spawn）。
#[derive(Debug, Clone, PartialEq)]
pub struct LaunchRecipe {
    pub trusted: bool,
    pub system_prompt: String,
    pub tools: ToolSwitches,
    /// 工作区级 skill 目录（change add-workspace-skills-injection D4）：
    /// 非模板字段 —— `AgentTemplate::recipe()` 留空，由服务在 `create` 时
    /// 向 workspace 端口取回后填入；每项在启动尾部展开为 `--skill <dir>`。
    pub skill_dirs: Vec<PathBuf>,
    /// MCP 工具名（change add-mcp-subsystem D8）：非模板字段 —— 由服务在
    /// `create` 时向 MCP 端口 attach 会话取回（反向勾选模板的服务器工具），
    /// 在启动尾部并入 `--tools` 允许列表（独立于模板开关）。
    pub mcp_tools: Vec<String>,
    /// MCP 工具声明（名称/描述/参数 schema；宿主据此转成 pi `ToolSpec`
    /// 注入工具桥）。与 `mcp_tools` 同名同序。
    pub mcp_tool_defs: Vec<crate::contract::mcp::McpToolDef>,
}

impl AgentTemplate {
    pub fn recipe(&self) -> LaunchRecipe {
        LaunchRecipe {
            trusted: self.trusted,
            system_prompt: self.system_prompt.clone(),
            tools: self.tools,
            skill_dirs: Vec::new(),
            mcp_tools: Vec::new(),
            mcp_tool_defs: Vec::new(),
        }
    }
}

/// 内存合成的 Default 模板（design D1）：id 0、`Default`、customization、
/// 空提示词、read/bash/edit/write + ask_user + handoff_to_implement +
/// common_missive、trusted = true。
pub fn default_template() -> AgentTemplate {
    AgentTemplate {
        id: TemplateId::DEFAULT,
        name: "Default".to_string(),
        kind: TemplateKind::Customization,
        system_prompt: String::new(),
        tools: ToolSwitches {
            read: true,
            bash: true,
            powershell: false,
            edit: true,
            write: true,
            grep: false,
            find: false,
            ls: false,
            ask_user: true,
            handoff_to_implement: true,
            common_missive: true,
            codemode: false,
        },
        trusted: true,
    }
}

/// agent 服务端口键。
pub const AGENT_SERVICE_KEY: crate::skeleton::PortKey<dyn AgentServicePort> =
    crate::skeleton::PortKey::new("agent.service");
/// sessions VM 端口键。
pub const SESSIONS_VM_KEY: crate::skeleton::PortKey<dyn SessionsVm> =
    crate::skeleton::PortKey::new("agent.sessions");
/// 会话生命周期端口键（workspace 清场消费）。
pub const SESSION_LIFECYCLE_KEY: crate::skeleton::PortKey<dyn SessionLifecyclePort> =
    crate::skeleton::PortKey::new("agent.session-lifecycle");
/// 会话工厂端口键。
pub const SESSION_FACTORY_KEY: crate::skeleton::PortKey<SessionFactoryPort> =
    crate::skeleton::PortKey::new("agent.session-factory");
/// idle 查询等待上界（转发/关闭链共用）。
pub const IDLE_TIMEOUT: Duration = Duration::from_secs(2);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_template_carries_expected_recipe() {
        let t = default_template();
        assert_eq!(t.id, TemplateId(0));
        assert_eq!(t.name, "Default");
        assert_eq!(t.kind, TemplateKind::Customization);
        assert_eq!(t.system_prompt, "");
        assert!(t.trusted);
        assert_eq!(
            t.tools.allowlist(),
            vec![
                "read",
                "bash",
                "edit",
                "write",
                "ask_user",
                "handoff_to_implement",
                "common_missive"
            ]
        );
        assert!(!t.tools.powershell);
        assert!(!t.tools.grep);
        // change add-codemode-tool-switch 1.3：Default 的扩展工具关闭
        assert!(!t.tools.codemode, "Default 模板 codemode 关闭");
        assert!(!t.tools.find);
        assert!(!t.tools.ls);
    }

    #[test]
    fn tool_switches_round_trip_serde() {
        let tools = ToolSwitches {
            read: true,
            bash: false,
            powershell: true,
            edit: false,
            write: true,
            grep: false,
            find: true,
            ls: false,
            ask_user: true,
            handoff_to_implement: false,
            common_missive: true,
            codemode: true,
        };
        let text = serde_json::to_string(&tools).expect("serialize");
        let back: ToolSwitches = serde_json::from_str(&text).expect("deserialize");
        assert_eq!(back, tools, "每个开关单独往返（12 个）");
        assert_eq!(
            tools.allowlist(),
            vec![
                "read",
                "powershell",
                "write",
                "find",
                "codemode",
                "ask_user",
                "common_missive"
            ]
        );
    }

    /// change add-codemode-tool-switch 1.1：旧配置（无 `codemode` 字段）
    /// 加载为关闭，不报错（与 `common_missive` 同构的 serde default）。
    #[test]
    fn legacy_tool_switches_load_codemode_off() {
        let legacy = r#"{
            "read": true, "bash": true, "powershell": false, "edit": false,
            "write": false, "grep": false, "find": false, "ls": false,
            "ask_user": true, "handoff_to_implement": true,
            "common_missive": true
        }"#;
        let tools: ToolSwitches = serde_json::from_str(legacy).expect("legacy config loads");
        assert!(!tools.codemode, "缺字段 = 关闭");
        assert!(tools.read && tools.bash && tools.common_missive);
        assert!(
            tools.extension_tool_names().is_empty(),
            "旧配置不带 codemode，扩展工具列表为空"
        );
    }

    /// change add-codemode-tool-switch 1.2（D3 排序）：内置 → 扩展 → 注入。
    #[test]
    fn allowlist_orders_builtin_then_extension_then_injected() {
        let tools = ToolSwitches {
            read: true,
            bash: true,
            codemode: true,
            ask_user: true,
            ..ToolSwitches::default()
        };
        assert_eq!(
            tools.allowlist(),
            vec!["read", "bash", "codemode", "ask_user"]
        );
        assert_eq!(
            tools.builtin_tool_names(),
            vec!["read", "bash"],
            "builtin 分组不含 codemode"
        );
        assert_eq!(tools.extension_tool_names(), vec!["codemode"]);
        assert_eq!(tools.injected_tool_names(), vec!["ask_user"]);
    }

    /// change add-common-missive 3.1：旧配置（无 `common_missive` 字段）
    /// 加载为关闭，不报错。
    #[test]
    fn legacy_tool_switches_load_common_missive_off() {
        let legacy = r#"{
            "read": true, "bash": false, "powershell": false, "edit": false,
            "write": false, "grep": false, "find": false, "ls": false,
            "ask_user": true, "handoff_to_implement": true
        }"#;
        let tools: ToolSwitches = serde_json::from_str(legacy).expect("legacy config loads");
        assert!(!tools.common_missive, "缺字段 = 关闭");
        assert!(tools.ask_user && tools.handoff_to_implement);
        assert!(
            tools.injected_tool_names() == vec!["ask_user", "handoff_to_implement"],
            "旧配置不带 common_missive"
        );
    }

    #[test]
    fn template_kind_is_label_only_round_trip() {
        let mut t = default_template();
        t.id = TemplateId(3);
        t.name = "explorer".into();
        t.kind = TemplateKind::Explorer;
        let text = serde_json::to_string(&t).expect("serialize");
        let back: AgentTemplate = serde_json::from_str(&text).expect("deserialize");
        assert_eq!(back, t);
        assert_eq!(back.system_prompt, "");
        assert_eq!(back.tools, default_template().tools);
    }
}

// ---------- 会话 IO 端口（三方类型收窄后的 core 词汇） ----------

/// 三原子位活性观察快照（徽章换源）：服务据此推导三态，不从字节观测。
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Liveness {
    /// 进程存活（事件泵在跑 / embed 线程在跑）。
    pub process_alive: bool,
    /// 已见会话事件。
    pub saw_event: bool,
    /// 已关闭。
    pub closed: bool,
}

impl Liveness {
    /// 三态推导口径（starting/running/exited）：`closed || !process_alive`
    /// → `Exited`；`saw_event` → `Running`；否则 `Starting`。
    pub fn derive(&self) -> SessionStatus {
        if self.closed || !self.process_alive {
            SessionStatus::Exited
        } else if self.saw_event {
            SessionStatus::Running
        } else {
            SessionStatus::Starting
        }
    }
}

/// 优雅退出回执（pi-shell-rs `QuitOutcome` 的 core 词汇镜像；适配器映射）。
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum QuitOutcome {
    /// 自行退出（已回收）。
    ExitedGracefully,
    /// 超时未退，已按 force 兜底强杀并回收。
    KilledAfterTimeout,
    /// 退出信号已发但未等待、未强杀、退出未确认。
    Signaled,
    /// 调用时已无进程可退。
    AlreadyExited,
}

/// attach 三件的 core 面：三方类型收窄为**不透明句柄**（宿主/agent 侧按
/// 已知具体类型 downcast，`probe` 为 `get_state` 原始返回）。
#[derive(Clone)]
pub struct SessionAttach {
    pub rpc_actor: Arc<dyn Any + Send + Sync>,
    pub commander: Arc<dyn Any + Send + Sync>,
    pub probe: serde_json::Value,
}

impl std::fmt::Debug for SessionAttach {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SessionAttach")
            .field("rpc_actor", &"<opaque>")
            .field("commander", &"<opaque>")
            .field("probe", &self.probe)
            .finish()
    }
}

/// 一次会话的启动参数（工厂入参）。
#[derive(Debug, Clone, PartialEq)]
pub struct LaunchOpts {
    /// 会话工作目录（project root 或 worktree 路径）。
    pub root: PathBuf,
    /// 模板解析出的启动配方（consumed at spawn）。
    pub recipe: LaunchRecipe,
    /// 会话归属位置（创建时确定，随会话生命周期保存；`working_dir` 与
    /// `root` 同值）。
    pub location: SessionLocation,
    /// 会话身份（change add-mcp-subsystem D8：MCP 调用闸门凭据）。
    pub session_id: SessionId,
}

/// 服务持有的会话 IO 面（端口 trait；`Send + Sync`）。
pub trait SessionIoPort: Send + Sync + 'static {
    /// 三原子位活性观察口（三态徽章唯一状态源）。纯读。
    fn liveness(&self) -> Liveness;

    /// 关闭（终止 embed 线程 + 杀子进程；幂等）。
    fn shutdown(&mut self);

    /// 请求退出：`force = true` ≡ shutdown；默认实现不区分 force，直接
    /// 强杀并回 `KilledAfterTimeout`；生产后端覆写真优雅链。
    fn quit(&mut self, force: bool, timeout: Duration) -> QuitOutcome {
        let _ = (force, timeout);
        self.shutdown();
        QuitOutcome::KilledAfterTimeout
    }

    /// agent 是否 idle：`Some(true)` = idle、`Some(false)` = 忙、`None` =
    /// 不可答（默认 `None`，关闭链按保守处理）。
    fn idle(&self) -> Option<bool> {
        None
    }

    /// 忙闲读口（纯读）；默认 `false`。
    fn busy(&self) -> bool {
        false
    }

    /// attach 三件：`None` = 不可 attach（测试桩/未接 rpc 的会话）。
    fn attach_handles(&self) -> Option<SessionAttach> {
        None
    }

    /// 测试检视口。
    fn as_any(&self) -> &dyn Any;
}

/// 会话工厂（端口别名；生产 = RpcSession spawn，测试 = 桩）。
pub type SessionFactoryPort =
    Arc<dyn Fn(String, LaunchOpts) -> Result<Box<dyn SessionIoPort>, String> + Send + Sync>;

/// 会话生命周期端口（原 workspace `ClosePort`：workspace VM 清场时
/// 经此关闭会话；实现方 = sessions 域）。
pub trait SessionLifecyclePort: Send + Sync + 'static {
    fn close_session(&self, id: crate::vocab::SessionId);
}

// ---------- 控制回执与状态词汇 ----------

/// 切换 active 成功回执。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SelectOk;
/// 关闭会话成功回执。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CloseOk;
/// 退出会话进程（留行）成功回执。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct QuitOk;
/// 创建会话成功回执（新会话 id）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CreateOk(pub SessionId);

/// 控制失败载荷（notice 点名失败操作文案来源）。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ControlErr(pub String);

impl std::fmt::Display for ControlErr {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

/// 控制回执：`Result<Ok, ControlErr>`。
pub type ControlResult<T> = Result<T, ControlErr>;

/// 控制操作类别。
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum CtrlOp {
    Select,
    Create,
    Close,
    /// 退出进程留行（成功回执不含 Select → 不触发切台）。
    Quit,
    Attach,
}

// ---------- 模板词汇（视图/草稿/快照） ----------

/// 模板只读视图（Default 带 `read_only = true`）。
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct TemplateView {
    pub id: TemplateId,
    pub name: String,
    pub kind: TemplateKind,
    pub system_prompt: String,
    pub tools: ToolSwitches,
    pub trusted: bool,
    pub read_only: bool,
}

impl TemplateView {
    pub fn from_template(t: &AgentTemplate, read_only: bool) -> Self {
        Self {
            id: t.id,
            name: t.name.clone(),
            kind: t.kind,
            system_prompt: t.system_prompt.clone(),
            tools: t.tools,
            trusted: t.trusted,
            read_only,
        }
    }
}

/// 模板列表快照（Default 居首，自定义按存储序）。
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct TemplatesSnapshot {
    pub templates: Arc<[TemplateView]>,
}

impl Default for TemplatesSnapshot {
    fn default() -> Self {
        Self {
            templates: Arc::from(vec![TemplateView::from_template(&default_template(), true)]),
        }
    }
}

/// 模板保存请求（`id = None` 创建，`Some` 更新并保留 id）。
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct TemplateDraft {
    pub id: Option<TemplateId>,
    pub name: String,
    pub kind: TemplateKind,
    pub system_prompt: String,
    pub tools: ToolSwitches,
    pub trusted: bool,
}

impl TemplateDraft {
    pub fn new(
        name: impl Into<String>,
        kind: TemplateKind,
        system_prompt: impl Into<String>,
        tools: ToolSwitches,
        trusted: bool,
    ) -> Self {
        Self {
            id: None,
            name: name.into(),
            kind,
            system_prompt: system_prompt.into(),
            tools,
            trusted,
        }
    }

    pub fn with_id(mut self, id: Option<TemplateId>) -> Self {
        self.id = id;
        self
    }
}

// ---------- 会话查询 ----------

/// 会话查询过滤：project 节点 id + idle 位。
#[derive(Debug, Clone, PartialEq, Eq, Default, serde::Serialize, serde::Deserialize)]
pub struct AgentFilter {
    pub project: Option<String>,
    pub idle: Option<bool>,
}

/// 查询载荷：复合标识 + 展示名 + 归属 project 节点 id。
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct AgentInfo {
    pub id: String,
    pub name: String,
    /// 会话记录的归属 project 节点 id（`project://<root>`）。
    pub project: Option<String>,
}

/// agent 侧统一消息臂（dialog 回执 + 发起入口）。
pub enum AgentMsg {
    /// dialog 回执。
    DialogFb(super::dialog::Feedback),
    /// 发起「关闭会话」确认框。
    BeginCloseConfirm(SessionId),
    /// 发起「重命名会话」输入框。
    BeginRename(SessionId),
    /// 发起模板选择框。
    BeginCreate(SessionLocation),
}

// ---------- 效果 / 端口 trait ----------

/// agent 域效果（VM → 宿主）。
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub enum Effect {
    /// 失败提示（(路由键, 文案)）→ notice 红条。
    Notice(Option<String>, String),
}

/// 服务 → VM 的推口（命名 trait，取代 `SessionsPush`/`TemplatesPush` 闭包）。
pub trait AgentEvents: Send + Sync + 'static {
    fn on_sessions(&self, view: SessionView);
    fn on_templates(&self, snapshot: TemplatesSnapshot);
}

/// 闭包 → 命名端口适配（内部/测试转换用）。
pub struct FnAgentEvents {
    on_sessions_fn: Option<Box<dyn Fn(SessionView) + Send + Sync>>,
    on_templates_fn: Option<Box<dyn Fn(TemplatesSnapshot) + Send + Sync>>,
}

impl FnAgentEvents {
    pub fn sessions(f: impl Fn(SessionView) + Send + Sync + 'static) -> Arc<dyn AgentEvents> {
        Arc::new(Self {
            on_sessions_fn: Some(Box::new(f)),
            on_templates_fn: None,
        })
    }
    pub fn templates(
        f: impl Fn(TemplatesSnapshot) + Send + Sync + 'static,
    ) -> Arc<dyn AgentEvents> {
        Arc::new(Self {
            on_sessions_fn: None,
            on_templates_fn: Some(Box::new(f)),
        })
    }
}

impl AgentEvents for FnAgentEvents {
    fn on_sessions(&self, view: SessionView) {
        if let Some(f) = &self.on_sessions_fn {
            f(view);
        }
    }
    fn on_templates(&self, snapshot: TemplatesSnapshot) {
        if let Some(f) = &self.on_templates_fn {
            f(snapshot);
        }
    }
}

/// Agent 服务端口（请求-响应，`PortFuture`）。
pub trait AgentServicePort: Send + Sync + Any + 'static {
    fn select(&self, id: SessionId) -> PortFuture<ControlResult<SelectOk>>;
    fn create(
        &self,
        root: PathBuf,
        template_id: TemplateId,
        location: SessionLocation,
    ) -> PortFuture<ControlResult<CreateOk>>;
    fn bind_workspace(&self, dir: PathBuf) -> PortFuture<ControlResult<()>>;
    fn query_templates(&self) -> PortFuture<ControlResult<TemplatesSnapshot>>;
    fn save_template(&self, draft: TemplateDraft) -> PortFuture<ControlResult<TemplateView>>;
    fn delete_template(&self, id: TemplateId) -> PortFuture<ControlResult<()>>;
    fn close(&self, id: SessionId) -> PortFuture<ControlResult<CloseOk>>;
    fn quit(&self, id: SessionId) -> PortFuture<ControlResult<QuitOk>>;
    fn is_idle(&self, id: SessionId) -> PortFuture<Option<bool>>;
    fn query_agents(&self, filter: AgentFilter) -> PortFuture<Vec<AgentInfo>>;
}

/// Sessions VM 端口（tell 命令 + 版本/效果取件）。
pub trait SessionsVm: Send + Sync + Any + 'static {
    fn version(&self) -> u64;
    /// 当前会话投影（`None` = 首推未达）；missive/宿主读口。
    fn sessions_view(&self) -> Option<std::sync::Arc<crate::vocab::SessionView>>;
    /// 当前模板列表镜像（`None` = 首推未达）；Agent Templates 面板读口。
    fn templates_snapshot(&self) -> Option<TemplatesSnapshot>;
    /// 订阅会话投影推送（注册即推当前快照；命名 trait 端口）。
    fn watch(&self, subscriber: std::sync::Arc<dyn AgentEvents>) -> bool;
    fn take_effects(&self) -> Vec<Effect>;
    fn select(&self, id: SessionId) -> bool;
    fn begin_create(&self, location: SessionLocation) -> bool;
    fn bind_workspace(&self, dir: PathBuf) -> bool;
    fn save_template(&self, draft: TemplateDraft) -> bool;
    fn delete_template(&self, id: TemplateId) -> bool;
    fn close(&self, id: SessionId) -> bool;
    fn close_silent(&self, id: SessionId) -> bool;
    fn quit(&self, id: SessionId) -> bool;
    fn rename_prompt(&self, id: SessionId) -> bool;
    fn ask_idle(&self, id: SessionId) -> bool;
    fn finish_mount(&self, id: SessionId) -> bool;
    fn wants_submit(&self) -> Vec<SessionId>;
    fn take_successes(&self) -> Vec<CtrlOp>;
    fn take_idle_for_close(&self) -> Option<(SessionId, Option<bool>)>;
    fn take_pending_select(&self) -> Option<SessionId>;
}
