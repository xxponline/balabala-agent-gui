//! `AgentService`：进程内会话服务的 **kameo actor**（change
//! agent-sessions-kameo-migration D1/D3/D4/D5）。
//!
//! ## actor 通路形态（workspace/asset 模板）
//! - 写只在自身信箱顺序执行流（单写者，无锁）；
//! - 入站 = typed 消息（[`Select`]/[`Create`]/[`Close`]/[`Attach`] ask；
//!   [`Watch`]/[`StatusTick`] tell）；
//! - 出站 = ask 回执（handler 返回 `ControlResult<_>`，嵌入式回执 ——
//!   corr 台账蒸发，D3）+ 投影经 [`PushCore`] 推口（arc-swap 快照 +
//!   注册即推冷启动，D5 出口）；
//! - 有界信箱 try-send fail-fast；状态轮询 25ms **typed 自投**（D4：
//!   自寻址信封 → 自消息，节奏常量与"变化才推"语义原样）。
//!
//! ## 监督分工（D11，workspace 同款）
//! [`agent_subsystem_factory`] 产出生命周期适配壳：裸 spawn（无 supervision
//! 链 ⇒ 无自动 restart）；handler panic 被 kameo 收敛为 `Panicked` → 适配壳
//! 在 driver 任务内重放 panic → 既有 monitor JoinErr 上报 supervisor。

use crate::contract::{
    AgentFilter, AgentInfo, AgentMsg, Attach, AttachOk, BindWorkspace, Close, CloseOk, ControlErr,
    ControlResult, Create, CreateOk, DeleteTemplate, IsIdle, QueryAgents, QueryTemplates, Quit,
    QuitOk, SaveTemplate, Select, SelectOk, SessionId, SessionInfo, SessionLocation, SessionStatus,
    SessionView, StatusTick, TemplateDraft, TemplateId, TemplateView, TemplatesSnapshot, Watch,
    WatchTemplates,
};
use crate::template::{AgentTemplate, default_template};
// change add-dialog-module task 4.2: dialog 模块首个使用方 —— 内嵌
// `DialogClient<DlgKey>` (design D2 形态 1: 回执 tell 回本 actor mailbox)。
use crate::session::{LaunchOpts, QUIT_TIMEOUT, SessionFactory, SessionHandle, SessionIo};
use app_core::contract::dialog::{
    Answer, DialogClient, DialogId, DialogOption, DialogReplySink, DialogSpec, DialogVm, Feedback,
    FnReplySink, InputDecision, NOTICE_TIMEOUT,
};
use app_core::contract::mcp::McpServicePort;
use app_core::contract::workspace::WorkspaceSkillsPort;
use app_core::kameo::actor::{Actor, ActorRef, PreparedActor};
use app_core::kameo::error::{ActorStopReason, Infallible, SendError};
use app_core::kameo::mailbox;
use app_core::kameo::message::{Context, Message};
use app_core::vocab::{composite_id, display_label};
use arc_swap::ArcSwap;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

/// 状态轮询拍距。**25ms** (三次回改, 长文滚动验收驱动): 补采窗 (48ms)
/// 关闭后的遗留帧原本要等 50ms 主 tick — 单次刻意滚动 (滚一下停一下)
/// 恰好落这档, 实测滚动 52-77ms 里最多 50ms 是在等相位; 减半到 25ms。
/// 成本: 每秒 40 次 µs 级空轮询 <0.1% CPU。
const STATUS_INTERVAL_MS: u64 = 25;

/// actor 信箱容量（design D4：容量即失败边界 —— 满即 fail-fast, 不背压）。
pub const SERVICE_MAILBOX_BOUND: usize = 64;

/// 「关闭会话」确认框超时（task 4.2 示例落点：开框起钟, design D4）。
const CLOSE_CONFIRM_TIMEOUT: Duration = Duration::from_secs(30);

/// 「重命名会话」输入框超时（change `add-agent-rename`；口径同关闭确认）。
const RENAME_TIMEOUT: Duration = Duration::from_secs(30);

/// 模板选择框超时（change `add-agent-templates` D4：口径同确认框；测试
/// 构建缩短以便覆盖超时路径）。
#[cfg(not(test))]
const CREATE_PICKER_TIMEOUT: Duration = Duration::from_secs(30);
#[cfg(test)]
const CREATE_PICKER_TIMEOUT: Duration = Duration::from_millis(50);

/// dialog 业务键（change add-dialog-module design D10：**永不出本 crate**
/// —— dialog crate 只认 `DialogId` 与 `DialogSpec`）。
#[derive(Clone, PartialEq, Eq, Hash, Debug)]
pub enum DlgKey {
    /// 关闭会话确认框（`SessionId` 点名目标会话）。
    Close(SessionId),
    /// 重命名会话输入框（change `add-agent-rename` D3）。
    Rename(SessionId),
    /// 创建会话的模板选择框（change `add-agent-templates` D4：单槽，新激活
    /// 覆盖在途选择框）。
    Create,
}

/// 进程级丢帧累计 (task 3.1, design D8 通路 1): 出口满被拒的帧数。
/// 服务实例在 manager 内部构造, GUI 够不着实例 —— 计数挂进程全局,
/// 经 [`dropped_frames`] 只读暴露 (debug section 消费)。
static DROPPED_FRAMES: AtomicU64 = AtomicU64::new(0);

/// 读取进程级丢帧累计 (只读, 不重置)。
pub fn dropped_frames() -> u64 {
    DROPPED_FRAMES.load(Ordering::Relaxed)
}

/// 一次状态 tick 的产出：状态是否变化。
pub(crate) struct TickOutcome {
    /// 测试观测（生产 handler 忽略返回值 — 轮询只在状态变化时推投影）。
    #[allow(dead_code)]
    pub changed: bool,
}

// ---------- 投影出口（change agent-sessions-kameo-migration D5）----------

/// 投影推口：arc-swap 快照 + 推口表。
///
/// - **快照**：`SessionView` 全量 arc-swap 原子换（读者无锁）；
/// - **推口**：closure 表 —— shell 装配期注册（中立，不点名任何 VM 类型，
///   P1：各 VM 各自订源、不经第三方 VM 转手）；
/// - **注册即推当前快照**（冷启动零回程，旧 watch 首推语义逐字）。
pub struct PushCore {
    view: ArcSwap<SessionView>,
    sinks: Mutex<Vec<Arc<dyn crate::contract::AgentEvents>>>,
}

impl PushCore {
    fn new(view: SessionView) -> Self {
        Self {
            view: ArcSwap::from_pointee(view),
            sinks: Mutex::new(Vec::new()),
        }
    }

    /// 推送 = 换快照 + 逐口投递（全量快照，事件自带数据，D10 零回程）。
    fn publish(&self, view: SessionView) {
        self.view.store(Arc::new(view.clone()));
        let sinks = self.sinks.lock().expect("agent push sinks poisoned");
        for sink in sinks.iter() {
            sink.on_sessions(view.clone());
        }
    }

    /// 注册推口并推**当前现算快照**（锁内先登记再推 —— 与并发 publish
    /// 顺序化，不丢更新）。冷启动语义 = 旧 `watch` 首推全量快照（现算，
    /// 非缓存帧 —— 注册前未推过的插入也如实入首帧）。
    pub fn attach(&self, deliver: Arc<dyn crate::contract::AgentEvents>, current: SessionView) {
        let mut sinks = self.sinks.lock().expect("agent push sinks poisoned");
        sinks.push(Arc::clone(&deliver));
        self.view.store(Arc::new(current.clone()));
        deliver.on_sessions(current);
    }

    /// 当前快照（测试/诊断读面）。
    pub fn snapshot(&self) -> Arc<SessionView> {
        self.view.load_full()
    }
}

// ---------- 模板列表推口（change add-agent-templates D6） ----------

/// 模板列表推口：arc-swap 快照 + 推口表；注册即推当前快照。
pub struct TemplatePushCore {
    snapshot: ArcSwap<TemplatesSnapshot>,
    sinks: Mutex<Vec<Arc<dyn crate::contract::AgentEvents>>>,
}

impl TemplatePushCore {
    fn new(snapshot: TemplatesSnapshot) -> Self {
        Self {
            snapshot: ArcSwap::from_pointee(snapshot),
            sinks: Mutex::new(Vec::new()),
        }
    }

    fn publish(&self, snapshot: TemplatesSnapshot) {
        self.snapshot.store(Arc::new(snapshot.clone()));
        let sinks = self.sinks.lock().expect("template push sinks poisoned");
        for sink in sinks.iter() {
            sink.on_templates(snapshot.clone());
        }
    }

    pub fn attach(
        &self,
        deliver: Arc<dyn crate::contract::AgentEvents>,
        current: TemplatesSnapshot,
    ) {
        let mut sinks = self.sinks.lock().expect("template push sinks poisoned");
        sinks.push(Arc::clone(&deliver));
        self.snapshot.store(Arc::new(current.clone()));
        deliver.on_templates(current);
    }

    pub fn snapshot(&self) -> Arc<TemplatesSnapshot> {
        self.snapshot.load_full()
    }
}

// ---------- actor ----------

/// 服务实例状态（信箱顺序执行流 = 唯一写者）。
pub struct AgentService {
    factory: SessionFactory,
    /// 注册表（信箱顺序访问；规模 = 会话数，线性足够）。
    sessions: Vec<SessionHandle>,
    next_id: u64,
    /// active 归服务唯一权威（design D4）。
    active: Option<SessionId>,
    /// per-project `pi-N` 名额计数（spec: N 每项目从 1 起、**永不复用**——
    /// 计数存服务侧，关闭不回退；创建失败也已消耗，与原 claim-then-spawn 一致）。
    counters: HashMap<PathBuf, u64>,
    /// attach 配对表（task 2.3, design D4）：表内存 Weak、强引用在 GUI
    /// 映射表（S2 RAII）；陈旧判定 attach 时惰性 upgrade（S1）。
    attachments: crate::pairing::PairingTable,
    /// 投影出口（D5）。
    push: Arc<PushCore>,
    /// dialog 脚手架（change add-dialog-module task 4.2）：`None` = 直构
    /// 测试面（无 dialog 装配）；actor 面在 `on_start` 用注入的
    /// `ActorRef<DialogVM>` + 自身 `me` 铸回执口。
    dialog: Option<DialogClient<DlgKey>>,
    /// dialog 域句柄（change `add-agent-templates` D4：服务自发的失败
    /// notice 直投 Notice 框；测试直构面为 None）。
    dialog_vm: Option<Arc<dyn DialogVm>>,
    /// 模板存储绑定的工作区目录（change `add-agent-templates` D2）。
    workspace: Option<PathBuf>,
    /// 自定义模板（Default 永不入列，按存储序）。
    custom_templates: Vec<AgentTemplate>,
    /// 模板列表推口。
    template_push: Arc<TemplatePushCore>,
    /// 在途创建选择框的会话归属位置（单槽；D4）。
    pending_create_location: Option<SessionLocation>,
    /// 工作区级 skill 目录来源（change add-workspace-skills-injection D3）：
    /// `None` = 直构测试面（按"无 skill"处理）。
    skills: Option<Arc<dyn WorkspaceSkillsPort>>,
    /// MCP 服务端口（change add-mcp-subsystem D8）：`None` = 直构测试面。
    mcp: Option<Arc<dyn McpServicePort>>,
}

impl AgentService {
    /// 以给定会话工厂构造（actor `on_start` 与测试直构共用；不带 ctx）。
    pub fn with_session_factory(factory: SessionFactory) -> Self {
        Self {
            factory,
            sessions: Vec::new(),
            next_id: 0,
            active: None,
            counters: HashMap::new(),
            attachments: crate::pairing::PairingTable::new(),
            push: Arc::new(PushCore::new(empty_view())),
            dialog: None,
            dialog_vm: None,
            workspace: None,
            custom_templates: Vec::new(),
            template_push: Arc::new(TemplatePushCore::new(TemplatesSnapshot::default())),
            pending_create_location: None,
            skills: None,
            mcp: None,
        }
    }

    /// 模板列表推口（测试注册记录器 / 诊断读面）。
    pub fn template_push(&self) -> Arc<TemplatePushCore> {
        Arc::clone(&self.template_push)
    }

    /// 投影出口（测试注册记录器 / 诊断快照读面）。
    pub fn push(&self) -> Arc<PushCore> {
        Arc::clone(&self.push)
    }

    // ---------- 注册表 ----------

    /// 登记新会话（`create` 的底层；测试直插用 —— 仅知工作目录时回落
    /// 最小归属 `SessionLocation::from_working_dir(root)`）。
    #[cfg_attr(not(test), allow(dead_code))]
    fn insert_session(&mut self, name: String, root: PathBuf, io: Box<dyn SessionIo>) -> SessionId {
        let location = SessionLocation::from_working_dir(root);
        self.insert_session_at(name, location, io)
    }

    /// 登记带完整归属位置的新会话（change `iterate-handoff-forward-dialog` D1）。
    fn insert_session_at(
        &mut self,
        name: String,
        location: SessionLocation,
        io: Box<dyn SessionIo>,
    ) -> SessionId {
        self.next_id += 1;
        let id = SessionId(self.next_id);
        // 状态唯一来源 = liveness (design D6): 新会话按三原子位推导
        // (正常 spawn 后 = Starting；探活前已死则直接 Exited)。
        // 活动位同拍取自探活种子（design D2：insert 即真值，不等首拍）。
        let status = io.liveness().derive();
        let busy = io.busy();
        self.sessions.push(SessionHandle {
            id,
            name,
            display_name: None,
            location,
            status,
            busy,
            io,
        });
        id
    }

    /// 指定会话的状态（测试/投影断言）。
    pub fn session_status(&self, id: SessionId) -> Option<SessionStatus> {
        self.sessions.iter().find(|h| h.id == id).map(|h| h.status)
    }

    /// 当前 active（D4 唯一权威）。
    pub fn active(&self) -> Option<SessionId> {
        self.active
    }

    /// 全量快照（推口载荷 / 测试断言）。
    pub fn session_view(&self) -> SessionView {
        SessionView {
            sessions: self
                .sessions
                .iter()
                .map(|h| SessionInfo {
                    id: h.id,
                    name: h.name.clone(),
                    display_name: h.display_name.clone(),
                    location: h.location.clone(),
                    status: h.status,
                    // 两轴：生命周期 × 活动位（design D1/D2）。
                    busy: h.busy,
                })
                .collect::<Vec<_>>()
                .into(),
            active: self.active,
        }
    }

    // ---------- 三态状态观测 ----------

    /// 一次状态 tick：各会话读 `liveness().derive()`（task 2.6, design D6
    /// 徽章换源）——`Starting` 未见事件 → `Running` 已见事件 → `Exited`
    /// 已关闭或进程终止；变化即推投影。embed group4：字节/帧通路已删，
    /// 本 tick 纯状态。
    ///
    /// 活动位同拍（change `activity-badge-and-quit-intent` design D2）：
    /// `busy` 与三态**任一**变化即推——徽章黄/绿翻转走同一条发布链，
    /// 稳态零重复推。
    pub(crate) fn tick(&mut self) -> TickOutcome {
        let mut changed = false;
        for h in &mut self.sessions {
            let new_status = h.io.liveness().derive();
            let new_busy = h.io.busy();
            if new_status != h.status || new_busy != h.busy {
                h.status = new_status;
                h.busy = new_busy;
                changed = true;
            }
        }
        // 状态变化 → 推投影 (task 2.5)
        if changed {
            self.publish();
        }
        TickOutcome { changed }
    }

    /// 推全量快照（注册表/状态/active 任何变化的唯一出口）。
    fn publish(&self) {
        let view = self.session_view();
        self.push.publish(view);
    }

    // ---------- 模板存储（change add-agent-templates D2/D3） ----------

    /// 模板只读视图列表：Default（read_only）居首，自定义按存储序。
    fn template_views(&self) -> Vec<TemplateView> {
        let mut out = vec![TemplateView::from_template(&default_template(), true)];
        out.extend(
            self.custom_templates
                .iter()
                .map(|t| TemplateView::from_template(t, false)),
        );
        out
    }

    /// 当前模板快照（QueryTemplates / 推口载荷）。
    pub fn templates_snapshot(&self) -> TemplatesSnapshot {
        TemplatesSnapshot {
            templates: self.template_views().into(),
        }
    }

    fn publish_templates(&self) {
        self.template_push.publish(self.templates_snapshot());
    }

    /// 解析模板 id → 模板（Default 恒在，自定义未命中 = None）。
    fn resolve_template(&self, id: TemplateId) -> Option<AgentTemplate> {
        if id.is_default() {
            return Some(default_template());
        }
        self.custom_templates.iter().find(|t| t.id == id).cloned()
    }

    /// 绑定工作区：替换自定义模板列表并推快照（坏/缺失/未知版本/语义非法
    /// 一律回落 Default-only，记录日志不阻断打开）。
    pub fn core_bind_workspace(&mut self, dir: PathBuf) -> ControlResult<()> {
        let path = app_core::config::path(&dir, "agent");
        let loaded: Vec<AgentTemplate> = if !path.exists() {
            Vec::new()
        } else {
            match app_core::config::load::<Vec<AgentTemplate>>(&path) {
                Some(list) => {
                    if validate_loaded_templates(&list) {
                        list
                    } else {
                        app_core::log::warn!(
                            "agent templates: 忽略语义非法的模板配置 {}（回落 Default-only）",
                            path.display()
                        );
                        Vec::new()
                    }
                }
                None => {
                    app_core::log::warn!(
                        "agent templates: 无法解析模板配置 {}（缺失/损坏/未知版本，回落 Default-only）",
                        path.display()
                    );
                    Vec::new()
                }
            }
        };
        self.workspace = Some(dir);
        self.custom_templates = loaded;
        self.publish_templates();
        Ok(())
    }

    /// 持久化自定义模板（Default 永不写入）。未绑定工作区 → Err。
    fn persist_templates(&self) -> Result<(), String> {
        let Some(dir) = &self.workspace else {
            return Err("no workspace bound".to_string());
        };
        let path = app_core::config::path(dir, "agent");
        app_core::config::save(&path, &self.custom_templates)
    }

    /// 模板保存（创建 / 更新）：服务端校验（trim 后非空、唯一、不可叫
    /// Default、不可改删 Default）；写失败保留内存变更并回 Err（notice 由
    /// 调用侧点名）。
    pub fn core_save_template(&mut self, draft: TemplateDraft) -> ControlResult<TemplateView> {
        if self.workspace.is_none() {
            return Err(ControlErr("no workspace bound".to_string()));
        }
        let name = draft.name.trim().to_string();
        if name.is_empty() {
            return Err(ControlErr("template name must not be empty".to_string()));
        }
        if name == "Default" {
            return Err(ControlErr(
                "template name 'Default' is reserved".to_string(),
            ));
        }
        let updating_idx = match draft.id {
            Some(id) if id.is_default() => {
                return Err(ControlErr("Default template is read-only".to_string()));
            }
            Some(id) => Some(
                self.custom_templates
                    .iter()
                    .position(|t| t.id == id)
                    .ok_or_else(|| ControlErr(format!("no such template: {id}")))?,
            ),
            None => None,
        };
        if self
            .custom_templates
            .iter()
            .enumerate()
            .any(|(i, t)| Some(i) != updating_idx && t.name.trim() == name)
        {
            return Err(ControlErr(format!("duplicate template name: {name}")));
        }
        let template = match updating_idx {
            Some(idx) => {
                let id = self.custom_templates[idx].id;
                let updated = AgentTemplate {
                    id,
                    name,
                    kind: draft.kind,
                    system_prompt: draft.system_prompt,
                    tools: draft.tools,
                    trusted: draft.trusted,
                };
                self.custom_templates[idx] = updated.clone();
                updated
            }
            None => {
                let next_id = self
                    .custom_templates
                    .iter()
                    .map(|t| t.id.0)
                    .max()
                    .unwrap_or(0)
                    + 1;
                let created = AgentTemplate {
                    id: TemplateId(next_id),
                    name,
                    kind: draft.kind,
                    system_prompt: draft.system_prompt,
                    tools: draft.tools,
                    trusted: draft.trusted,
                };
                self.custom_templates.push(created.clone());
                created
            }
        };
        // 内存变更先行：写失败也必须保留内存并推快照（spec: Write failure
        // keeps memory and reports）。
        self.publish_templates();
        let view = TemplateView::from_template(&template, false);
        match self.persist_templates() {
            Ok(()) => Ok(view),
            Err(e) => {
                app_core::log::warn!("agent templates: 写入 .balabala.agent.json 失败: {e}");
                Err(ControlErr(format!(
                    "write .balabala.agent.json failed: {e}"
                )))
            }
        }
    }

    /// 模板删除：仅影响后续会话创建，运行中会话不受影响。
    pub fn core_delete_template(&mut self, id: TemplateId) -> ControlResult<()> {
        if self.workspace.is_none() {
            return Err(ControlErr("no workspace bound".to_string()));
        }
        if id.is_default() {
            return Err(ControlErr("Default template is read-only".to_string()));
        }
        let Some(idx) = self.custom_templates.iter().position(|t| t.id == id) else {
            return Err(ControlErr(format!("no such template: {id}")));
        };
        self.custom_templates.remove(idx);
        self.publish_templates();
        match self.persist_templates() {
            Ok(()) => Ok(()),
            Err(e) => {
                app_core::log::warn!("agent templates: 写入 .balabala.agent.json 失败: {e}");
                Err(ControlErr(format!(
                    "write .balabala.agent.json failed: {e}"
                )))
            }
        }
    }

    // ---------- 控制核心（同步；typed handler 与测试共用同一份判决） ----------

    /// `select`：id 存在 → active 归属（D4 唯一权威）；未知 id → Err。
    fn core_select(&mut self, id: SessionId) -> ControlResult<SelectOk> {
        if self.sessions.iter().any(|h| h.id == id) {
            let changed = self.active != Some(id);
            self.active = Some(id);
            if changed {
                self.publish(); // active 变化 → 投影 (task 2.5)
            }
            Ok(SelectOk)
        } else {
            Err(ControlErr(format!("no such session: {}", id.0)))
        }
    }

    /// 向 workspace 域取工作区级 skill 目录（change add-workspace-skills-injection
    /// D3/D7）：每次建会话现查；端口缺位（直构测试面）或失败 → 空列表，
    /// 不阻断建会话。
    async fn resolve_skill_dirs(&self) -> Vec<PathBuf> {
        let Some(port) = self.skills.clone() else {
            return Vec::new();
        };
        port.skill_dirs().await
    }

    /// `create`：名额计数 → 工厂产会话 → 登记 + 置 active；工厂 Err →
    /// 无新行、无投影、Err 回执（spec delta 场景 3）。`trust` 只下行到工厂
    /// （change `agent-launch-trust-menu` D5：不记入会话行）。
    /// 2.3：经 workspace 端口取工作区级 skill 目录
    /// （change add-workspace-skills-injection D3）：结果写进配方，
    /// `launch_tail` 展开为 `--skill <dir>`。
    /// 向 MCP 端口 attach 会话（change add-mcp-subsystem D8）：登记模板 +
    /// 默认租约 + 返回反向勾选服务器的工具名（端口缺位/失败 → 空）。
    async fn resolve_mcp_tools(
        &self,
        id: SessionId,
        template_id: TemplateId,
    ) -> Vec<app_core::contract::mcp::McpToolDef> {
        let Some(port) = self.mcp.clone() else {
            return Vec::new();
        };
        port.attach_session(id, template_id.0).await
    }

    fn alloc_id(&mut self) -> SessionId {
        self.next_id += 1;
        SessionId(self.next_id)
    }

    fn insert_session_with_id(
        &mut self,
        id: SessionId,
        name: String,
        location: SessionLocation,
        io: Box<dyn SessionIo>,
    ) {
        let status = io.liveness().derive();
        let busy = io.busy();
        self.sessions.push(SessionHandle {
            id,
            name,
            display_name: None,
            location,
            status,
            busy,
            io,
        });
    }

    /// 同步建会话（直构测试面；不查 MCP 端口 —— `mcp_tools` 为空）。
    #[cfg_attr(not(test), allow(dead_code))]
    fn core_create(
        &mut self,
        root: PathBuf,
        template_id: TemplateId,
        location: SessionLocation,
        skill_dirs: Vec<PathBuf>,
    ) -> ControlResult<CreateOk> {
        let Some(template) = self.resolve_template(template_id) else {
            return Err(ControlErr(format!(
                "template not found (maybe deleted): {template_id}"
            )));
        };
        let id = self.alloc_id();
        self.core_create_with_id(id, root, template, location, skill_dirs, Vec::new())
    }

    /// 异步建会话（生产路径）：先分配 id → attach MCP（默认租约 + 工具名）
    /// → 以同一 id 起会话。
    async fn core_create_async(
        &mut self,
        root: PathBuf,
        template_id: TemplateId,
        location: SessionLocation,
        skill_dirs: Vec<PathBuf>,
    ) -> ControlResult<CreateOk> {
        let Some(template) = self.resolve_template(template_id) else {
            return Err(ControlErr(format!(
                "template not found (maybe deleted): {template_id}"
            )));
        };
        let id = self.alloc_id();
        let mcp_defs = self.resolve_mcp_tools(id, template_id).await;
        self.core_create_with_id(id, root, template, location, skill_dirs, mcp_defs)
    }

    fn core_create_with_id(
        &mut self,
        id: SessionId,
        root: PathBuf,
        template: crate::contract::AgentTemplate,
        location: SessionLocation,
        skill_dirs: Vec<PathBuf>,
        mcp_defs: Vec<app_core::contract::mcp::McpToolDef>,
    ) -> ControlResult<CreateOk> {
        debug_assert_eq!(
            location.working_dir, root,
            "Create.location.working_dir 必须与 root 同值"
        );
        let n = self.counters.entry(root.clone()).or_insert(0);
        *n += 1;
        // 显示名 = `<project>/pi-N` (project name = root 末段 — spec:
        // Project session creation: 行显示 `foo/pi-1`)
        let proj = root
            .file_name()
            .map(|s| s.to_string_lossy().into_owned())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| "/".to_string());
        let name = format!("{proj}/pi-{n}");
        let mut recipe = template.recipe();
        recipe.skill_dirs = skill_dirs;
        recipe.mcp_tools = mcp_defs.iter().map(|t| t.name.clone()).collect();
        recipe.mcp_tool_defs = mcp_defs;
        match (self.factory)(
            name.clone(),
            LaunchOpts {
                root: root.clone(),
                recipe,
                location: location.clone(),
                session_id: id,
            },
        ) {
            Ok(io) => {
                self.insert_session_with_id(id, name, location, io);
                self.active = Some(id); // spec: 新建即 active
                self.publish(); // 注册表 + active 变化 (task 2.5)
                Ok(CreateOk(id))
            }
            Err(e) => Err(ControlErr(e)),
        }
    }

    /// `close`：配对表清理 + 关 io + 移除；关的是 active → 退位剩余最后
    /// 一个/无则 None（spec: Manual session close —— 立即杀 pi、清单行消
    /// 失、active 退位；task 2.7 链序不变：close → 配对表清理 →
    /// `io.shutdown()` 杀 pi → 投影推送 → GUI 按快照差量丢组件实体）。
    /// 未知/重复 id → 幂等 Err。
    /// 五环（change `graceful-session-close` design D4 重排）：
    /// 摘表 → 摘配对 → active 退位 → **publish（条目此刻消失）** →
    /// `io.quit(false, QUIT_TIMEOUT)` 有界优雅退出（超时自兜底强杀）。
    ///
    /// `publish` 必须**先于** quit：选项 A 承诺条目立即移除，不给"关闭中"
    /// 可见状态；组件无 `Drop`（design Context 第 2 条），先行 publish 不会
    /// 被 GUI 抢先杀 pi。代价是服务 actor 有界停摆（典型 ~100ms）。
    fn core_close(&mut self, id: SessionId) -> ControlResult<CloseOk> {
        let Some(idx) = self.sessions.iter().position(|h| h.id == id) else {
            return Err(ControlErr(format!("no such session: {}", id.0)));
        };
        let mut handle = self.sessions.remove(idx);
        // 配对表清理 (task 2.7 链第 2 环): 会话 id 消失即摘 sink 身份条目 —
        // 防陈旧条目积压 (GUI 侧强引用随快照差量脱落 = actor 自停, S2)。
        self.attachments.remove(id);
        // change add-mcp-subsystem D7: 关闭会话自动释放其全部 MCP 租约。
        if let Some(mcp) = &self.mcp {
            mcp.detach_session(id);
        }
        if self.active == Some(id) {
            self.active = self.sessions.last().map(|h| h.id);
        }
        self.publish(); // 注册表 (+ active退位) 变化 (task 2.5)
        // design D3/D4: 优雅退出 (abort → 清队 → 关 stdin → 等退出), 5s 兜底强杀
        let _ = handle.io.quit(false, QUIT_TIMEOUT);
        Ok(CloseOk)
    }

    /// 退出会话进程、**保留注册表行**（change `activity-badge-and-quit-intent`
    /// design D5 动词分野）：不动 registry / active / 配对表——退出经
    /// liveness 链在下一 tick 转 `exited`（红点留行，与 `/exit` 自退同
    /// 下游）。`io.quit(false, QUIT_TIMEOUT)` 优雅链与 `core_close` 同款
    /// 等待语义（超时自兜底强杀）；会话不在表 → `Err`。
    fn core_quit(&mut self, id: SessionId) -> ControlResult<QuitOk> {
        let Some(h) = self.sessions.iter_mut().find(|h| h.id == id) else {
            return Err(ControlErr(format!("no such session: {}", id.0)));
        };
        let _ = h.io.quit(false, QUIT_TIMEOUT);
        Ok(QuitOk)
    }

    /// idle 查询（change `graceful-session-close` design D5）：
    /// - 会话不在表 → `None`（不可答 → 调用方**保守弹框**）；
    /// - 在表 → 问 `SessionIo::idle()`，桩 / 未接 rpc 后端走默认 `None`；
    /// - `IDLE_TIMEOUT` 上界与失败折 `None` 都在 `RpcSessionIo` 侧收口。
    ///
    /// **只读**：不推投影、不产生数据面订阅方、不在读路径 panic。
    fn core_idle(&self, id: SessionId) -> Option<bool> {
        self.sessions.iter().find(|h| h.id == id)?.io.idle()
    }

    /// 会话查询（change add-handoff-to-implement D4/D10；change
    /// `iterate-handoff-forward-dialog` D1 改按会话记录归属 project）：
    /// registry **直答** —— 读内存行，零 RPC 零探针，**读不扰动**（spec:
    /// The query is read-only：不推投影、不发控制操作）。
    ///
    /// - project 匹配：`h.location.project == filter.project`（worktree
    ///   会话创建时已记属主 project，无需调用方传 worktree 路径）；
    ///   `None` = 不按 project 过滤；
    /// - `idle`：`status == Running && !busy`；`None` = 不过滤；
    /// - 载荷 = 复合 id（与书信 `from.id` 同串，仍用 `location.working_dir`）
    ///   + 展示名 + 归属 project 节点 id（`location.project`）。
    fn core_query(&self, filter: &AgentFilter) -> Vec<AgentInfo> {
        self.sessions
            .iter()
            .filter(|h| {
                let project_ok = filter
                    .project
                    .as_deref()
                    .is_none_or(|node| h.location.project == node);
                let idle_ok = filter
                    .idle
                    .is_none_or(|want| (h.status == SessionStatus::Running && !h.busy) == want);
                project_ok && idle_ok
            })
            .map(|h| AgentInfo {
                id: composite_id(&h.location.working_dir, &h.name),
                // change `add-agent-rename` D5: 有效展示名（自定义优先，否则自动名）
                name: display_label(h.display_name.as_deref(), &h.name).to_string(),
                project: Some(h.location.project.clone()),
            })
            .collect()
    }

    /// `attach`（task 2.3, design D4）：配对登记 + 回执三件。
    /// - 会话不存在 → `no such session`；会话不可 attach（桩/未接 rpc，
    ///   `attach_handles = None`）→ 显式 Err——两条 Err 路径**不动配对表**；
    /// - 表：首挂/陈旧替换 → `Ok(AttachOk)`（全 Clone）；活配对 →
    ///   拒绝并点名占用者 actor id（S1 惰性 upgrade 判活）。
    ///
    /// 顺序：先取三件后登记——取不到不污染表（pairing_tests 钉三路径）。
    fn core_attach(&mut self, req: crate::contract::AttachReq) -> ControlResult<AttachOk> {
        let exists = self.sessions.iter().any(|h| h.id == req.id);
        let Some(handles) = self
            .sessions
            .iter()
            .find(|h| h.id == req.id)
            .and_then(|h| h.io.attach_handles())
            .and_then(AttachOk::from_session_attach)
        else {
            let msg = if exists {
                format!("session {} not attachable (rpc handles absent)", req.id.0)
            } else {
                format!("no such session: {}", req.id.0)
            };
            return Err(ControlErr(msg));
        };
        if let Err(crate::pairing::AttachConflict::Occupied(who)) =
            self.attachments.register(req.id, &req.sink)
        {
            return Err(ControlErr(format!(
                "session {} already attached (sink {who})",
                req.id.0
            )));
        }
        Ok(handles)
    }

    // ---------- dialog 通路（change add-dialog-module task 4.2） ----------

    /// 发起「关闭会话」确认框（**首个使用方示例落点**）。
    ///
    /// - 一行发起：业务键 [`DlgKey::Close`] + [`DialogSpec::Confirm`]
    ///   （default = `false` —— 超时/取消都按"不关"兜底，design D6）+
    ///   30s 超时（开框才起钟，design D4）；
    /// - 脚手架内部分配 `DialogId`、登记待答簿记、同键覆盖撤旧；
    /// - `dialog` 未装配（直构测试面）/ 会话不存在 → 留日志 + `false`，
    ///   不 panic 不阻塞。
    ///
    /// 注：GUI 侧既有的关闭/退出确认仍走原生 `host::dialogs`（本 change
    /// 不迁移既有路径，design Non-Goals）；本入口是 dialog 模块的用法样例。
    pub fn begin_close_confirm(&mut self, id: SessionId) -> bool {
        let Some(name) = self
            .sessions
            .iter()
            .find(|h| h.id == id)
            .map(|h| display_label(h.display_name.as_deref(), &h.name).to_string())
        else {
            app_core::log::warn!("dialog: 关闭确认发起失败: no such session {id}");
            return false;
        };
        let Some(client) = self.dialog.as_mut() else {
            app_core::log::warn!("dialog: 关闭确认发起失败: dialog 未装配");
            return false;
        };
        let spec = DialogSpec::Confirm {
            title: "关闭会话".to_string(),
            message: format!("关闭 {name}？会话进程将退出。"),
            default: false,
        };
        client
            .show(DlgKey::Close(id), spec, CLOSE_CONFIRM_TIMEOUT)
            .is_some()
    }

    /// 发起「重命名会话」输入框（change `add-agent-rename` D3）：预填当前
    /// 有效展示名；取消/超时回 `{Cancel, None}`，零动作。未知会话 → 拒绝且
    /// 不发起弹框（spec: Unknown session is rejected）。
    pub fn begin_rename(&mut self, id: SessionId) -> bool {
        let Some(prefill) = self
            .sessions
            .iter()
            .find(|h| h.id == id)
            .map(|h| display_label(h.display_name.as_deref(), &h.name).to_string())
        else {
            app_core::log::warn!("dialog: 重命名发起失败: no such session {id}");
            return false;
        };
        let Some(client) = self.dialog.as_mut() else {
            app_core::log::warn!("dialog: 重命名发起失败: dialog 未装配");
            return false;
        };
        let spec = DialogSpec::Input {
            title: "重命名会话".to_string(),
            message: format!("为 {prefill} 输入新的显示名（留空清除自定义名）"),
            prefill,
        };
        client
            .show(DlgKey::Rename(id), spec, RENAME_TIMEOUT)
            .is_some()
    }

    /// 发起模板选择框（change `add-agent-templates` D4）：Default 居首，
    /// 自定义按列表序；同 `DlgKey::Create` 单槽覆盖在途框。
    pub fn begin_create(&mut self, location: SessionLocation) -> bool {
        let options: Vec<DialogOption> = self
            .template_views()
            .into_iter()
            .map(|t| DialogOption {
                id: t.id.0.to_string(),
                label: t.name,
            })
            .collect();
        let Some(client) = self.dialog.as_mut() else {
            app_core::log::warn!("dialog: 模板选择框发起失败: dialog 未装配");
            return false;
        };
        let spec = DialogSpec::Select {
            title: "创建会话".to_string(),
            message: "选择 agent 模板".to_string(),
            options,
        };
        if client
            .show(DlgKey::Create, spec, CREATE_PICKER_TIMEOUT)
            .is_some()
        {
            self.pending_create_location = Some(location);
            true
        } else {
            false
        }
    }

    /// 服务自发失败 notice（change `add-agent-templates`：选择框确认后
    /// 模板已删 / 创建失败走 Notice 框；无 dialog_domain 时仅留日志）。
    fn notify_failure(&self, text: String) {
        app_core::log::info!("[notice] {text}");
        let Some(vm) = &self.dialog_vm else {
            return;
        };
        let ok = vm.show(
            DialogId::next(),
            DialogSpec::NoticeError {
                title: "操作失败".to_string(),
                message: text,
            },
            NOTICE_TIMEOUT,
            Arc::new(FnReplySink(|_| {})),
        );
        if !ok {
            app_core::log::warn!("dialog: 通知框投递失败 (DialogVM 不可达), 丢弃");
        }
    }

    /// 改会话显示名（change `add-agent-rename` D6）：trim 后非空写
    /// `Some(trimmed)`，空/`None` 清回 `None`（回落自动名）；未知会话只留日志
    /// 零动作（不 publish 脏数据）。
    fn core_rename(&mut self, id: SessionId, value: Option<String>) -> ControlResult<()> {
        let Some(h) = self.sessions.iter_mut().find(|h| h.id == id) else {
            return Err(ControlErr(format!("no such session: {}", id.0)));
        };
        let next = value
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string);
        h.display_name = next;
        self.publish();
        Ok(())
    }

    /// dialog 回执臂（design D1 形态 1）：对账命中 → 执行业务；
    /// 陈旧/撤销框的回执对账落空 → 零动作（spec「陈旧回执」）。
    ///
    /// 取消 / 超时兜底都送 `default` 值经同一回执 —— 本臂只见 `Answer`，
    /// 无"被取消"分支（design D6）；`Confirm(false)` = 不关，零动作。
    pub async fn on_dialog_fb(&mut self, fb: Feedback) {
        let Some(client) = self.dialog.as_mut() else {
            return;
        };
        // 先对账后执行: `client` 借用到此为止 (NLL), 下面才能再借 self。
        let reconciled = client.received(&fb);
        let Some((key, answer)) = reconciled else {
            app_core::log::debug!("dialog: 陈旧回执丢弃: {}", fb.id);
            return;
        };
        match (key, answer) {
            (DlgKey::Close(id), Answer::Confirm(true)) => {
                if let Err(err) = self.core_close(id) {
                    app_core::log::warn!("dialog: 确认关闭执行失败: {}", err.0);
                }
            }
            // 取消 / 超时兜底 (default = false) → 不关, 零动作
            (DlgKey::Close(_), _) => {}
            // 重命名：只有确认才改显示名；空文本=清回默认名
            (
                DlgKey::Rename(id),
                Answer::Input {
                    decision: InputDecision::Confirm,
                    value,
                },
            ) => {
                if let Err(err) = self.core_rename(id, value) {
                    app_core::log::warn!("dialog: 重命名执行失败: {}", err.0);
                }
            }
            // 取消 / 超时兜底 ({Cancel, None}) → 零动作
            (DlgKey::Rename(_), _) => {}
            // 模板选择：确认才建会话；取消/超时零动作（清在途位置）
            (
                DlgKey::Create,
                Answer::Select {
                    decision: InputDecision::Confirm,
                    id: Some(raw),
                },
            ) => {
                let Some(location) = self.pending_create_location.take() else {
                    app_core::log::warn!("dialog: 模板选择回执无在途位置, 忽略");
                    return;
                };
                let Ok(raw_id) = raw.parse::<u64>() else {
                    let msg = format!("创建会话失败: invalid template id {raw}");
                    app_core::log::warn!("{msg}");
                    self.notify_failure(msg);
                    return;
                };
                let template_id = TemplateId(raw_id);
                // 模板选择确认也是建会话路径（spec agent-skills: 每个会话）——
                // 与 Message<Create> 同源现查 skill 目录（change
                // add-workspace-skills-injection D3 补口）。
                let skill_dirs = self.resolve_skill_dirs().await;
                if let Err(err) = self
                    .core_create_async(
                        location.working_dir.clone(),
                        template_id,
                        location,
                        skill_dirs,
                    )
                    .await
                {
                    let msg = format!("创建会话失败: {}", err.0);
                    app_core::log::warn!("{msg}");
                    self.notify_failure(msg);
                }
            }
            (DlgKey::Create, _) => {
                self.pending_create_location = None;
            }
        }
    }
}

/// 加载期语义校验（change `add-agent-templates` D2）：id 非 0 且唯一、
/// 名称 trim 后非空、非 `Default` 且唯一；任一违反 → 整体回落 Default。
fn validate_loaded_templates(list: &[AgentTemplate]) -> bool {
    let mut ids = std::collections::HashSet::new();
    let mut names = std::collections::HashSet::new();
    for t in list {
        if t.id.is_default() || !ids.insert(t.id) {
            return false;
        }
        let name = t.name.trim();
        if name.is_empty() || name == "Default" || !names.insert(name.to_string()) {
            return false;
        }
    }
    true
}

/// 空投影（推口首版快照 —— 读者 spawn 即可读，不等第一帧）。
fn empty_view() -> SessionView {
    SessionView {
        sessions: std::sync::Arc::from([]),
        active: None,
    }
}

/// 默认工厂：会话 spawn 尚未接线（生产工厂由 `agent_subsystem_factory_with`
/// 注入 —— 主 crate `vm::Domains` 的 `gui_agent_factory` 同款接缝）。
fn default_factory() -> SessionFactory {
    Arc::new(|_, _| Err("agent: session spawn 未接线 (change task 3.2)".into()))
}

/// dialog 回执口：`Feedback` → `AgentMsg::DialogFb` tell 回本 actor mailbox。
struct AgentDialogSink {
    me: ActorRef<AgentService>,
}

impl DialogReplySink for AgentDialogSink {
    fn on_feedback(&self, fb: Feedback) {
        if let Err(err) = self.me.tell(AgentMsg::DialogFb(fb)).try_send() {
            app_core::log::warn!("dialog: 回执投递失败 (发起方不可达), 丢弃: {err}");
        }
    }
}

impl Actor for AgentService {
    /// (会话工厂, dialog 域句柄, workspace skill 端口) —— dialog 在
    /// `on_start` 铸进 [`DialogClient`]（回执口要 `me`，只能在拿到自身
    /// 引用时建）。
    type Args = (
        SessionFactory,
        Option<Arc<dyn DialogVm>>,
        Option<Arc<dyn WorkspaceSkillsPort>>,
        Option<Arc<dyn McpServicePort>>,
    );
    type Error = Infallible;

    async fn on_start(
        (factory, dialog, skills, mcp): Self::Args,
        me: ActorRef<Self>,
    ) -> Result<Self, Self::Error> {
        let mut svc = Self::with_session_factory(factory);
        svc.skills = skills;
        svc.mcp = mcp;
        // change add-dialog-module task 4.2: 回执口 = "包一个 tell" ——
        // 回执口以命名 trait `DialogReplySink` 包 `AgentMsg::DialogFb` tell。
        svc.dialog_vm = dialog.clone();
        svc.dialog = dialog.map(|vm| {
            let reply: Arc<dyn DialogReplySink> = Arc::new(AgentDialogSink { me: me.clone() });
            DialogClient::new(vm, reply)
        });
        // 状态轮询：25ms **typed 自投**（D4 —— 自寻址信封 → 自消息；
        // 首拍跳过与旧 start() 同：此刻尚未转 available，自投会被拒）。
        // 轮询面：进程存活位由上游事件泵线程置/清 —— 无轮询则后台退出
        // 不被观察（spec: Subprocess exits on its own → badge becomes exited）。
        let ticker = me.clone();
        app_core::tokio::spawn(async move {
            let mut interval =
                app_core::tokio::time::interval(Duration::from_millis(STATUS_INTERVAL_MS));
            interval.set_missed_tick_behavior(app_core::tokio::time::MissedTickBehavior::Delay);
            interval.tick().await; // 跳过立即首 tick
            loop {
                interval.tick().await;
                match ticker.tell(StatusTick).try_send() {
                    Ok(()) => {}
                    // 瞬时出口满: 不杀循环, 下拍再试 (状态自含, 丢拍无害)
                    Err(SendError::MailboxFull(_)) => continue,
                    // 实例不可达 (stopped): 循环自退出
                    Err(_) => break,
                }
            }
        });
        Ok(svc)
    }
}

// ---- typed 消息 handler（回执 = handler 返回，D3 嵌入式）----

impl Message<Select> for AgentService {
    type Reply = ControlResult<SelectOk>;
    async fn handle(&mut self, msg: Select, _ctx: &mut Context<Self, Self::Reply>) -> Self::Reply {
        self.core_select(msg.0)
    }
}

impl Message<Create> for AgentService {
    type Reply = ControlResult<CreateOk>;
    async fn handle(&mut self, msg: Create, _ctx: &mut Context<Self, Self::Reply>) -> Self::Reply {
        let skill_dirs = self.resolve_skill_dirs().await;
        self.core_create_async(msg.root, msg.template_id, msg.location, skill_dirs)
            .await
    }
}

impl Message<BindWorkspace> for AgentService {
    type Reply = ControlResult<()>;
    async fn handle(
        &mut self,
        msg: BindWorkspace,
        _ctx: &mut Context<Self, Self::Reply>,
    ) -> Self::Reply {
        self.core_bind_workspace(msg.0)
    }
}

impl Message<QueryTemplates> for AgentService {
    type Reply = ControlResult<TemplatesSnapshot>;
    async fn handle(
        &mut self,
        _msg: QueryTemplates,
        _ctx: &mut Context<Self, Self::Reply>,
    ) -> Self::Reply {
        Ok(self.templates_snapshot())
    }
}

impl Message<SaveTemplate> for AgentService {
    type Reply = ControlResult<TemplateView>;
    async fn handle(
        &mut self,
        msg: SaveTemplate,
        _ctx: &mut Context<Self, Self::Reply>,
    ) -> Self::Reply {
        self.core_save_template(msg.0)
    }
}

impl Message<DeleteTemplate> for AgentService {
    type Reply = ControlResult<()>;
    async fn handle(
        &mut self,
        msg: DeleteTemplate,
        _ctx: &mut Context<Self, Self::Reply>,
    ) -> Self::Reply {
        self.core_delete_template(msg.0)
    }
}

impl Message<WatchTemplates> for AgentService {
    type Reply = ();
    async fn handle(
        &mut self,
        msg: WatchTemplates,
        _ctx: &mut Context<Self, Self::Reply>,
    ) -> Self::Reply {
        let current = self.templates_snapshot();
        self.template_push.attach(msg.deliver, current);
    }
}

impl Message<Close> for AgentService {
    type Reply = ControlResult<CloseOk>;
    async fn handle(&mut self, msg: Close, _ctx: &mut Context<Self, Self::Reply>) -> Self::Reply {
        self.core_close(msg.0)
    }
}

impl Message<Quit> for AgentService {
    type Reply = ControlResult<QuitOk>;
    async fn handle(&mut self, msg: Quit, _ctx: &mut Context<Self, Self::Reply>) -> Self::Reply {
        self.core_quit(msg.0)
    }
}

impl Message<IsIdle> for AgentService {
    type Reply = Option<bool>;
    async fn handle(&mut self, msg: IsIdle, _ctx: &mut Context<Self, Self::Reply>) -> Self::Reply {
        self.core_idle(msg.0)
    }
}

impl Message<QueryAgents> for AgentService {
    type Reply = Vec<AgentInfo>;
    async fn handle(
        &mut self,
        msg: QueryAgents,
        _ctx: &mut Context<Self, Self::Reply>,
    ) -> Self::Reply {
        self.core_query(&msg.0)
    }
}

impl Message<Attach> for AgentService {
    type Reply = ControlResult<AttachOk>;
    async fn handle(&mut self, msg: Attach, _ctx: &mut Context<Self, Self::Reply>) -> Self::Reply {
        self.core_attach(msg.0)
    }
}

impl Message<Watch> for AgentService {
    type Reply = ();
    async fn handle(&mut self, msg: Watch, _ctx: &mut Context<Self, Self::Reply>) -> Self::Reply {
        // 注册即推当前现算快照（冷启动零回程 —— 旧 watch 首推语义逐字）。
        let current = self.session_view();
        self.push.attach(msg.deliver, current);
    }
}

impl Message<StatusTick> for AgentService {
    type Reply = ();
    async fn handle(
        &mut self,
        _msg: StatusTick,
        _ctx: &mut Context<Self, Self::Reply>,
    ) -> Self::Reply {
        self.tick();
    }
}

/// dialog 统一消息臂（change add-dialog-module task 4.2）：回执 + 发起入口。
impl Message<AgentMsg> for AgentService {
    type Reply = ();
    async fn handle(
        &mut self,
        msg: AgentMsg,
        _ctx: &mut Context<Self, Self::Reply>,
    ) -> Self::Reply {
        match msg {
            AgentMsg::DialogFb(fb) => self.on_dialog_fb(fb).await,
            AgentMsg::BeginCloseConfirm(id) => {
                self.begin_close_confirm(id);
            }
            AgentMsg::BeginRename(id) => {
                self.begin_rename(id);
            }
            AgentMsg::BeginCreate(location) => {
                self.begin_create(location);
            }
        }
    }
}

/// 直起（change `retire-router-vml` design D2）—— 默认会话工厂
/// （原 `agent_subsystem_factory` 同位，工厂面随 5.1 退役）。
pub fn spawn_service(
    handle: &app_core::tokio::runtime::Handle,
    on_crash: impl FnOnce() + Send + 'static,
) -> Result<ActorRef<AgentService>, String> {
    spawn_service_with(handle, on_crash, default_factory(), None, None, None)
}

/// 直起（带会话工厂）：原 `agent_subsystem_factory_with` 的直起等价位 ——
/// 主 crate `vm::Domains` 的 `agent_session_factory`（生产/测试两态）的可检视缝随
/// 签名保留（change `retire-router-vml` 2.2）。
///
/// - 有界信箱 `PreparedActor` + 裸 `handle.spawn`（无 supervision 链 ⇒
///   自动 restart 结构上不存在 —— 与工厂同款纪律, D3）；
/// - **crash 监视随 spawn 走**：`Panicked`/任务级 panic → `app_core::log::error`
///   留痕 + `on_crash()` 回调（登记件落 `error` —— **只上报不拉起**, D4）；
///   正常停止（kill/stop）与运行时取消（关窗）零动作；
/// - 装载期句柄登记（`messaging.attach_actor`）随装配换代退役（D5）——
///   调用方（bootstrap）直持返回的 `ActorRef` 注入 VM。
pub fn spawn_service_with(
    handle: &app_core::tokio::runtime::Handle,
    on_crash: impl FnOnce() + Send + 'static,
    factory: SessionFactory,
    dialog: Option<Arc<dyn DialogVm>>,
    skills: Option<Arc<dyn WorkspaceSkillsPort>>,
    mcp: Option<Arc<dyn McpServicePort>>,
) -> Result<ActorRef<AgentService>, String> {
    let pair = mailbox::bounded::<AgentService>(SERVICE_MAILBOX_BOUND);
    let prepared = PreparedActor::new(pair);
    let actor_ref = prepared.actor_ref().clone();
    handle.spawn(async move {
        let outcome = match prepared.run((factory, dialog, skills, mcp)).await {
            Ok((_, ActorStopReason::Panicked(err))) => Some(err),
            Err(err) if err.is_panic() => Some(err),
            _ => None, // 正常停 (kill/stop) / 运行时取消 (关窗) —— 零动作
        };
        if let Some(err) = outcome {
            let detail = err
                .with_str(str::to_string)
                .unwrap_or_else(|| format!("actor stopped: {:?}", err.reason()));
            app_core::log::error!("agent actor 异常终止: {detail}"); // 日志留痕 (spec: Crash)
            on_crash(); // 登记件落 error —— 只上报不拉起 (D4)
        }
    });
    Ok(actor_ref)
}

/// 裸起已接线会话工厂的服务 actor（`vm` 侧集成用例专用 —— asset
/// `spawn_bridged` 同款；须在 tokio 上下文内调用）。
#[cfg(test)]
pub(crate) fn spawn_bridged(factory: SessionFactory) -> ActorRef<AgentService> {
    let pair = mailbox::bounded::<AgentService>(SERVICE_MAILBOX_BOUND);
    let prepared = PreparedActor::new(pair);
    let me = prepared.actor_ref().clone();
    let _join = prepared.spawn((factory, None, None, None));
    me
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::contract::AttachReq;
    use crate::contract::TemplateKind;
    use crate::testkit::{StubScript, StubSession, stub_factory};
    use app_core::vocab::project_node_id;
    use std::sync::Mutex;

    /// 构造推口记录器（旧"watch → 收投影信封"的等价驱动缝：注册即收
    /// 冷启动快照，随后每次状态变化各收一条全量快照）。
    fn recorder() -> Arc<Mutex<Vec<SessionView>>> {
        Arc::new(Mutex::new(Vec::new()))
    }

    /// 把记录器挂上推口（注册即推当前快照 —— 旧 watch 首推语义）。
    fn watch(svc: &AgentService, got: &Arc<Mutex<Vec<SessionView>>>) {
        let g = Arc::clone(got);
        let current = svc.session_view();
        svc.push().attach(
            app_core::contract::agent::FnAgentEvents::sessions(move |v: SessionView| {
                g.lock().expect("push recorder").push(v);
            }),
            current,
        );
    }

    fn views(got: &Arc<Mutex<Vec<SessionView>>>) -> Vec<SessionView> {
        got.lock().expect("push recorder").clone()
    }

    /// 构造带桩工厂的服务（旧 `AgentService::with_factory(ctx, …)` 等价位）。
    fn rig(script: Arc<Mutex<StubScript>>) -> AgentService {
        AgentService::with_session_factory(stub_factory(Arc::clone(&script)))
    }

    /// task 2.1 验证: 空注册表构造即 Ok（旧 `start()` 面 —— actor 无
    /// start 概念, on_start 直通, 空注册表可读）。
    #[app_core::tokio::test(crate = "app_core::tokio")]
    async fn start_returns_ok_on_empty_registry() {
        let svc = AgentService::with_session_factory(default_factory());
        assert!(svc.session_view().sessions.is_empty(), "无会话");
        assert_eq!(svc.active(), None, "初始无 active");
    }

    /// task 2.1 验证: 裸起（`spawn_bridged` = 工厂出厂形态）即可用 ——
    /// 注册表可读、状态轮询已在跑（旧 `factory_yields_startable_service`
    /// 的 actor 等价位；驱动缝换代记 tasks 5.1）。
    #[app_core::tokio::test(crate = "app_core::tokio", flavor = "multi_thread", worker_threads = 2)]
    async fn factory_yields_spawnable_actor() {
        let script = Arc::new(Mutex::new(StubScript::default()));
        let actor = spawn_bridged(stub_factory(Arc::clone(&script)));
        // 冷启动快照可读（push 注册即推）
        let got = recorder();
        let g = Arc::clone(&got);
        actor
            .tell(Watch {
                deliver: app_core::contract::agent::FnAgentEvents::sessions(
                    move |v: SessionView| {
                        g.lock().expect("recorder").push(v);
                    },
                ),
            })
            .try_send()
            .expect("watch 投递");
        // ask create → 回执即达 (嵌入式回执, corr 蒸发)
        let created = actor
            .ask(Create {
                root: PathBuf::from("/p0"),
                template_id: TemplateId::DEFAULT,
                location: SessionLocation::from_working_dir(PathBuf::from("/p0")),
            })
            .await
            .expect("create ask");
        assert!(
            views(&got)
                .iter()
                .any(|v| v.sessions.iter().any(|s| s.id == created.0)),
            "投影含新会话"
        );
        actor.kill();
    }

    /// task 2.3 验证: 胶水 —— 未知会话 / 不可 attach（桩）→ 显式 Err 且
    /// 配对表零写入；首挂 Ok 全路径需 RpcSession 后端（task 2.4 e2e），
    /// 三路径语义已在 `pairing_tests::attach_three_paths` 钉死。
    #[test]
    fn attach_rejects_unknown_and_non_attachable() {
        let script = Arc::new(Mutex::new(StubScript::default()));
        let mut svc = rig(Arc::clone(&script));
        let sid = svc.insert_session(
            "pi-1".into(),
            PathBuf::from("/p1"),
            Box::new(StubSession::new(Arc::clone(&script))),
        );
        let sink = crate::pairing::spawn_sink(SessionId(77));

        // 未知 id → no such
        let err = svc
            .core_attach(AttachReq {
                id: SessionId(999),
                sink: sink.clone(),
            })
            .expect_err("未知会话必须 Err");
        assert!(err.0.contains("no such"), "点名 no such: {}", err.0);

        // 桩会话不可 attach → 显式 Err
        let err = svc
            .core_attach(AttachReq {
                id: sid,
                sink: sink.clone(),
            })
            .expect_err("不可 attach 必须 Err");
        assert!(err.0.contains("not attachable"), "点名 not attachable");

        // Err 路径零写入配对表
        assert!(!svc.attachments.is_live(sid), "Err 路径不动表");
        assert!(svc.attachments.is_empty(), "表保持空");

        drop(sink); // sink actor 随强引用脱落自停
    }

    /// task 2.2 验证: 成功三支回执 + active 退位 + 未知/重复 id 幂等 Err。
    /// （回执载体从 corr 信封换 ask 返回值 —— 判决与文案零改写，5.1 例外。）
    #[test]
    fn control_select_create_close_replies_and_fallback() {
        let script = Arc::new(Mutex::new(StubScript::default()));
        let mut svc = rig(Arc::clone(&script));
        let a = svc.insert_session(
            "pi-1".into(),
            PathBuf::from("/p1"),
            Box::new(StubSession::new(Arc::clone(&script))),
        );
        let b = svc.insert_session(
            "pi-1".into(),
            PathBuf::from("/p2"),
            Box::new(StubSession::new(Arc::clone(&script))),
        );

        // select 成功 → active 归属
        assert_eq!(svc.core_select(a), Ok(SelectOk));
        assert_eq!(svc.active(), Some(a));

        // select 未知 id → Err (状态不变)
        let err = svc
            .core_select(SessionId(999))
            .expect_err("未知 select 必须 Err");
        assert!(err.0.contains("no such"), "点名 no such");
        assert_eq!(svc.active(), Some(a), "失败 select 不动 active");

        // create 成功 → 新 id + 置 active + 入清单
        let created = svc
            .core_create(
                PathBuf::from("/p3"),
                TemplateId::DEFAULT,
                SessionLocation::from_working_dir(PathBuf::from("/p3")),
                Vec::new(),
            )
            .expect("create ok")
            .0;
        assert_eq!(svc.active(), Some(created), "新建即 active");
        assert_eq!(svc.session_view().sessions.len(), 3, "新行入清单");
        assert_eq!(
            svc.session_view().sessions[2].name,
            "p3/pi-1",
            "/p3 首个名额 `<project>/pi-1` (spec)"
        );

        // close 非 active → 不动 active; io 必须走优雅 quit (非硬杀)
        assert_eq!(svc.core_close(a), Ok(CloseOk));
        {
            let s = script.lock().expect("script");
            assert_eq!(s.shutdowns, 0, "换底后不得再走硬杀 shutdown");
            assert!(!s.quits.is_empty(), "close 须调 io.quit");
        }
        assert_eq!(svc.active(), Some(created));

        // close active → 退位剩余最后一个 (b)
        assert_eq!(svc.core_close(created), Ok(CloseOk));
        assert_eq!(svc.active(), Some(b), "退位剩余最后一个");

        // close b → 无剩余 → None
        assert_eq!(svc.core_close(b), Ok(CloseOk));
        assert_eq!(svc.active(), None, "无剩余 → None");

        // 重复 close → 幂等 Err
        let err = svc.core_close(b).expect_err("重复 close 必须 Err");
        assert!(err.0.contains("no such"), "点名 no such");

        // 全部关完再建同 root → p3/pi-2: 名额计数不随关闭回退
        // (N 每项目起 1, 同项目内不复用 — spec)
        svc.core_create(
            PathBuf::from("/p3"),
            TemplateId::DEFAULT,
            SessionLocation::from_working_dir(PathBuf::from("/p3")),
            Vec::new(),
        )
        .expect("second create ok");
        let view = svc.session_view();
        assert_eq!(view.sessions.len(), 1, "只剩新会话");
        assert_eq!(view.sessions[0].name, "p3/pi-2", "名额递增不复用 (spec)");
    }

    /// task 2.2 验证: create 失败 → Err(String)、无新行、active 不动。
    #[test]
    fn create_failure_returns_err_without_session() {
        let failing: crate::session::SessionFactory =
            Arc::new(|_, _| Err("spawn failed: pi missing".into()));
        let mut svc = AgentService::with_session_factory(failing);

        let err = svc
            .core_create(
                PathBuf::from("/p"),
                TemplateId::DEFAULT,
                SessionLocation::from_working_dir(PathBuf::from("/p")),
                Vec::new(),
            )
            .expect_err("工厂失败必须 Err");
        assert!(err.0.contains("pi missing"), "点名工厂错误: {}", err.0);
        assert!(svc.session_view().sessions.is_empty(), "失败无新行");
        assert_eq!(svc.active(), None, "失败不动 active");
    }

    /// task 2.5 验证: select/create/status 变化 → 全量快照推送且 active
    /// 正确；无变化零推送（同 id select / idle tick）。
    /// （驱动缝从信封收集换推口记录器 —— 断言期望值零改写，5.1 例外。）
    #[test]
    fn projection_events_carry_full_snapshot_and_active() {
        let script = Arc::new(Mutex::new(StubScript::default()));
        let mut svc = rig(Arc::clone(&script));
        let a = svc.insert_session(
            "pi-1".into(),
            PathBuf::from("/p1"),
            Box::new(StubSession::new(Arc::clone(&script))),
        );

        // watch → 冷启动全量快照 (1 条, active None)
        let got = recorder();
        watch(&svc, &got);
        assert_eq!(views(&got).len(), 1, "watch 即推冷启动快照");
        let view = views(&got)[0].clone();
        assert_eq!(view.sessions.len(), 1, "全量清单");
        assert_eq!(view.active, None, "初始无 active");

        // select → active 变化 → 新推送
        assert_eq!(svc.core_select(a), Ok(SelectOk));
        let vs = views(&got);
        assert_eq!(vs.len(), 2, "select 变化推投影");
        assert_eq!(vs[1].active, Some(a));

        // select 同 id → 无变化 → 零新推送
        assert_eq!(svc.core_select(a), Ok(SelectOk));
        assert_eq!(views(&got).len(), 2, "同 id select 零推送");

        // create → 注册表 + active 变化
        let created = svc
            .core_create(
                PathBuf::from("/p2"),
                TemplateId::DEFAULT,
                SessionLocation::from_working_dir(PathBuf::from("/p2")),
                Vec::new(),
            )
            .expect("create ok")
            .0;
        let vs = views(&got);
        assert_eq!(vs.len(), 3, "create 推投影");
        assert_eq!(vs[2].sessions.len(), 2, "快照含新会话");
        assert_eq!(vs[2].active, Some(created), "create 置 active");
        assert_eq!(Some(created), svc.active());

        // close 非 active → 注册表变化
        assert_eq!(svc.core_close(a), Ok(CloseOk));
        let vs = views(&got);
        assert_eq!(vs.len(), 4, "close 推投影");
        assert_eq!(vs[3].sessions.len(), 1, "快照移除已关");
        assert_eq!(vs[3].active, Some(created), "非 active 关闭不动 active");

        // status 变化 → 快照携带新状态
        script.lock().expect("script").inject_output();
        assert!(svc.tick().changed, "状态翻转必须推投影");
        let vs = views(&got);
        assert_eq!(vs.len(), 5, "状态翻转推投影");
        assert_eq!(
            vs[4].sessions[0].status,
            SessionStatus::Running,
            "快照携带 Running"
        );

        // idle tick → 零推送
        assert!(!svc.tick().changed, "idle tick 零产出");
        assert_eq!(views(&got).len(), 5, "idle 零投影");
    }

    /// task 2.6b 验证: 状态轮询随 actor 起（25ms typed 自投）—— 不手动
    /// 投 `StatusTick`，注入输出后徽章自行翻 `Running`（轮询在跑的
    /// 行为钉）。
    #[app_core::tokio::test(crate = "app_core::tokio", flavor = "multi_thread", worker_threads = 2)]
    async fn status_loop_emits_ticks_on_host_runtime() {
        let script = Arc::new(Mutex::new(StubScript::default()));
        let actor = spawn_bridged(stub_factory(Arc::clone(&script)));
        // watch 记录器: 状态变化才推 —— 推到 Running 即证轮询在跑
        let got = recorder();
        let g = Arc::clone(&got);
        actor
            .tell(Watch {
                deliver: app_core::contract::agent::FnAgentEvents::sessions(
                    move |v: SessionView| {
                        g.lock().expect("recorder").push(v);
                    },
                ),
            })
            .try_send()
            .expect("watch 投递");
        let created = actor
            .ask(Create {
                root: PathBuf::from("/p"),
                template_id: TemplateId::DEFAULT,
                location: SessionLocation::from_working_dir(PathBuf::from("/p")),
            })
            .await
            .expect("create ask")
            .0;
        // 注入「已见事件」→ 下一拍轮询推 Running
        script.lock().expect("script").inject_output();
        let deadline = app_core::tokio::time::Instant::now() + Duration::from_secs(3);
        loop {
            let running = views(&got).iter().any(|v| {
                v.sessions
                    .iter()
                    .any(|s| s.id == created && s.status == SessionStatus::Running)
            });
            if running {
                break;
            }
            assert!(
                app_core::tokio::time::Instant::now() < deadline,
                "状态轮询未把徽章推到 Running"
            );
            app_core::tokio::time::sleep(Duration::from_millis(10)).await;
        }
        actor.kill();
    }

    /// task 2.1 验证: Starting → Running (首帧字节) → Exited (io 终止)，
    /// 且 tick 产出变化、无变化零翻转。
    #[test]
    fn status_transitions_on_output_and_io_end() {
        let script = Arc::new(Mutex::new(StubScript::default()));
        let mut svc = rig(Arc::clone(&script));
        let id = svc.insert_session(
            "pi-1".into(),
            PathBuf::from("/tmp/proj"),
            Box::new(StubSession::new(Arc::clone(&script))),
        );
        assert_eq!(
            svc.session_status(id),
            Some(SessionStatus::Starting),
            "起始态"
        );

        // 首批输出 → Running（legacy 后端折算「输出即事件」）
        script.lock().expect("script").inject_output();
        assert!(svc.tick().changed, "首批输出必须翻转状态");
        assert_eq!(svc.session_status(id), Some(SessionStatus::Running));

        // 无新变化 → 零翻转
        let out = svc.tick();
        assert!(!out.changed, "idle tick 零产出");

        // io 终止 → Exited
        script.lock().expect("script").alive = false;
        assert!(svc.tick().changed, "io 死亡必须翻转");
        assert_eq!(svc.session_status(id), Some(SessionStatus::Exited));

        // 已 Exited → 稳定
        assert!(!svc.tick().changed, "Exited 稳态不再翻转");
    }

    /// task 2.6 验证 (design D6): 徽章三态由 liveness 三原子位推导 ——
    /// **零字节**直置 `saw_event` 即翻 `Running`（字节观测口径下不翻，
    /// 此为换源判别），进程终止翻 `Exited`；位单调 → 序列不回退。
    #[test]
    fn badge_three_state_derives_from_liveness_bits() {
        let script = Arc::new(Mutex::new(StubScript::default()));
        let mut svc = rig(Arc::clone(&script));
        let id = svc.insert_session(
            "pi-1".into(),
            PathBuf::from("/p"),
            Box::new(StubSession::new(Arc::clone(&script))),
        );
        assert_eq!(
            svc.session_status(id),
            Some(SessionStatus::Starting),
            "起始态 (存活未见事件)"
        );

        // 零字节 saw_event → Running (换源判别: 字节观测口径下不翻)
        script.lock().expect("script").saw_event = true;
        let out = svc.tick();
        assert!(out.changed, "liveness 位翻转必须推投影");
        assert_eq!(svc.session_status(id), Some(SessionStatus::Running));

        // 进程终止 → Exited (即便 saw_event 在场, 优先级最高)
        script.lock().expect("script").alive = false;
        assert!(svc.tick().changed, "进程终止必须翻转");
        assert_eq!(svc.session_status(id), Some(SessionStatus::Exited));

        // 位单调 → Exited 稳态
        assert!(!svc.tick().changed, "Exited 稳态不再翻转");
    }

    /// change `activity-badge-and-quit-intent` task 2.1 (design D2)：活动位
    /// 与三态**任一**变化即推投影——只翻 busy（三态不变）必须 publish，
    /// 稳态零重复推，快照携带 busy 两轴。
    #[test]
    fn tick_publishes_on_busy_flip_only() {
        let script = Arc::new(Mutex::new(StubScript::default()));
        let mut svc = rig(Arc::clone(&script));
        let id = svc.insert_session(
            "pi-1".into(),
            PathBuf::from("/p"),
            Box::new(StubSession::new(Arc::clone(&script))),
        );
        let got = recorder();
        watch(&svc, &got);
        let n0 = views(&got).len();
        let busy_of = |got: &Arc<Mutex<Vec<SessionView>>>| {
            views(got)
                .last()
                .expect("快照应在")
                .sessions
                .iter()
                .find(|s| s.id == id)
                .expect("行应在")
                .busy
        };

        // 只翻 busy：三态不动（Starting → Starting），必须推
        script.lock().expect("script").busy = true;
        assert!(svc.tick().changed, "busy 翻转必须推投影（三态未变）");
        assert_eq!(views(&got).len(), n0 + 1, "busy 翻转恰推一次");
        assert!(busy_of(&got), "快照携带 busy=true");
        assert_eq!(
            svc.session_status(id),
            Some(SessionStatus::Starting),
            "三态未动"
        );

        // 稳态：同值再 tick 零推
        assert!(!svc.tick().changed, "busy 稳态零产出");
        assert_eq!(views(&got).len(), n0 + 1, "稳态零投影");

        // 回翻同样推（非单调位双向都走发布链）
        script.lock().expect("script").busy = false;
        assert!(svc.tick().changed, "busy 回翻必须推投影");
        assert!(!busy_of(&got), "快照回闲");
    }

    /// change `activity-badge-and-quit-intent` task 2.2 (design D5 动词分野)：
    /// `core_quit` 只退进程——不动 registry（行留）、不动 active、不发
    /// 注册表投影；进程死后下一 tick 转 `exited`（红点留行）；
    /// `core_close` 对照仍删行；未知 id 回 `Err`。
    #[test]
    fn quit_keeps_row_while_close_removes_it() {
        let script = Arc::new(Mutex::new(StubScript::default()));
        let mut svc = rig(Arc::clone(&script));
        let a = svc.insert_session(
            "pi-1".into(),
            PathBuf::from("/p"),
            Box::new(StubSession::new(Arc::clone(&script))),
        );
        assert!(svc.core_select(a).is_ok(), "选中作 active");
        let got = recorder();
        watch(&svc, &got);
        let n0 = views(&got).len();

        // quit：Ok + 行留注册表 + active 不动 + 零注册表投影
        assert_eq!(svc.core_quit(a), Ok(QuitOk), "quit 应成功");
        assert!(
            svc.session_view().sessions.iter().any(|s| s.id == a),
            "quit 后行留注册表"
        );
        assert_eq!(svc.active(), Some(a), "quit 不动 active");
        assert_eq!(views(&got).len(), n0, "quit 不发注册表投影");

        // 进程退（桩 alive=false 折 process_alive）→ 下一 tick 转 Exited，行仍在
        script.lock().expect("script").alive = false;
        assert!(svc.tick().changed, "退出翻转应推投影");
        let vs = views(&got);
        let s = vs
            .last()
            .expect("快照应在")
            .sessions
            .iter()
            .find(|s| s.id == a)
            .expect("行应在");
        assert_eq!(s.status, SessionStatus::Exited, "红点态");

        // close 对照：仍删行（与 quit 的分野钉死）
        let b = svc.insert_session(
            "pi-2".into(),
            PathBuf::from("/p2"),
            Box::new(StubSession::new(Arc::clone(&script))),
        );
        assert_eq!(svc.core_close(b), Ok(CloseOk), "close 应成功");
        assert!(
            !views(&got)
                .last()
                .expect("快照应在")
                .sessions
                .iter()
                .any(|s| s.id == b),
            "close 对照删行"
        );

        // 未知 id → Err（与 close 同款错误面）
        assert!(svc.core_quit(SessionId(999_999)).is_err(), "未知 id 回 Err");
    }

    /// change `graceful-session-close` 验证 (spec: Manual session close):
    /// close → 配对表清理 → active 退位 → **publish 先行** →
    /// `io.quit(false, QUIT_TIMEOUT)` 优雅退出 → GUI 按快照差量丢组件实体。
    /// 本测钉三件: ① 配对表条目随 close 摘除; ② 换底生效 —— 走 `quit` 而非
    /// 硬杀 `shutdown`; ③ **投影推送先于 quit** (design D4: 条目立即消失,
    /// 不给"关闭中"可见状态)。
    #[test]
    fn close_chain_cleans_pairing_table_and_quits_io() {
        let script = Arc::new(Mutex::new(StubScript::default()));
        // 顺序见证与桩共享同一 Arc: 桩 quit 追加 "quit", 下面的 recorder 追加 "publish"
        let seq = script.lock().expect("script").log.clone();
        let mut svc = rig(Arc::clone(&script));
        let a = svc.insert_session(
            "pi-1".into(),
            PathBuf::from("/p1"),
            Box::new(StubSession::new(Arc::clone(&script))),
        );

        // 配对登记 (attach 成功路径的表效应; 桩后端 attach 不可 —— 直登)
        let sink = crate::pairing::spawn_sink(a);
        svc.attachments.register(a, &sink).expect("首挂登记");
        assert!(svc.attachments.is_live(a), "配对在场");

        // 冷启动快照 + 顺序见证: 同一记录器既存投影也追加 "publish"
        let got = recorder();
        let (g2, s2) = (got.clone(), Arc::clone(&seq));
        let current = svc.session_view();
        svc.push().attach(
            app_core::contract::agent::FnAgentEvents::sessions(move |v: SessionView| {
                g2.lock().expect("push recorder").push(v);
                s2.lock().expect("顺序见证").push("publish");
            }),
            current,
        );
        assert_eq!(views(&got).len(), 1, "冷启动快照");

        // close (链第 1 环)
        assert_eq!(svc.core_close(a), Ok(CloseOk), "close 回执");

        // 配对表清理 (链第 2 环)
        assert!(
            svc.attachments.is_empty(),
            "close 须摘除配对表条目 (无陈旧条目积压)"
        );

        // 换底生效: 走 quit 不走硬杀 shutdown (design D3/D4)
        {
            let s = script.lock().expect("script");
            assert_eq!(s.shutdowns, 0, "换底后不得再走硬杀 shutdown");
            assert_eq!(
                s.quits,
                vec![(false, QUIT_TIMEOUT.as_millis())],
                "close 须发 quit(force = false, QUIT_TIMEOUT)"
            );
        }

        // 顺序: publish 先于 quit (design D4)
        let log = seq.lock().expect("顺序见证").clone();
        assert!(
            log.ends_with(&["publish", "quit"]),
            "投影推送必须先于 quit, 否则条目要等退出完成才消失: {log:?}"
        );

        // 投影推送 → 快照差量丢组件的输入 (GUI 侧 components/sinks retain)
        let vs = views(&got);
        assert_eq!(vs.len(), 2, "close 推第 2 条投影");
        assert!(
            vs[1].sessions.iter().all(|s| s.id != a),
            "快照已无该会话 — GUI 按快照差量丢组件实体的输入"
        );

        drop(sink);
    }

    /// change `graceful-session-close` design D5：`core_idle` 不在表 → `None`
    /// （不可答 → 调用方保守弹框）。
    #[test]
    fn core_idle_reports_none_for_unknown_session() {
        let script = Arc::new(Mutex::new(StubScript::default()));
        let svc = rig(Arc::clone(&script));
        assert_eq!(svc.core_idle(SessionId(999_999)), None, "不在表 → 不可答");
    }

    /// design D5：桩的 idle 应答**原样透传** —— 服务不改写、不推断。
    #[test]
    fn core_idle_passes_stub_answer_through() {
        let script = Arc::new(Mutex::new(StubScript::default()));
        let mut svc = rig(Arc::clone(&script));
        let a = svc.insert_session(
            "pi-1".into(),
            PathBuf::from("/p1"),
            Box::new(StubSession::new(Arc::clone(&script))),
        );

        script.lock().expect("script").idle = Some(true);
        assert_eq!(svc.core_idle(a), Some(true), "idle 原样透传");

        script.lock().expect("script").idle = Some(false);
        assert_eq!(svc.core_idle(a), Some(false), "忙原样透传");
    }

    /// design D5：查询超时 / 断链 / 默认桩 → `None`（与 rpc_io 侧
    /// `idle_from_reply` 的失败折叠同途），调用方据此保守弹框，不静默中断。
    #[test]
    fn core_idle_maps_unanswerable_to_none() {
        let script = Arc::new(Mutex::new(StubScript::default()));
        let mut svc = rig(Arc::clone(&script));
        let a = svc.insert_session(
            "pi-1".into(),
            PathBuf::from("/p1"),
            Box::new(StubSession::new(Arc::clone(&script))),
        );

        assert_eq!(script.lock().expect("script").idle, None, "默认桩即不可答");
        assert_eq!(svc.core_idle(a), None, "不可答 → None");
    }

    /// change add-handoff-to-implement 3.1：载荷面 —— `AgentFilter` /
    /// `AgentInfo` serde 往返 + Debug 可读（类型面编译由本测的构造兑底）。
    #[test]
    fn agent_filter_and_info_round_trip_serde_and_debug() {
        let filter = AgentFilter {
            project: Some("project:///p".to_string()),
            idle: Some(true),
        };
        let value = app_core::serde_json::to_value(&filter).expect("serialize");
        assert_eq!(
            value["project"],
            app_core::serde_json::json!("project:///p")
        );
        assert_eq!(value["idle"], app_core::serde_json::json!(true));
        let back: AgentFilter = app_core::serde_json::from_value(value).expect("deserialize");
        assert_eq!(back, filter, "serde 往返");
        assert_eq!(
            app_core::serde_json::to_value(AgentFilter::default()).expect("default"),
            app_core::serde_json::json!({"project": null, "idle": null}),
            "缺省 = 不过滤"
        );

        let info = AgentInfo {
            id: "/p\u{1f}p/pi-1".to_string(),
            name: "p/pi-1".to_string(),
            project: Some("project:///p".to_string()),
        };
        let value = app_core::serde_json::to_value(&info).expect("serialize");
        assert_eq!(value["name"], app_core::serde_json::json!("p/pi-1"));
        assert_eq!(value["id"], app_core::serde_json::json!("/p\u{1f}p/pi-1"));
        assert_eq!(
            value["project"],
            app_core::serde_json::json!("project:///p")
        );
        let text = format!("{info:?}");
        assert!(text.contains("p/pi-1"), "Debug 面可读: {text}");
    }

    /// change `add-agent-rename` D5: `QueryAgents` 报有效展示名（自定义优先，
    /// 未设置回落自动名），复合身份逐字不变。
    #[test]
    fn query_agents_reports_custom_display_name() {
        let script = Arc::new(Mutex::new(StubScript::default()));
        let mut svc = rig(Arc::clone(&script));
        let id = svc.insert_session(
            "p/pi-1".to_string(),
            PathBuf::from("/p"),
            Box::new(StubSession::new(Arc::clone(&script))),
        );
        {
            let h = svc.sessions.iter_mut().find(|h| h.id == id).expect("行在");
            h.status = SessionStatus::Running;
            h.busy = false;
            h.display_name = Some("后端重构".into());
        }
        let hits = svc.core_query(&AgentFilter {
            project: Some(project_node_id(std::path::Path::new("/p"))),
            idle: Some(true),
        });
        assert_eq!(hits.len(), 1, "命中该 idle 会话");
        assert_eq!(hits[0].name, "后端重构", "自定义显示名优先");
        assert_eq!(
            hits[0].id,
            composite_id(std::path::Path::new("/p"), "p/pi-1"),
            "复合身份逐字不变"
        );
    }

    /// change add-handoff-to-implement 3.2 (spec: Idle sessions of a
    /// project are queryable)：只命中**同 project 的 idle** 会话（busy /
    /// Starting / Exited / 他 project 全排除），载荷 = 复合 id + 展示名，
    /// 且**读不扰动**（零投影推送、零控制操作）。
    #[test]
    fn query_agents_matches_only_idle_sessions_of_the_named_project() {
        let script = Arc::new(Mutex::new(StubScript::default()));
        let mut svc = rig(Arc::clone(&script));
        let insert = |svc: &mut AgentService, name: &str, root: &str| {
            svc.insert_session(
                name.to_string(),
                PathBuf::from(root),
                Box::new(StubSession::new(Arc::clone(&script))),
            )
        };
        let idle_p = insert(&mut svc, "p/pi-1", "/p");
        let busy_p = insert(&mut svc, "p/pi-2", "/p");
        let start_p = insert(&mut svc, "p/pi-3", "/p");
        let exit_p = insert(&mut svc, "p/pi-4", "/p");
        let idle_q = insert(&mut svc, "q/pi-1", "/q");
        // 桩共享同一剧本 → 状态/活动位是行自己的快照，插入后按行直置。
        let set = |svc: &mut AgentService, id, status, busy| {
            let h = svc.sessions.iter_mut().find(|h| h.id == id).expect("行在");
            h.status = status;
            h.busy = busy;
        };
        set(&mut svc, idle_p, SessionStatus::Running, false);
        set(&mut svc, busy_p, SessionStatus::Running, true);
        set(&mut svc, start_p, SessionStatus::Starting, false);
        set(&mut svc, exit_p, SessionStatus::Exited, false);
        set(&mut svc, idle_q, SessionStatus::Running, false);

        // 读不扰动：推口记录器见证查询零投影；剧本见证零控制操作。
        let got = recorder();
        watch(&svc, &got);
        let pushes = views(&got).len();
        let quits_before = script.lock().expect("script").quits.len();
        let active_before = svc.active();
        let view_before = svc.session_view();

        let hits = svc.core_query(&AgentFilter {
            project: Some(project_node_id(std::path::Path::new("/p"))),
            idle: Some(true),
        });
        assert_eq!(hits.len(), 1, "只命中同 project 的 idle 会话: {hits:?}");
        assert_eq!(hits[0].name, "p/pi-1", "展示名");
        assert_eq!(
            hits[0].project,
            Some(project_node_id(std::path::Path::new("/p"))),
            "载荷携带归属 project 节点 id"
        );
        // 复合 id = 书信 from.id 同串（重建比较命中该会话 —— spec: A
        // forwarded-to identity routes like a sender identity）。
        let expected = composite_id(std::path::Path::new("/p"), "p/pi-1");
        assert_eq!(hits[0].id, expected, "复合 id 同串");
        let view = svc.session_view();
        assert!(
            view.sessions
                .iter()
                .find(|s| composite_id(s.working_dir(), &s.name) == hits[0].id)
                .is_some_and(|s| s.id == idle_p),
            "像 sender id 一样路由命中"
        );

        // 读不扰动：零投影推送、零控制操作、active/行快照原样。
        assert_eq!(views(&got).len(), pushes, "查询零状态变化（零推送）");
        assert_eq!(
            script.lock().expect("script").quits.len(),
            quits_before,
            "查询不触发控制操作"
        );
        assert_eq!(svc.active(), active_before, "查询不动 active");
        assert_eq!(svc.session_view().sessions, view_before.sessions, "行原样");

        // 只滤 project（不滤 idle）→ 同 project 全部四行。
        let all_p = svc.core_query(&AgentFilter {
            project: Some(project_node_id(std::path::Path::new("/p"))),
            idle: None,
        });
        assert_eq!(all_p.len(), 4, "{all_p:?}");
        // 只滤 idle（不滤 project）→ 两个 project 的 idle 会话。
        let idle_all = svc.core_query(&AgentFilter {
            project: None,
            idle: Some(true),
        });
        assert_eq!(idle_all.len(), 2, "{idle_all:?}");
        assert!(idle_all.iter().any(|a| a.name == "q/pi-1"), "{idle_all:?}");
        let p = idle_all.iter().find(|a| a.name == "p/pi-1").expect("p 在");
        let q = idle_all.iter().find(|a| a.name == "q/pi-1").expect("q 在");
        assert_eq!(p.project, Some(project_node_id(std::path::Path::new("/p"))));
        assert_eq!(q.project, Some(project_node_id(std::path::Path::new("/q"))));
        assert_ne!(p.project, q.project, "不同 project 各自携带归属");
        // 他 project 不混入。
        assert!(
            !hits.iter().any(|a| a.name.starts_with("q/")),
            "他 project 排除"
        );
        assert!(!all_p.iter().any(|a| a.name == "q/pi-1"), "他 project 排除");
        let _ = idle_q;
    }

    /// change add-handoff-to-implement 3.4（design D10 / spec: Worktree
    /// sessions of the same project match）；change
    /// `iterate-handoff-forward-dialog` D1：改为按**创建时记录的归属
    /// project** 匹配 —— worktree 会话创建时记属主 project，查询不再带
    /// worktree 路径；他 project / busy 仍排除。
    #[test]
    fn query_agents_includes_worktree_sessions_of_the_same_project() {
        let script = Arc::new(Mutex::new(StubScript::default()));
        let mut svc = rig(Arc::clone(&script));
        let insert = |svc: &mut AgentService, name: &str, root: &str| {
            svc.insert_session(
                name.to_string(),
                PathBuf::from(root),
                Box::new(StubSession::new(Arc::clone(&script))),
            )
        };
        let root_p = insert(&mut svc, "proj/pi-1", "/ws/proj");
        let wt_path = PathBuf::from("/ws/.balabala.worktrees/feat");
        let root_wt = svc.insert_session_at(
            "feat/pi-1".to_string(),
            SessionLocation {
                solution: Some("solution://s".into()),
                project: project_node_id(std::path::Path::new("/ws/proj")),
                worktree: Some(wt_path.clone()),
                working_dir: wt_path.clone(),
            },
            Box::new(StubSession::new(Arc::clone(&script))),
        );
        let busy_wt = svc.insert_session_at(
            "feat/pi-2".to_string(),
            SessionLocation {
                solution: Some("solution://s".into()),
                project: project_node_id(std::path::Path::new("/ws/proj")),
                worktree: Some(wt_path.clone()),
                working_dir: wt_path.clone(),
            },
            Box::new(StubSession::new(Arc::clone(&script))),
        );
        let other = insert(&mut svc, "other/pi-1", "/ws/other");
        let set = |svc: &mut AgentService, id, status, busy| {
            let h = svc.sessions.iter_mut().find(|h| h.id == id).expect("行在");
            h.status = status;
            h.busy = busy;
        };
        set(&mut svc, root_p, SessionStatus::Running, false);
        set(&mut svc, root_wt, SessionStatus::Running, false);
        set(&mut svc, busy_wt, SessionStatus::Running, true); // 忙的 wt 会话
        set(&mut svc, other, SessionStatus::Running, false); // 他 project

        let names = |filter: AgentFilter| -> Vec<String> {
            svc.core_query(&filter)
                .into_iter()
                .map(|a| a.name)
                .collect()
        };

        // 按 project 归属 → 根会话 + wt 会话，忙 wt / 他 project 排除
        let hits = names(AgentFilter {
            project: Some(project_node_id(std::path::Path::new("/ws/proj"))),
            idle: Some(true),
        });
        assert_eq!(
            hits,
            vec!["proj/pi-1".to_string(), "feat/pi-1".to_string()],
            "同 project 的 wt 会话命中, 忙 wt / 他 project 排除: {hits:?}"
        );
        // 复合 id 仍与书信 from.id 同串（wt 会话走它自己的工作目录）。
        let info = svc
            .core_query(&AgentFilter {
                project: Some(project_node_id(std::path::Path::new("/ws/proj"))),
                idle: Some(true),
            })
            .into_iter()
            .find(|a| a.name == "feat/pi-1")
            .expect("wt 会话在命中集");
        assert_eq!(
            info.id,
            composite_id(&wt_path, "feat/pi-1"),
            "wt 会话的复合 id 用它自己的 root"
        );
        assert_eq!(
            info.project,
            Some(project_node_id(std::path::Path::new("/ws/proj"))),
            "wt 会话携带属主 project（非 worktree 路径）"
        );

        // 不过滤 project → 全部 idle。
        let unfiltered = names(AgentFilter {
            project: None,
            idle: Some(true),
        });
        assert_eq!(unfiltered.len(), 3, "{unfiltered:?}");
        let other_info = svc
            .core_query(&AgentFilter {
                project: None,
                idle: Some(true),
            })
            .into_iter()
            .find(|a| a.name == "other/pi-1")
            .expect("他 project 会话在");
        assert_eq!(
            other_info.project,
            Some(project_node_id(std::path::Path::new("/ws/other"))),
            "他 project 会话携带自己的归属"
        );

        // 读不扰动。
        assert_eq!(svc.session_view().sessions.len(), 4, "查询零状态变化");
        let _ = (root_p, root_wt);
    }

    #[test]
    fn session_view_carries_full_snapshot_and_active() {
        let script = Arc::new(Mutex::new(StubScript::default()));
        let mut svc = rig(Arc::clone(&script));
        let a = svc.insert_session(
            "pi-1".into(),
            PathBuf::from("/p1"),
            Box::new(StubSession::new(Arc::clone(&script))),
        );
        let b = svc.insert_session(
            "pi-1".into(),
            PathBuf::from("/p2"),
            Box::new(StubSession::new(Arc::clone(&script))),
        );
        svc.active = Some(b);
        let view = svc.session_view();
        assert_eq!(view.sessions.len(), 2, "全量清单");
        assert_eq!(view.active, Some(b), "active 随快照携带");
        assert_eq!(view.sessions[0].name, "pi-1");
        assert_eq!(view.sessions[1].location.working_dir, PathBuf::from("/p2"));
        let _ = a;
    }

    // ---------------- change add-dialog-module task 4.2: dialog 首个使用方 ----------------

    /// 取第一个 `Open` 效果（"发起一行"的观测面）。
    async fn wait_dialog_open(
        dialog: &dialog_subsystem::DialogDomain,
    ) -> (dialog_subsystem::DialogId, dialog_subsystem::DialogSpec) {
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        loop {
            for e in dialog.take_effects() {
                if let dialog_subsystem::Effect::Open { id, spec } = e {
                    return (id, spec);
                }
            }
            assert!(
                std::time::Instant::now() < deadline,
                "开框效果未达 (发起一行失败?)"
            );
            app_core::tokio::time::sleep(std::time::Duration::from_millis(3)).await;
        }
    }

    /// 当前会话展示名清单（投影读口）。
    async fn session_names(agent: &ActorRef<AgentService>) -> Vec<String> {
        agent
            .ask(QueryAgents(AgentFilter::default()))
            .await
            .expect("query ask")
            .into_iter()
            .map(|a| a.name)
            .collect()
    }

    /// 起 dialog 域 + 带 dialog 句柄的 agent + 一个会话。
    async fn dialog_rig(
        tag: &str,
    ) -> (
        dialog_subsystem::DialogDomain,
        ActorRef<AgentService>,
        SessionId,
    ) {
        let handle = app_core::tokio::runtime::Handle::current();
        let dialog = dialog_subsystem::DialogDomain::spawn(&handle);
        let script = Arc::new(Mutex::new(StubScript::default()));
        let agent = spawn_service_with(
            &handle,
            || {},
            stub_factory(Arc::clone(&script)),
            Some(Arc::new(dialog.clone())),
            None,
            None,
        )
        .expect("直起 agent");
        let CreateOk(id) = agent
            .ask(Create {
                root: PathBuf::from(format!("/repos/{tag}")),
                template_id: TemplateId::DEFAULT,
                location: SessionLocation::from_working_dir(PathBuf::from(format!("/repos/{tag}"))),
            })
            .await
            .expect("create ask");
        (dialog, agent, id)
    }

    /// task 4.2 验证：发起一行（Confirm 框, default = `false`）→ 人工确认
    /// → 回执臂对账命中 → `core_close` 执行（投影摘行）。
    #[app_core::tokio::test(crate = "app_core::tokio", flavor = "multi_thread", worker_threads = 2)]
    async fn begin_close_confirm_then_feedback_closes_session() {
        let (dialog, agent, id) = dialog_rig("confirm").await;
        assert_eq!(session_names(&agent).await.len(), 1, "起点一会话");

        // 发起一行 (design D2: 业务键 + 规格, 簿记/送达全在脚手架内)
        agent
            .tell(AgentMsg::BeginCloseConfirm(id))
            .try_send()
            .expect("tell 受理");
        let (dlg, spec) = wait_dialog_open(&dialog).await;
        match &spec {
            dialog_subsystem::DialogSpec::Confirm { default, title, .. } => {
                assert_eq!(*default, false, "default = 不关 (取消/超时兜底同值)");
                assert_eq!(title, "关闭会话");
            }
            other => panic!("应为 Confirm 框: {other:?}"),
        }

        // 人工确认 → 对账 → 执行
        assert!(
            dialog.answer(dlg, dialog_subsystem::Answer::Confirm(true)),
            "答复受理"
        );
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        loop {
            if session_names(&agent).await.is_empty() {
                break;
            }
            assert!(std::time::Instant::now() < deadline, "确认关闭后会话应摘行");
            app_core::tokio::time::sleep(std::time::Duration::from_millis(3)).await;
        }
    }

    /// task 4.2 验证（取消臂）：`Confirm(false)` —— 用户点取消与超时兜底
    /// **同值同通路**（design D6）—— 对账命中但零动作，会话原样在册。
    #[app_core::tokio::test(crate = "app_core::tokio", flavor = "multi_thread", worker_threads = 2)]
    async fn cancel_or_timeout_confirm_keeps_session() {
        let (dialog, agent, id) = dialog_rig("cancel").await;
        agent
            .tell(AgentMsg::BeginCloseConfirm(id))
            .try_send()
            .expect("tell 受理");
        let (dlg, _spec) = wait_dialog_open(&dialog).await;

        // 取消 = default 值经同一回执
        assert!(
            dialog.answer(dlg, dialog_subsystem::Answer::Confirm(false)),
            "答复受理"
        );
        app_core::tokio::time::sleep(std::time::Duration::from_millis(120)).await;
        assert_eq!(
            session_names(&agent).await.len(),
            1,
            "default 回执零动作, 会话原样在册"
        );

        // 关框效果已落 (弹框已关)
        let mut closed = false;
        for _ in 0..200 {
            if dialog
                .take_effects()
                .iter()
                .any(|e| matches!(e, dialog_subsystem::Effect::Close { id: x } if *x == dlg))
            {
                closed = true;
                break;
            }
            app_core::tokio::time::sleep(std::time::Duration::from_millis(3)).await;
        }
        assert!(closed, "裁决必落 Close 效果");
    }

    // ---------------- change add-agent-rename: 重命名动词 + 输入框回执 ----------------

    /// 3.1：`begin_rename` 发起 Input 框，prefill = 当前有效展示名；未知会话
    /// 不发框（spec: Unknown session is rejected）。
    #[app_core::tokio::test(crate = "app_core::tokio", flavor = "multi_thread", worker_threads = 2)]
    async fn begin_rename_opens_input_prefilled_with_current_display_name() {
        let (dialog, agent, id) = dialog_rig("rename-open").await;
        let current = session_names(&agent).await.remove(0);

        agent
            .tell(AgentMsg::BeginRename(id))
            .try_send()
            .expect("tell 受理");
        let (dlg, spec) = wait_dialog_open(&dialog).await;
        match &spec {
            dialog_subsystem::DialogSpec::Input { title, prefill, .. } => {
                assert_eq!(title, "重命名会话");
                assert_eq!(prefill, &current, "prefill = 当前有效展示名");
            }
            other => panic!("应为 Input 框: {other:?}"),
        }

        // 未知会话：不发起任何弹框
        agent
            .tell(AgentMsg::BeginRename(SessionId(999)))
            .try_send()
            .expect("tell 受理");
        app_core::tokio::time::sleep(std::time::Duration::from_millis(80)).await;
        let effs = dialog.take_effects();
        assert!(
            !effs
                .iter()
                .any(|e| matches!(e, dialog_subsystem::Effect::Open { .. })),
            "未知会话不发框: {effs:?}"
        );

        // 收尾：取消当前框
        assert!(dialog.answer(
            dlg,
            dialog_subsystem::Answer::Input {
                decision: InputDecision::Cancel,
                value: None,
            }
        ));
    }

    /// 3.2：确认（trim 非空）写显示名并发布投影；复合身份不变；再次发起
    /// prefill 已是新名；取消零动作（spec: Confirming sets the display name /
    /// Cancelling or timing out leaves the name unchanged）。
    #[app_core::tokio::test(crate = "app_core::tokio", flavor = "multi_thread", worker_threads = 2)]
    async fn rename_confirm_sets_display_name_and_cancel_is_noop() {
        let (dialog, agent, id) = dialog_rig("rename-confirm").await;
        let before = agent
            .ask(QueryAgents(AgentFilter::default()))
            .await
            .expect("query ask");

        agent
            .tell(AgentMsg::BeginRename(id))
            .try_send()
            .expect("tell 受理");
        let (dlg, _spec) = wait_dialog_open(&dialog).await;
        assert!(dialog.answer(
            dlg,
            dialog_subsystem::Answer::Input {
                decision: InputDecision::Confirm,
                value: Some("  后端重构  ".into()),
            }
        ));

        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        loop {
            if session_names(&agent).await == vec!["后端重构".to_string()] {
                break;
            }
            assert!(
                std::time::Instant::now() < deadline,
                "确认后显示名应更新（trim）"
            );
            app_core::tokio::time::sleep(std::time::Duration::from_millis(3)).await;
        }
        let after = agent
            .ask(QueryAgents(AgentFilter::default()))
            .await
            .expect("query ask");
        assert_eq!(after[0].id, before[0].id, "复合身份逐字不变");

        // 再次发起：prefill 已是新名；取消回 {Cancel, None} 零动作
        agent
            .tell(AgentMsg::BeginRename(id))
            .try_send()
            .expect("tell 受理");
        let (dlg, spec) = wait_dialog_open(&dialog).await;
        match &spec {
            dialog_subsystem::DialogSpec::Input { prefill, .. } => {
                assert_eq!(prefill, "后端重构", "prefill = 当前自定义显示名");
            }
            other => panic!("应为 Input 框: {other:?}"),
        }
        assert!(dialog.answer(
            dlg,
            dialog_subsystem::Answer::Input {
                decision: InputDecision::Cancel,
                value: None,
            }
        ));
        app_core::tokio::time::sleep(std::time::Duration::from_millis(120)).await;
        assert_eq!(
            session_names(&agent).await,
            vec!["后端重构".to_string()],
            "取消零动作, 显示名不变"
        );
    }

    /// 3.2：确认空文本（空白）→ 清除自定义显示名，回落自动名（spec:
    /// Confirming an empty text clears the custom name）。
    #[app_core::tokio::test(crate = "app_core::tokio", flavor = "multi_thread", worker_threads = 2)]
    async fn rename_empty_confirm_clears_display_name_to_auto_name() {
        let (dialog, agent, id) = dialog_rig("rename-clear").await;
        let auto = session_names(&agent).await.remove(0);

        agent
            .tell(AgentMsg::BeginRename(id))
            .try_send()
            .expect("tell 受理");
        let (dlg, _spec) = wait_dialog_open(&dialog).await;
        assert!(dialog.answer(
            dlg,
            dialog_subsystem::Answer::Input {
                decision: InputDecision::Confirm,
                value: Some("自定义名".into()),
            }
        ));
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        loop {
            if session_names(&agent).await == vec!["自定义名".to_string()] {
                break;
            }
            assert!(std::time::Instant::now() < deadline, "自定义名应生效");
            app_core::tokio::time::sleep(std::time::Duration::from_millis(3)).await;
        }

        agent
            .tell(AgentMsg::BeginRename(id))
            .try_send()
            .expect("tell 受理");
        let (dlg, _spec) = wait_dialog_open(&dialog).await;
        assert!(dialog.answer(
            dlg,
            dialog_subsystem::Answer::Input {
                decision: InputDecision::Confirm,
                value: Some("   ".into()),
            }
        ));
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        loop {
            if session_names(&agent).await == vec![auto.clone()] {
                break;
            }
            assert!(
                std::time::Instant::now() < deadline,
                "空确认应清回自动名 {auto:?}"
            );
            app_core::tokio::time::sleep(std::time::Duration::from_millis(3)).await;
        }
    }

    /// 3.2：对未知会话执行改名只报错、零动作（不发布脏数据）。
    #[test]
    fn core_rename_unknown_session_is_zero_action() {
        let script = Arc::new(Mutex::new(StubScript::default()));
        let mut svc = rig(Arc::clone(&script));
        assert!(svc.core_rename(SessionId(99), Some("x".into())).is_err());
        assert!(svc.session_view().sessions.is_empty(), "零状态变化");
    }

    /// change fix-resume-list-cwd-scope (task 1.3): 注入源与 spawn 同源 ——
    /// `core_create` 的 root 逐字下行工厂 (`LaunchOpts.root` = spawn cwd)
    /// 且逐字发布 (`SessionInfo.location.working_dir` = app 侧注入值), 非
    /// 规范形态不 canon 化; 两侧与调用入参逐字相等。
    #[test]
    fn create_publishes_project_root_verbatim() {
        let raw = PathBuf::from("/a/b/../b/");
        let seen: Arc<Mutex<Option<PathBuf>>> = Arc::new(Mutex::new(None));
        let script = Arc::new(Mutex::new(StubScript::default()));
        let capture = Arc::clone(&seen);
        let factory: SessionFactory = Arc::new(move |_name, opts| {
            *capture.lock().expect("capture") = Some(opts.root.clone());
            Ok(Box::new(StubSession::new(Arc::clone(&script))) as Box<dyn SessionIo>)
        });
        let mut svc = AgentService::with_session_factory(factory);
        let id = svc
            .core_create(
                raw.clone(),
                TemplateId::DEFAULT,
                SessionLocation::from_working_dir(raw.clone()),
                Vec::new(),
            )
            .expect("create")
            .0;
        let view = svc.session_view();
        let info = view
            .sessions
            .iter()
            .find(|s| s.id == id)
            .expect("投影含新会话");
        assert_eq!(
            info.location.working_dir, raw,
            "投影 location.working_dir 逐字 (不 canon)"
        );
        assert_eq!(
            seen.lock().expect("capture").as_ref(),
            Some(&raw),
            "LaunchOpts.root 逐字 (spawn cwd 同源)"
        );
    }

    /// change iterate-handoff-forward-dialog 1.2：创建时记录的归属位置三种
    /// 形态（project 根 / worktree / 无工作区上下文）+ 关闭即消失。
    #[test]
    fn create_records_location_and_close_discards_it() {
        let script = Arc::new(Mutex::new(StubScript::default()));
        let make = |svc: &mut AgentService, root: &str, loc: SessionLocation| {
            let factory: SessionFactory = {
                let script = Arc::clone(&script);
                Arc::new(move |_name, _opts| {
                    Ok(Box::new(StubSession::new(Arc::clone(&script))) as Box<dyn SessionIo>)
                })
            };
            svc.factory = factory;
            let info = svc
                .core_create(PathBuf::from(root), TemplateId::DEFAULT, loc, Vec::new())
                .expect("create")
                .0;
            let view = svc.session_view();
            view.sessions
                .iter()
                .find(|s| s.id == info)
                .cloned()
                .expect("投影含新会话")
        };

        // 1) project 根（工作区上下文）
        let mut svc = rig(Arc::clone(&script));
        let proj = make(
            &mut svc,
            "/p",
            SessionLocation {
                solution: Some("solution://s".into()),
                project: "project:///p".into(),
                worktree: None,
                working_dir: PathBuf::from("/p"),
            },
        );
        assert_eq!(proj.location.solution.as_deref(), Some("solution://s"));
        assert_eq!(proj.location.project, "project:///p");
        assert_eq!(proj.location.worktree, None);
        assert_eq!(proj.location.working_dir, PathBuf::from("/p"));

        // 2) worktree
        let wt = PathBuf::from("/p/.balabala.worktrees/feat");
        let wt_info = make(
            &mut svc,
            wt.to_string_lossy().as_ref(),
            SessionLocation {
                solution: Some("solution://s".into()),
                project: "project:///p".into(),
                worktree: Some(wt.clone()),
                working_dir: wt.clone(),
            },
        );
        assert_eq!(
            wt_info.location.project, "project:///p",
            "归属仍是 project 根"
        );
        assert_eq!(wt_info.location.worktree.as_deref(), Some(wt.as_path()));
        assert_eq!(wt_info.location.working_dir, wt);

        // 3) 无工作区上下文（缺省回落 project_node_id(root)）
        let bare = make(
            &mut svc,
            "/bare",
            SessionLocation::from_working_dir(PathBuf::from("/bare")),
        );
        assert_eq!(bare.location.solution, None);
        assert_eq!(bare.location.worktree, None);
        assert_eq!(bare.location.project, "project:///bare");

        // 关闭即消失（location 随会话生命周期，不复用）
        svc.core_close(wt_info.id).expect("close");
        let after = svc.session_view();
        assert!(
            !after.sessions.iter().any(|s| s.id == wt_info.id),
            "关闭后 location 随会话消失"
        );
        assert!(
            after.sessions.iter().any(|s| s.id == proj.id),
            "其他会话不受影响"
        );
    }
    // ---------------- change add-agent-templates: 模板存储 / 校验 / 持久化 ----------------

    fn temp_dir(tag: &str) -> PathBuf {
        let n = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir =
            std::env::temp_dir().join(format!("agent-templates-{tag}-{}-{n}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("temp dir");
        dir
    }

    fn draft(name: &str) -> TemplateDraft {
        let mut tools = crate::contract::ToolSwitches::default();
        tools.read = true;
        TemplateDraft::new(name, TemplateKind::Explorer, "be brief", tools, false)
    }

    #[test]
    fn template_store_fresh_workspace_round_trip_and_id_preservation() {
        let script = Arc::new(Mutex::new(StubScript::default()));
        let mut svc = rig(Arc::clone(&script));
        let snap = svc.templates_snapshot();
        assert_eq!(snap.templates.len(), 1, "fresh 只有 Default");
        assert_eq!(snap.templates[0].id, TemplateId::DEFAULT);
        assert!(snap.templates[0].read_only);

        let err = svc
            .core_save_template(draft("Reader"))
            .expect_err("无工作区拒绝");
        assert!(err.0.contains("workspace"), "原因点名: {}", err.0);
        assert_eq!(svc.templates_snapshot().templates.len(), 1, "拒绝不变");

        let ws = temp_dir("bind");
        svc.core_bind_workspace(ws.clone()).expect("bind ok");
        assert_eq!(
            svc.templates_snapshot().templates.len(),
            1,
            "空目录 Default"
        );

        let saved = svc.core_save_template(draft("Reader")).expect("save ok");
        assert_eq!(saved.id, TemplateId(1), "create 分配新 id");
        assert!(!saved.read_only);
        let path = app_core::config::path(&ws, "agent");
        let text = std::fs::read_to_string(&path).expect("file created");
        assert!(!text.contains("\"Default\""), "Default 永不落盘: {text}");
        let on_disk: Vec<AgentTemplate> = app_core::config::load(&path).expect("valid envelope");
        assert_eq!(on_disk.len(), 1);
        assert_eq!(on_disk[0].name, "Reader");

        let renamed = svc
            .core_save_template(draft("Reader Renamed").with_id(Some(TemplateId(1))))
            .expect("update ok");
        assert_eq!(renamed.id, TemplateId(1), "更新保留 id");
        assert_eq!(renamed.name, "Reader Renamed");

        let mut svc2 = rig(Arc::new(Mutex::new(StubScript::default())));
        svc2.core_bind_workspace(ws.clone()).expect("rebind");
        let snap = svc2.templates_snapshot();
        assert_eq!(snap.templates.len(), 2, "Default + 1 custom");
        assert_eq!(snap.templates[0].id, TemplateId::DEFAULT);
        assert_eq!(snap.templates[1].id, TemplateId(1));
        assert_eq!(snap.templates[1].name, "Reader Renamed");
        assert_eq!(snap.templates[1].system_prompt, "be brief");
        assert!(!snap.templates[1].trusted);
        assert_eq!(snap.templates[1].tools.allowlist(), vec!["read"]);
        let _ = std::fs::remove_dir_all(&ws);
    }

    #[test]
    fn template_validation_rejects_invalid_names_and_default_edits() {
        let ws = temp_dir("validate");
        let mut svc = rig(Arc::new(Mutex::new(StubScript::default())));
        svc.core_bind_workspace(ws.clone()).expect("bind");
        let first = svc.core_save_template(draft("Reader")).expect("save");
        let before = svc.templates_snapshot();

        let e = svc.core_save_template(draft("   ")).expect_err("空名");
        assert!(e.0.contains("empty"), "{}", e.0);
        let e = svc
            .core_save_template(draft(" Default "))
            .expect_err("Default 名");
        assert!(e.0.contains("Default"), "{}", e.0);
        let e = svc.core_save_template(draft(" Reader ")).expect_err("重名");
        assert!(e.0.contains("duplicate"), "{}", e.0);
        let e = svc
            .core_save_template(draft("x").with_id(Some(TemplateId::DEFAULT)))
            .expect_err("Default 只读");
        assert!(e.0.contains("read-only"), "{}", e.0);
        let e = svc
            .core_delete_template(TemplateId::DEFAULT)
            .expect_err("Default 不可删");
        assert!(e.0.contains("read-only"), "{}", e.0);
        let e = svc
            .core_save_template(draft("x").with_id(Some(TemplateId(99))))
            .expect_err("未知模板");
        assert!(e.0.contains("no such"), "{}", e.0);
        let e = svc
            .core_delete_template(TemplateId(99))
            .expect_err("未知删除");
        assert!(e.0.contains("no such"), "{}", e.0);

        let after = svc.templates_snapshot();
        assert_eq!(before, after, "所有拒绝不改状态");
        let on_disk: Vec<AgentTemplate> =
            app_core::config::load(&app_core::config::path(&ws, "agent")).expect("file");
        assert_eq!(on_disk.len(), 1);
        assert_eq!(on_disk[0].id, first.id);

        let script = Arc::new(Mutex::new(StubScript::default()));
        let mut svc = rig(Arc::clone(&script));
        svc.core_bind_workspace(ws.clone()).expect("bind2");
        let sid = svc
            .core_create(
                PathBuf::from("/p-tpl"),
                TemplateId(1),
                SessionLocation::from_working_dir(PathBuf::from("/p-tpl")),
                Vec::new(),
            )
            .expect("create from template")
            .0;
        svc.core_delete_template(TemplateId(1)).expect("delete ok");
        assert!(
            svc.session_status(sid).is_some(),
            "删除模板不影响运行中会话"
        );
        assert_eq!(svc.templates_snapshot().templates.len(), 1, "模板已消失");
        let _ = std::fs::remove_dir_all(&ws);
    }

    #[test]
    fn template_store_falls_back_on_corrupt_unknown_version_and_semantic_invalid() {
        let ws = temp_dir("fallback");
        let path = app_core::config::path(&ws, "agent");
        let mut svc = rig(Arc::new(Mutex::new(StubScript::default())));

        std::fs::write(&path, "{oops").unwrap();
        svc.core_bind_workspace(ws.clone()).expect("bind 不阻断");
        assert_eq!(
            svc.templates_snapshot().templates.len(),
            1,
            "坏 JSON → Default-only"
        );

        std::fs::write(&path, r#"{"version": 99, "value": []}"#).unwrap();
        svc.core_bind_workspace(ws.clone()).expect("bind 不阻断");
        assert_eq!(
            svc.templates_snapshot().templates.len(),
            1,
            "未知版本 → Default-only"
        );

        let good = vec![AgentTemplate {
            id: TemplateId(1),
            name: "Dup".into(),
            kind: TemplateKind::Explorer,
            system_prompt: String::new(),
            tools: crate::template::ToolSwitches::default(),
            trusted: false,
        }];
        app_core::config::save(&path, &good).unwrap();
        svc.core_bind_workspace(ws.clone()).expect("bind 不阻断");
        assert_eq!(svc.templates_snapshot().templates.len(), 2, "合法语义保留");

        let invalid = vec![AgentTemplate {
            id: TemplateId::DEFAULT,
            name: "Sneaky".into(),
            kind: TemplateKind::Explorer,
            system_prompt: String::new(),
            tools: crate::template::ToolSwitches::default(),
            trusted: false,
        }];
        app_core::config::save(&path, &invalid).unwrap();
        svc.core_bind_workspace(ws.clone()).expect("bind 不阻断");
        assert_eq!(
            svc.templates_snapshot().templates.len(),
            1,
            "语义非法 → Default-only"
        );
        let _ = std::fs::remove_dir_all(&ws);
    }

    #[test]
    fn template_write_failure_keeps_memory_and_reports() {
        let base = temp_dir("write-fail");
        let missing = base.join("not-created-yet");
        let mut svc = rig(Arc::new(Mutex::new(StubScript::default())));
        svc.core_bind_workspace(missing.clone())
            .expect("bind missing dir");
        let err = svc
            .core_save_template(draft("Keep Me"))
            .expect_err("写失败必须报错");
        assert!(err.0.contains("write"), "失败点名写操作: {}", err.0);
        let snap = svc.templates_snapshot();
        assert_eq!(snap.templates.len(), 2, "内存变更保留");
        assert_eq!(snap.templates[1].name, "Keep Me");
        assert!(
            !app_core::config::path(&missing, "agent").exists(),
            "文件未写出"
        );
        let _ = std::fs::remove_dir_all(&base);
    }

    // ---------------- change add-agent-templates: 模板选择框（task 4.2） ----------------

    async fn picker_rig(
        tag: &str,
    ) -> (
        dialog_subsystem::DialogDomain,
        ActorRef<AgentService>,
        Arc<Mutex<StubScript>>,
        PathBuf,
        PathBuf,
    ) {
        let handle = app_core::tokio::runtime::Handle::current();
        let dialog = dialog_subsystem::DialogDomain::spawn(&handle);
        let script = Arc::new(Mutex::new(StubScript::default()));
        let agent = spawn_service_with(
            &handle,
            || {},
            stub_factory(Arc::clone(&script)),
            Some(Arc::new(dialog.clone())),
            None,
            None,
        )
        .expect("agent");
        let ws = temp_dir(&format!("picker-ws-{tag}"));
        agent.ask(BindWorkspace(ws.clone())).await.expect("bind ok");
        let root = std::env::temp_dir().join(format!("picker-{tag}-{}", std::process::id()));
        (dialog, agent, script, ws, root)
    }

    #[app_core::tokio::test(crate = "app_core::tokio", flavor = "multi_thread", worker_threads = 2)]
    async fn create_picker_lists_default_first_and_confirm_creates_with_chosen_template() {
        let (dialog, agent, script, ws, root) = picker_rig("confirm").await;
        let a = agent
            .ask(SaveTemplate(draft("Reader")))
            .await
            .expect("save ok");
        let _b = agent
            .ask(SaveTemplate(draft("Reviewer")))
            .await
            .expect("save ok2");

        let loc = SessionLocation::from_working_dir(root.clone());
        agent
            .tell(AgentMsg::BeginCreate(loc))
            .try_send()
            .expect("begin create");
        let (dlg, spec) = wait_dialog_open(&dialog).await;
        match &spec {
            dialog_subsystem::DialogSpec::Select { options, .. } => {
                let ids: Vec<&str> = options.iter().map(|o| o.id.as_str()).collect();
                assert_eq!(ids, vec!["0", "1", "2"], "Default 居首后按存储序");
                assert_eq!(options[0].label, "Default");
                assert_eq!(options[1].label, "Reader");
            }
            other => panic!("应为 Select 框: {other:?}"),
        }
        assert!(dialog.answer(
            dlg,
            dialog_subsystem::Answer::Select {
                decision: dialog_subsystem::InputDecision::Confirm,
                id: Some(a.id.0.to_string()),
            }
        ));
        let deadline = std::time::Instant::now() + Duration::from_secs(5);
        loop {
            if session_names(&agent).await.len() == 1 {
                break;
            }
            assert!(std::time::Instant::now() < deadline, "确认后应建会话");
            app_core::tokio::time::sleep(Duration::from_millis(5)).await;
        }
        let launches = script.lock().expect("script").launches.clone();
        assert_eq!(launches.len(), 1);
        assert_eq!(launches[0].system_prompt, "be brief");
        assert!(!launches[0].trusted);
        assert_eq!(launches[0].tools.allowlist(), vec!["read"]);
        let _ = std::fs::remove_dir_all(&ws);
    }

    #[app_core::tokio::test(crate = "app_core::tokio", flavor = "multi_thread", worker_threads = 2)]
    async fn create_picker_cancel_and_timeout_change_nothing() {
        let (dialog, agent, _script, ws, root) = picker_rig("cancel").await;
        agent
            .tell(AgentMsg::BeginCreate(SessionLocation::from_working_dir(
                root.clone(),
            )))
            .try_send()
            .expect("begin create");
        let (dlg, _spec) = wait_dialog_open(&dialog).await;
        assert!(dialog.answer(
            dlg,
            dialog_subsystem::Answer::Select {
                decision: dialog_subsystem::InputDecision::Cancel,
                id: None,
            }
        ));
        app_core::tokio::time::sleep(Duration::from_millis(120)).await;
        assert!(session_names(&agent).await.is_empty(), "取消不建会话");

        agent
            .tell(AgentMsg::BeginCreate(SessionLocation::from_working_dir(
                root.clone(),
            )))
            .try_send()
            .expect("begin create");
        let (_dlg2, _spec2) = wait_dialog_open(&dialog).await;
        let deadline = std::time::Instant::now() + Duration::from_secs(2);
        loop {
            if dialog
                .peek_effects()
                .iter()
                .any(|e| matches!(e, dialog_subsystem::Effect::Close { .. }))
            {
                break;
            }
            assert!(std::time::Instant::now() < deadline, "选择框应超时关闭");
            app_core::tokio::time::sleep(Duration::from_millis(10)).await;
        }
        app_core::tokio::time::sleep(Duration::from_millis(50)).await;
        assert!(session_names(&agent).await.is_empty(), "超时不建会话");
        let _ = std::fs::remove_dir_all(&ws);
    }

    #[app_core::tokio::test(crate = "app_core::tokio", flavor = "multi_thread", worker_threads = 2)]
    async fn create_picker_deleted_template_fails_with_notice() {
        let (dialog, agent, _script, ws, root) = picker_rig("deleted").await;
        let saved = agent
            .ask(SaveTemplate(draft("Doomed")))
            .await
            .expect("save ok");
        agent
            .tell(AgentMsg::BeginCreate(SessionLocation::from_working_dir(
                root.clone(),
            )))
            .try_send()
            .expect("begin create");
        let (dlg, _spec) = wait_dialog_open(&dialog).await;
        agent
            .ask(DeleteTemplate(saved.id))
            .await
            .expect("delete ok");
        assert!(dialog.answer(
            dlg,
            dialog_subsystem::Answer::Select {
                decision: dialog_subsystem::InputDecision::Confirm,
                id: Some(saved.id.0.to_string()),
            }
        ));
        let deadline = std::time::Instant::now() + Duration::from_secs(5);
        let mut saw_notice = None;
        while std::time::Instant::now() < deadline {
            for e in dialog.take_effects() {
                if let dialog_subsystem::Effect::Open {
                    spec: dialog_subsystem::DialogSpec::NoticeError { message, .. },
                    ..
                } = e
                {
                    saw_notice = Some(message);
                }
            }
            if saw_notice.is_some() {
                break;
            }
            app_core::tokio::time::sleep(Duration::from_millis(5)).await;
        }
        let msg = saw_notice.expect("失败 notice 必须上浮");
        assert!(
            msg.contains("创建会话失败") && msg.contains("template"),
            "notice 点名操作与原因: {msg}"
        );
        assert!(session_names(&agent).await.is_empty(), "无会话行");
        let _ = std::fs::remove_dir_all(&ws);
    }

    // ---- change add-workspace-skills-injection 3.2：skill 目录随建会话下行 ----

    struct StubSkills(Vec<PathBuf>);

    impl WorkspaceSkillsPort for StubSkills {
        fn skill_dirs(&self) -> app_core::contract::PortFuture<Vec<PathBuf>> {
            let dirs = self.0.clone();
            Box::pin(async move { dirs })
        }
    }

    /// 3.2：`Create` 先 await workspace 端口，返回的 skill 目录写入
    /// `LaunchOpts.recipe.skill_dirs`。
    #[app_core::tokio::test(crate = "app_core::tokio", flavor = "multi_thread", worker_threads = 2)]
    async fn create_injects_workspace_skill_dirs_into_recipe() {
        let seen: Arc<Mutex<Option<Vec<PathBuf>>>> = Arc::new(Mutex::new(None));
        let script = Arc::new(Mutex::new(StubScript::default()));
        let capture = Arc::clone(&seen);
        let factory: SessionFactory = Arc::new(move |_name, opts| {
            *capture.lock().expect("capture") = Some(opts.recipe.skill_dirs.clone());
            Ok(Box::new(StubSession::new(Arc::clone(&script))) as Box<dyn SessionIo>)
        });
        let skill_dir = PathBuf::from("/ws/Skills");
        let handle = app_core::tokio::runtime::Handle::current();
        let agent = spawn_service_with(
            &handle,
            || {},
            factory,
            None,
            Some(Arc::new(StubSkills(vec![skill_dir.clone()]))),
            None,
        )
        .expect("直起 agent");
        let root = PathBuf::from("/repos/skills");
        agent
            .ask(Create {
                root: root.clone(),
                template_id: TemplateId::DEFAULT,
                location: SessionLocation::from_working_dir(root),
            })
            .await
            .expect("create ask");
        assert_eq!(
            seen.lock().expect("capture").as_ref(),
            Some(&vec![skill_dir]),
            "workspace 端口返回的 skill 目录应写进配方"
        );
    }

    /// 3.2：无 workspace 端口（直构测试面）且无 skill 目录 → 空列表，
    /// 建会话不失败。
    #[test]
    fn create_without_skills_has_empty_skill_dirs() {
        let seen: Arc<Mutex<Option<Vec<PathBuf>>>> = Arc::new(Mutex::new(None));
        let script = Arc::new(Mutex::new(StubScript::default()));
        let capture = Arc::clone(&seen);
        let factory: SessionFactory = Arc::new(move |_name, opts| {
            *capture.lock().expect("capture") = Some(opts.recipe.skill_dirs.clone());
            Ok(Box::new(StubSession::new(Arc::clone(&script))) as Box<dyn SessionIo>)
        });
        let mut svc = AgentService::with_session_factory(factory);
        assert!(svc.skills.is_none(), "直构面无端口");
        let root = PathBuf::from("/repos/plain");
        svc.core_create(
            root.clone(),
            TemplateId::DEFAULT,
            SessionLocation::from_working_dir(root),
            Vec::new(),
        )
        .expect("create ok");
        assert_eq!(
            seen.lock().expect("capture").clone(),
            Some(Vec::new()),
            "无 skill → 配方 skill_dirs 为空"
        );
    }
}

/// `AgentServicePort` 适配器（core 端口 trait ← kameo actor 句柄）。
#[derive(Clone)]
pub struct AgentServiceAdapter(pub ActorRef<AgentService>);

impl app_core::contract::agent::AgentServicePort for AgentServiceAdapter {
    fn select(
        &self,
        id: SessionId,
    ) -> app_core::contract::PortFuture<
        app_core::contract::agent::ControlResult<app_core::contract::agent::SelectOk>,
    > {
        let svc = self.0.clone();
        Box::pin(async move {
            match svc.ask(Select(id)).await {
                Ok(ok) => Ok(ok),
                Err(e) => Err(app_core::contract::agent::ControlErr(format!(
                    "ask failed: {e}"
                ))),
            }
        })
    }
    fn create(
        &self,
        root: PathBuf,
        template_id: app_core::contract::agent::TemplateId,
        location: app_core::vocab::SessionLocation,
    ) -> app_core::contract::PortFuture<
        app_core::contract::agent::ControlResult<app_core::contract::agent::CreateOk>,
    > {
        let svc = self.0.clone();
        Box::pin(async move {
            match svc
                .ask(Create {
                    root,
                    template_id,
                    location,
                })
                .await
            {
                Ok(ok) => Ok(ok),
                Err(e) => Err(app_core::contract::agent::ControlErr(format!(
                    "ask failed: {e}"
                ))),
            }
        })
    }
    fn bind_workspace(
        &self,
        dir: PathBuf,
    ) -> app_core::contract::PortFuture<app_core::contract::agent::ControlResult<()>> {
        let svc = self.0.clone();
        Box::pin(async move {
            match svc.ask(BindWorkspace(dir)).await {
                Ok(ok) => Ok(ok),
                Err(e) => Err(app_core::contract::agent::ControlErr(format!(
                    "ask failed: {e}"
                ))),
            }
        })
    }
    fn query_templates(
        &self,
    ) -> app_core::contract::PortFuture<
        app_core::contract::agent::ControlResult<app_core::contract::agent::TemplatesSnapshot>,
    > {
        let svc = self.0.clone();
        Box::pin(async move {
            match svc.ask(QueryTemplates).await {
                Ok(ok) => Ok(ok),
                Err(e) => Err(app_core::contract::agent::ControlErr(format!(
                    "ask failed: {e}"
                ))),
            }
        })
    }
    fn save_template(
        &self,
        draft: app_core::contract::agent::TemplateDraft,
    ) -> app_core::contract::PortFuture<
        app_core::contract::agent::ControlResult<app_core::contract::agent::TemplateView>,
    > {
        let svc = self.0.clone();
        Box::pin(async move {
            match svc.ask(SaveTemplate(draft)).await {
                Ok(ok) => Ok(ok),
                Err(e) => Err(app_core::contract::agent::ControlErr(format!(
                    "ask failed: {e}"
                ))),
            }
        })
    }
    fn delete_template(
        &self,
        id: app_core::contract::agent::TemplateId,
    ) -> app_core::contract::PortFuture<app_core::contract::agent::ControlResult<()>> {
        let svc = self.0.clone();
        Box::pin(async move {
            match svc.ask(DeleteTemplate(id)).await {
                Ok(ok) => Ok(ok),
                Err(e) => Err(app_core::contract::agent::ControlErr(format!(
                    "ask failed: {e}"
                ))),
            }
        })
    }
    fn close(
        &self,
        id: SessionId,
    ) -> app_core::contract::PortFuture<
        app_core::contract::agent::ControlResult<app_core::contract::agent::CloseOk>,
    > {
        let svc = self.0.clone();
        Box::pin(async move {
            match svc.ask(Close(id)).await {
                Ok(ok) => Ok(ok),
                Err(e) => Err(app_core::contract::agent::ControlErr(format!(
                    "ask failed: {e}"
                ))),
            }
        })
    }
    fn quit(
        &self,
        id: SessionId,
    ) -> app_core::contract::PortFuture<
        app_core::contract::agent::ControlResult<app_core::contract::agent::QuitOk>,
    > {
        let svc = self.0.clone();
        Box::pin(async move {
            match svc.ask(Quit(id)).await {
                Ok(ok) => Ok(ok),
                Err(e) => Err(app_core::contract::agent::ControlErr(format!(
                    "ask failed: {e}"
                ))),
            }
        })
    }
    fn is_idle(&self, id: SessionId) -> app_core::contract::PortFuture<Option<bool>> {
        let svc = self.0.clone();
        Box::pin(async move { svc.ask(IsIdle(id)).await.unwrap_or(None) })
    }
    fn query_agents(
        &self,
        filter: app_core::contract::agent::AgentFilter,
    ) -> app_core::contract::PortFuture<Vec<app_core::contract::agent::AgentInfo>> {
        let svc = self.0.clone();
        Box::pin(async move { svc.ask(QueryAgents(filter)).await.unwrap_or_default() })
    }
}

#[cfg(test)]
mod mcp_wiring_tests {
    use super::*;
    use app_core::contract::PortFuture;
    use app_core::contract::mcp::{McpCallResult, McpServicePort, McpSnapshot, McpToolDef};
    use app_core::vocab::SessionId;

    struct StubMcp {
        calls: Mutex<Vec<String>>,
    }

    impl StubMcp {
        fn calls(&self) -> Vec<String> {
            self.calls.lock().expect("calls").clone()
        }
    }

    impl McpServicePort for StubMcp {
        fn attach_session(&self, session: SessionId, template: u64) -> PortFuture<Vec<McpToolDef>> {
            self.calls
                .lock()
                .expect("calls")
                .push(format!("attach:{}:{}", session.0, template));
            Box::pin(async {
                vec![McpToolDef {
                    name: "mcp__blender__execute_code".into(),
                    label: Some("Blender · execute_code".into()),
                    description: "run python".into(),
                    parameters: app_core::serde_json::json!({"type": "object"}),
                }]
            })
        }
        fn detach_session(&self, session: SessionId) -> bool {
            self.calls
                .lock()
                .expect("calls")
                .push(format!("detach:{}", session.0));
            true
        }
        fn call_tool(
            &self,
            _: SessionId,
            _: String,
            _: app_core::serde_json::Value,
        ) -> PortFuture<McpCallResult> {
            Box::pin(async { McpCallResult::ok("x") })
        }
        fn bind_workspace(&self, _: PathBuf) -> bool {
            true
        }
        fn set_templates(&self, _: app_core::contract::mcp::ServerId, _: Vec<u64>) -> bool {
            true
        }
        fn set_enabled(&self, _: app_core::contract::mcp::ServerId, _: bool) -> bool {
            true
        }
        fn grant(&self, _: app_core::contract::mcp::ServerId, _: SessionId) -> bool {
            true
        }
        fn revoke(&self, _: app_core::contract::mcp::ServerId, _: SessionId) -> bool {
            true
        }
        fn reconnect(&self, _: app_core::contract::mcp::ServerId) -> bool {
            true
        }
        fn snapshot(&self) -> PortFuture<McpSnapshot> {
            Box::pin(async { McpSnapshot::default() })
        }
        fn save_server(
            &self,
            _: app_core::contract::mcp::McpServerDraft,
        ) -> PortFuture<Result<(), String>> {
            Box::pin(async { Ok(()) })
        }
        fn remove_server(
            &self,
            _: app_core::contract::mcp::ServerId,
        ) -> PortFuture<Result<(), String>> {
            Box::pin(async { Ok(()) })
        }
        fn probe_transport(
            &self,
            _: app_core::contract::mcp::McpTransportConfig,
        ) -> PortFuture<Result<app_core::contract::mcp::ProbeReport, String>> {
            Box::pin(async { Ok(app_core::contract::mcp::ProbeReport { tool_count: 0 }) })
        }
    }

    #[app_core::tokio::test(crate = "app_core::tokio", flavor = "multi_thread", worker_threads = 2)]
    async fn create_attaches_mcp_and_close_detaches() {
        let script = Arc::new(Mutex::new(crate::testkit::StubScript::default()));
        let seen: Arc<Mutex<Option<(Vec<String>, Vec<String>)>>> = Arc::new(Mutex::new(None));
        let capture = Arc::clone(&seen);
        let factory: crate::session::SessionFactory = Arc::new(move |_name, opts| {
            *capture.lock().expect("capture") = Some((
                opts.recipe.mcp_tools.clone(),
                opts.recipe
                    .mcp_tool_defs
                    .iter()
                    .map(|d| d.name.clone())
                    .collect(),
            ));
            Ok(
                Box::new(crate::testkit::StubSession::new(Arc::clone(&script)))
                    as Box<dyn crate::session::SessionIo>,
            )
        });
        let mcp = Arc::new(StubMcp {
            calls: Mutex::new(Vec::new()),
        });
        let mut svc = AgentService::with_session_factory(factory);
        svc.mcp = Some(mcp.clone() as Arc<dyn McpServicePort>);

        let root = PathBuf::from("/repos/mcp-wiring");
        let CreateOk(id) = svc
            .core_create_async(
                root.clone(),
                TemplateId::DEFAULT,
                SessionLocation::from_working_dir(root),
                Vec::new(),
            )
            .await
            .expect("create ok");
        assert_eq!(id, SessionId(1));
        assert_eq!(
            mcp.calls(),
            vec!["attach:1:0".to_string()],
            "attach 收到会话 id 与模板 id，且在起会话前完成"
        );
        let (names, defs) = seen.lock().expect("seen").clone().expect("factory called");
        assert_eq!(names, vec!["mcp__blender__execute_code".to_string()]);
        assert_eq!(defs, names, "defs 与 names 同名同序");

        svc.core_close(id).expect("close ok");
        assert!(
            mcp.calls().contains(&"detach:1".to_string()),
            "关闭会话释放租约: {:?}",
            mcp.calls()
        );
    }
}
