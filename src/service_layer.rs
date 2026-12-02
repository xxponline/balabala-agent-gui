//! GUI 侧服务接入（service-management-framework task 6.1）。
//!
//! **GUI 就是总线上的拉模式参与者**（design D9/D10）：
//! - 启动时 bootstrap：扫描 `plugins/` 建 Catalog、装载核心假服务、
//!   注册 GUI 自己的 mailbox（`Listener`）、订阅状态翻转（订阅 = 路由规则）；
//! - 泵：`pump()` 并入现有 50ms drain 循环（`poll_sessions`）——listener
//!   poll 同步、GUI 主线程执行，**无回调、无跨线程合同**；
//! - 用户触发的操作一律走 ask（`ask_core`）——错误可回显；tell 只用于
//!   fire-and-forget（D6 约定）。
//!
//! 不含服务状态页 UX（6.2 验收边界：留给后续 GUI spec change），不迁移
//! 任何现有模块。

use agent_service::contract::{
    AgentContract, AttachOk, AttachReq, CloseOk, ControlResult, CreateOk, KIND_CONTROL_REPLY,
    KIND_SESSIONS_CHANGED, KIND_WATCH, SelectOk, SessionId, SessionView, SessionsChanged, WatchReq,
};
use service_manager::{
    ContractId, Corr, Envelope, InstanceId, KIND_ROUTE_ERROR, KIND_STATE_CHANGE, Listener, Payload,
    Route, Service, ServiceCtx, ServiceFuture, ServiceManager, ServiceState, StateChange,
};
// change solution-service task 2.2: Solution/Project 域服务接入（design D1）。
use solution_service::contract::{
    ActionInvoke, GitOpFinished, KIND_ACTION as KIND_SOL_ACTION, KIND_GIT_OP_FINISHED, KIND_LOAD,
    KIND_OP_REPLY as KIND_SOLUTION_REPLY, KIND_TREE_CHANGED as KIND_SOLUTION_CHANGED,
    KIND_WATCH as KIND_SOLUTION_WATCH, OpError as SolOpError, OpResult as SolOpResult, RepoState,
    SolutionContract, TreeChanged as SolTreeChanged, TreeSnapshot, WatchReq as SolWatchReq,
};
use solution_service::service::solution_service_factory;
// change asset-service task 3.4: 右槽资产域服务 (design D1)。
use asset_service::contract::{
    AssetContract, AssetRegistration, KIND_ACTION as KIND_ASSET_ACTION,
    KIND_REFRESH as KIND_ASSET_REFRESH, KIND_REGISTER as KIND_ASSET_REGISTER,
    KIND_TREE_CHANGED as KIND_ASSET_CHANGED, KIND_WATCH as KIND_ASSET_WATCH,
    RefreshReq as AssetRefreshReq, TreeChanged as AstTreeChanged, TreeSnapshot as AstTreeSnapshot,
    WatchReq as AssetWatchReq,
};
use asset_service::service::asset_service_factory;
// change lua-language-service-bus task 2.1–2.4: Lua 索引域服务 (design D1/D6/D7)。
use lua_language_service::SymbolHit;
use lua_language_service::contract::{
    IndexSnapshot, KIND_LUA_INDEX_CHANGED, KIND_LUA_OP_REPLY, KIND_LUA_SEARCH,
    KIND_LUA_SEARCH_REPLY, KIND_LUA_SET_ROOTS, KIND_LUA_WATCH, LuaContract,
    OpResult as LuaOpResult, SearchHits, SearchReq, SetRootsReq, WatchReq as LuaWatchReq,
};
use lua_language_service::lua_service_factory;
// change cpp-language-service task 4.1: C++ 索引域服务接入 (design D7 —
// GUI 侧字段对齐 lua 模板: cpp_id / 镜像 / pending 台账 / watch 握手)。
use cpp_language_service::SymbolHit as CppSymbolHit;
use cpp_language_service::contract::CppContract;
use cpp_language_service::contract::{
    IndexSnapshot as CppIndexSnapshot, KIND_CPP_INDEX_CHANGED, KIND_CPP_OP_REPLY, KIND_CPP_SEARCH,
    KIND_CPP_SEARCH_REPLY, KIND_CPP_SET_CLANGD_PATH, KIND_CPP_SET_ROOTS, KIND_CPP_WATCH,
    OpResult as CppOpResult, SearchHits as CppSearchHits, SearchReq as CppSearchReq,
    SetClangdPathReq, SetRootsReq as CppSetRootsReq, WatchReq as CppWatchReq,
};
use cpp_language_service::cpp_service_factory;
// change add-missive-service task 4.1/4.2: 书信域服务 (design D1/D2/D5).
use missive_service::contract::{
    KIND_CHANGED as KIND_MISSIVE_CHANGED, KIND_OP_REPLY as KIND_MISSIVE_REPLY,
    KIND_SET_WORKSPACE as KIND_MISSIVE_SET_WORKSPACE, KIND_WATCH as KIND_MISSIVE_WATCH,
    MissiveContract, MissiveSnapshot, MissivesChanged, OpResult as MissiveOpResult,
    SetWorkspaceReq as MissiveSetWorkspaceReq, WatchReq as MissiveWatchReq,
};
use missive_service::missive_service_factory;
use std::any::Any;
use std::collections::{HashMap, HashSet};
use std::future::Future;
use std::path::{Path, PathBuf};

/// 入失败 notice 队列 (design D7: 路由键 = action_id, 文案只显示)。
///
/// **自由函数而非 `&mut self` 方法**：调用点在 `pump` 的
/// `self.listener.drain()` 循环内 — `&mut self` 方法会与 listener 的可变
/// 借用冲突；借用**单个字段** `notices` 则与 `listener` 不相交，合法。
fn push_notice(notices: &mut Vec<(Option<String>, String)>, action: Option<&str>, text: String) {
    notices.push((action.map(str::to_string), text));
}

/// 控制操作类别（回执 downcast 分派；task 3.1）。
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[allow(dead_code)] // Submit/Create/Close 由 task 3.2 app 控制链构造
pub enum CtrlOp {
    Select,
    Create,
    Close,
    /// lua root 注入（change lua-language-service-bus）——回执 downcast
    /// 判据与 notice 配对键（"注入失败: …"）。
    LuaSetRoots,
    /// C++ root 注入（change cpp-language-service 4.1）——回执走
    /// `cpp.op_reply`, notice 点名 "C++ 注入失败: …"。
    CppSetRoots,
    /// clangd 安装目录配置（同 change）——"clangd 配置失败: …"。
    CppSetClangdPath,
    /// attach 配对登记（embed change task 2.4, design D4）——回执
    /// `ControlResult<AttachOk>`，成功载荷进 attach_results 队列。
    Attach,
}

/// 配置 ask 的回执载荷（service-config design D5）: `Ok(())` = 已受理
/// (服务已校验并落盘), `Err` = 拒绝原因 — 由 `pump` 配对 `pending_config`
/// 后点名进 notice ("{label}失败: …")。
///
/// 就是 std 的 `Result<(), String>` — 服务侧零依赖即可回执
/// (TypeId 天然一致, 跨 crate 不需要共享类型)。
pub type ConfigOpResult = Result<(), String>;

/// GUI → core.fake 的请求（**归调用方**，D2 归属规则演示）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CorePing(pub u64);

/// core.fake 的应答。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CorePong(pub u64);

/// 核心假服务（framework 自带的最小可服务载体；真模块迁移属后续 change）。
struct CoreFake {
    ctx: ServiceCtx,
}

impl Service for CoreFake {
    fn start(&mut self) -> Result<(), String> {
        Ok(())
    }

    fn handle(&mut self, env: service_manager::Envelope) -> ServiceFuture<'_> {
        if env.corr.is_none() {
            // tell 语义: 无回复; 未知消息拒收落死信 (spec R1)
            let _ = self.ctx.messaging.reject(&env);
            return Box::pin(std::future::ready(()));
        }
        match env.downcast::<CorePing>() {
            Ok(ping) => {
                let _ = self
                    .ctx
                    .messaging
                    .reply(&env, "core.pong", Payload::new(CorePong(ping.0)));
            }
            Err(_) => {
                let _ = self.ctx.messaging.reject(&env);
            }
        }
        Box::pin(std::future::ready(()))
    }
}

fn core_fake_factory(ctx: ServiceCtx) -> Box<dyn Service> {
    Box::new(CoreFake { ctx })
}

/// 回执 `ControlResult<T>` 拆错（Ok → None；Err/类型不匹配 → Some 文案）。
fn failed_of<T: Any + Send + Sync>(env: &Envelope) -> Option<String> {
    match env.downcast::<ControlResult<T>>() {
        Ok(Ok(_)) => None,
        Ok(Err(e)) => Some(e.0.clone()),
        Err(_) => Some("回执类型不匹配".to_string()),
    }
}

/// 生产会话工厂: `RpcSession` 后端 (embed change task 2.4, design D2 ——
/// 服务侧持有 RpcSession 生死, attach 三件来源)。原 PiAgentShell/EmbeddedApp
/// ansi 包装随 group4 删除。
/// 测试构建不编译本函数 — 测试工厂由 task 3.3 接入 (cfg 选择见 bootstrap)。
#[cfg(not(test))]
fn spawn_pi_session(
    _name: String,
    root: std::path::PathBuf,
) -> Result<Box<dyn agent_service::session::SessionIo>, String> {
    Ok(Box::new(agent_service::rpc_io::RpcSessionIo::spawn(root)?))
}

/// 生产工厂: `AgentService` + 真实 spawn (task 3.2, design D2)。
#[cfg(not(test))]
fn gui_agent_factory(ctx: ServiceCtx) -> Box<dyn Service> {
    Box::new(agent_service::AgentService::with_factory(
        ctx,
        std::sync::Arc::new(spawn_pi_session),
    ))
}

#[cfg(test)]
pub(crate) mod test_sessions;

/// 测试工厂: 可检视测试会话 (登记表按 root 隔离; task 3.2/3.3)。
#[cfg(test)]
fn gui_test_agent_factory(ctx: ServiceCtx) -> Box<dyn Service> {
    Box::new(agent_service::AgentService::with_factory(
        ctx,
        test_sessions::factory(),
    ))
}

/// GUI 参与者的服务层状态（订阅 + 本地快照，D10 投影所有权在 GUI 侧）。
pub struct ServiceLayer {
    /// 总线门面（宿主 API，零 tokio/kameo 类型，D9）。
    pub manager: ServiceManager,
    /// GUI 自己的 mailbox（拉模式 actor 句柄）。
    pub listener: Listener,
    /// 核心假服务实例 id。
    pub core_id: InstanceId,
    /// agent 会话薄服务实例 id（change agent-service task 1.3；控制/帧路由目标）。
    #[allow(dead_code)] // task 3.1 watch/控制路由接线后读取
    pub agent_id: InstanceId,
    /// 经泵消费到的事件数（测试观测面：证明 Listener 接入 gpui 泵）。
    pub events_seen: usize,
    /// 各实例最新状态（D10 本地快照按实例口径；状态页 UX 属后续 change）。
    /// 单槽"最近翻转"会被后到的无关实例事件踩掉（实测: agent 启动事件迟到
    /// 覆盖 core 的 Offline）— 断言/消费方一律按实例查表。
    pub states: HashMap<InstanceId, ServiceState>,
    /// `sessions_changed` 投影镜像（task 3.1；solution-overview/active 渲染源）。
    pub sessions_view: Option<SessionView>,
    /// 行徽标数据（change solution-git-sync D4）：最近一次 git 结果检视
    /// 过的每个仓 path → state；键经 `badge_key` 归一（反斜杠/正斜杠）。
    pub repo_status: HashMap<String, RepoState>,
    /// 待消费帧（task 3.1；app 泵转发给 AgentTerminal.feed）。
    /// 失败 notice 队列（spec delta: 点名失败操作）。
    ///
    /// **(action_id, 显示文案)** — 路由用前者、显示用后者 (design D7)。
    /// `action = None` = 非动作触发的通用通知（agent 控制回执、无配对的
    /// route error）。
    notices: Vec<(Option<String>, String)>,
    /// 已发控制台账: corr -> (操作, 标签)（回执/route_error 配对）。
    pending_ops: HashMap<Corr, (CtrlOp, &'static str)>,
    /// attach 在途台账: corr -> 会话 id（回执配对 AttachOk, task 2.4）。
    pending_attach: HashMap<Corr, SessionId>,
    /// create 成功的会话 id 队列（GUI attach 流程取用, task 2.4）。
    created: Vec<SessionId>,
    /// attach 成功载荷队列（会话 id + 三件, task 2.4 → from_parts）。
    attach_results: Vec<(SessionId, AttachOk)>,
    /// 已发配置台账: corr -> 标签（service-config design D5: 面板配置 ask
    /// 的回执/route_error 配对 — 与控制台账**分域**: 载荷形状不同,
    /// 回执 kind 归各服务契约, 按 corr 配对即可）。
    pending_config: HashMap<Corr, &'static str>,
    /// 控制成功回执（task 3.2: app 据此切 console tab — 成功才切，spec delta）。
    successes: Vec<CtrlOp>,
    /// solution 操作成功回执的 **action_id**（非 load 的 Ok 配对；表单签
    /// 自关消费 — design D7: 路由按 id 不按文案）。
    sol_successes: Vec<String>,
    /// watch 握手已发出（bootstrap 时 agent 尚 loading 会被 fail-fast 拒 →
    /// 首个 Available 事件到达时补发，task 3.1）。
    watch_sent: bool,
    /// agent 就绪一次性信号 (pump 见 Available 置位; app 据此补推主题 —
    /// 服务快照默认深色, 宿主主题为准 — task 3.2)。
    agent_ready: bool,
    /// solution 域服务实例 id（change solution-service task 2.2；树路由目标）。
    pub solution_id: InstanceId,
    /// 资产域服务实例 id（change asset-service task 3.4；注册/刷新/状态
    /// 路由目标 —— 见组 4 的 `asset.register`）。
    #[allow(dead_code)] // 组 4 接线 `asset.register` 后读取（同 agent_id 先例）
    pub asset_id: InstanceId,
    /// Lua 索引域服务实例 id（change lua-language-service-bus task 2.1；
    /// 注入/搜索 ask 路由目标 + watch 握手时序判据）。
    pub lua_id: InstanceId,
    /// lua watch 握手已发出（同 agent/solution/asset 的 loading 规避
    /// 时序——刚 load 的实例仍 loading, tell 会被 fail-fast 拒, 由 pump
    /// 见 Available 事件时补发; change task 2.2）。
    lua_watch_sent: bool,
    /// lua 索引快照镜像（`lua.index_changed` 推送落点；LuaIndexView 的
    /// 渲染源——服务拥有状态, GUI 只读镜像, 同构 `asset_view`）。
    lua_view: Option<IndexSnapshot>,
    /// lua 搜索结果镜像: (回显 query, 命中)——视图按当前输入比对新鲜度,
    /// 不符即显空（spec: 陈旧回执不覆盖当前查询）。
    lua_hits: Option<(String, Vec<SymbolHit>)>,
    /// C++ 索引域服务实例 id（change cpp-language-service 4.1；注入/搜索
    /// ask 路由目标 + watch 握手时序判据）。
    pub cpp_id: InstanceId,
    /// cpp watch 握手已发出（lua 同款 loading 规避时序；一次性守卫）。
    cpp_watch_sent: bool,
    /// cpp 索引快照镜像（`cpp.index_changed` 推送落点；CppIndexView 与
    /// clangd 配置面板的渲染源——服务拥有状态, GUI 只读镜像）。
    cpp_view: Option<CppIndexSnapshot>,
    /// cpp 搜索结果镜像: (回显 query, 命中)——陈旧回执不覆盖当前查询。
    cpp_hits: Option<(String, Vec<CppSymbolHit>)>,
    /// cpp search ask 台账: corr -> query（**独立于 lua** — 两会话互不
    /// 清账, 各自按 corr 配对丢陈旧）。
    pending_cpp_search: HashMap<Corr, String>,
    /// 书信域服务实例 id（task 4.1；工作区绑定/watch/ask 路由目标）。
    pub missive_id: InstanceId,
    /// 书信 watch 握手已发出（lua/cpp 同款 loading 规避时序）。
    missive_watch_sent: bool,
    /// 书信视图镜像（`missive.changed` 落点；`MissivesPanel` 唯一渲染源）。
    missive_view: Option<MissiveSnapshot>,
    /// 已绑定到服务的工作区（同值不再重复发；成功才记 ⇒ 服务未就绪时
    /// 下个 pump 自愈重试）。
    missive_workspace: Option<PathBuf>,
    /// debug 结构化调用台账：在途 corr（回执/route error 配对到 debug 结果）。
    pending_missive_debug: Option<Corr>,
    /// debug 结构化调用的最近回执（序号 + 结果）—— 视图按序号消费。
    missive_debug_result: Option<(u64, MissiveOpResult)>,
    /// debug 回执序号（每次落地 +1）。
    missive_debug_seq: u64,
    /// search ask 台账: corr -> query（新 submit 覆盖清理；回执/失败按
    /// corr 配对, 未入账 = 陈旧 → 静默, spec: no error is shown）。
    pending_search: HashMap<Corr, String>,
    /// asset watch 握手已发出（同 agent/solution 的 loading 规避时序；
    /// 缺它则服务 `emit` 无订阅者 ⇒ 镜像永不更新 —— change asset-service 4.3）。
    asset_watch_sent: bool,
    /// 测试观测面：`asset.register` 发送次数 —— 用于钉死
    /// 「交树投影未变 ⇒ 零注册」的 O(1) 守卫（spec: Data-change
    /// notification is O(1) … no per-node traversal）。
    #[cfg(test)]
    pub(crate) asset_register_sends: usize,
    /// 测试观测面：`asset.refresh` 发送次数（⟳ 在途是否仍发 = spec
    /// *Explicit refresh still restarts* 的 GUI 侧判据）。
    #[cfg(test)]
    pub(crate) asset_refresh_sends: usize,
    /// 测试观测面：`asset.action` 发送次数。
    ///
    /// asset 的两个动作全部 `ExecutedBy::View` ⇒ 视图本地执行、**不发
    /// invoke** ⇒ 本计数恒 0（task 6.2 的不变量）。[`Self::submit_asset_action`]
    /// 是服务侧动作未来的**唯一写入口** —— 谁加 invoke 谁就得递增它，
    /// 于是那条断言会真的报警。
    #[cfg(test)]
    pub(crate) asset_action_sends: usize,
    /// 测试观测面：`solution.action` 发送次数 —— task 5.1 会话前置门
    /// （design D3 路线 A; agent-worktree-sessions D2 删前清场）的判据：
    /// 有会话（任何状态, 含 Exited）拦下 ⇒ 本计数不增；无任何会话放行
    /// ⇒ 增 1。[`Self::submit_action`] 是 solution 动作的唯一写入口。
    #[cfg(test)]
    pub(crate) sol_action_sends: usize,
    /// 项目树镜像（`tree_changed` 快照 + 操作回执自带快照；视图/交树渲染源）。
    tree_view: Option<TreeSnapshot>,
    /// **资产视图镜像**（change asset-service task 4.2）：`asset.tree_changed`
    /// 快照 —— `AssetOverview` 的渲染源（服务拥有状态, GUI 只读镜像, 同构
    /// solution 的 `tree_view`）。
    asset_view: Option<AstTreeSnapshot>,
    /// 测试注入覆盖 (优先于真实镜像 — 无头测试不经真实 load 时的视图
    /// 数据源; 服务首推空快照不得踩掉注入值)。
    #[cfg(test)]
    tree_view_override: Option<TreeSnapshot>,
    /// solution watch 握手已发出（同 agent 的 loading 规避时序，task 2.2）。
    solution_watch_sent: bool,
    /// solution 操作台账: corr -> (action_id, 标签)（回执/route_error 配对）。
    /// design D7: **id 用于路由, label 只进显示文案** — 改文案不得改行为。
    pending_sol_ops: HashMap<Corr, (String, String)>,
    /// solution load 台账: corr 集合（回执进 `load_results` 供打开链路拉取）。
    pending_loads: HashSet<Corr>,
    /// load 回执队列: corr -> 回执（打开链路轮询消费——pull 模式纪律：
    /// 不 oneshot await，确定性测试调度器禁止外线程唤醒，design D8）。
    load_results: Vec<(Corr, SolOpResult)>,
}

/// core.fake 契约类标记（change `singleton-per-contract`, design D1）：
/// 内部核心假服务的骨架类身份（零大小 marker，只承载 `ContractId`）。
struct CoreFakeContract;

impl ServiceLayer {
    /// 启动接线：扫描 `scan_dir`（= 设计中的 `plugins/` 落点）建 Catalog，
    /// 注册并装载核心假服务，注册 GUI mailbox、订阅其状态翻转。
    pub fn bootstrap(scan_dir: &Path) -> Result<Self, String> {
        let manager = ServiceManager::new(scan_dir).map_err(|e| format!("service layer: {e}"))?;
        // 契约登记（change `singleton-per-contract`, design D2）：宿主契约表供
        // DLL 装载期按契约符号解析（demo = 示例插件）；agent 为内部单例类
        // 身份，自述登记（内部装载不经此表，登记保持契约名表完整）。
        manager.register_contract("demo", ContractId::of::<contracts::demo::DemoContract>());
        manager.register_contract("agent", ContractId::of::<AgentContract>());
        manager
            .register_internal(
                "core.fake",
                core_fake_factory,
                ContractId::of::<CoreFakeContract>(),
            )
            .map_err(|e| format!("register core.fake: {e}"))?;
        let core_id = manager
            .load(&"core.fake".into())
            .map_err(|e| format!("load core.fake: {e}"))?;
        // change agent-service task 1.3: 进程内会话薄服务 (design D1)。
        // 工厂按编译目标选择: 生产 = 真 spawn (PiAgentShell); 测试构建 =
        // 可检视测试会话 (登记表按 root 隔离 — 并行测试零互扰)。
        #[cfg(not(test))]
        let factory: service_manager::ServiceFactory = gui_agent_factory;
        #[cfg(test)]
        let factory: service_manager::ServiceFactory = gui_test_agent_factory;
        manager
            .register_internal("agent", factory, ContractId::of::<AgentContract>())
            .map_err(|e| format!("register agent: {e}"))?;
        let agent_id = manager
            .load(&"agent".into())
            .map_err(|e| format!("load agent: {e}"))?;
        // change solution-service task 2.2: Solution/Project 域服务 (design D1)。
        manager.register_contract("solution", ContractId::of::<SolutionContract>());
        manager
            .register_internal(
                "solution",
                solution_service_factory,
                ContractId::of::<SolutionContract>(),
            )
            .map_err(|e| format!("register solution: {e}"))?;
        let solution_id = manager
            .load(&"solution".into())
            .map_err(|e| format!("load solution: {e}"))?;
        // change asset-service task 3.4: 资产域服务 (design D1)。
        // 注册/枚举/三态归服务端, GUI 只持镜像 (design D2)。
        manager.register_contract("asset", ContractId::of::<AssetContract>());
        manager
            .register_internal(
                "asset",
                asset_service_factory,
                ContractId::of::<AssetContract>(),
            )
            .map_err(|e| format!("register asset: {e}"))?;
        let asset_id = manager
            .load(&"asset".into())
            .map_err(|e| format!("load asset: {e}"))?;
        // change lua-language-service-bus task 2.1: Lua 索引域服务
        // (design D6: 注册不门控 — release 常驻 idle 实例, 零线程)。
        manager.register_contract("lua", ContractId::of::<LuaContract>());
        manager
            .register_internal("lua", lua_service_factory, ContractId::of::<LuaContract>())
            .map_err(|e| format!("register lua: {e}"))?;
        let lua_id = manager
            .load(&"lua".into())
            .map_err(|e| format!("load lua: {e}"))?;
        // change cpp-language-service 4.1: C++ 索引域服务 (design D1/D7 —
        // 注册不门控, release 常驻 idle 实例, 进程随首个注入惰性起)。
        manager.register_contract("cpp", ContractId::of::<CppContract>());
        manager
            .register_internal("cpp", cpp_service_factory, ContractId::of::<CppContract>())
            .map_err(|e| format!("register cpp: {e}"))?;
        let cpp_id = manager
            .load(&"cpp".into())
            .map_err(|e| format!("load cpp: {e}"))?;
        // change add-missive-service task 4.1: 书信域服务 (design D1) ——
        // 存储随工作区绑定惰性打开, 注册/装载与其它内部服务同流程。
        manager.register_contract("missive", ContractId::of::<MissiveContract>());
        manager
            .register_internal(
                "missive",
                missive_service_factory,
                ContractId::of::<MissiveContract>(),
            )
            .map_err(|e| format!("register missives: {e}"))?;
        let missive_id = manager
            .load(&"missive".into())
            .map_err(|e| format!("load missives: {e}"))?;
        // GUI = 普通参与者: 自己的 mailbox + 订阅 (= 往路由表加规则, D7/D9)
        // watch 握手不在这里发: 刚 load 的实例仍 loading, tell 会被 fail-fast
        // 拒 (target not available) — 由 pump 见 agent Available 事件时补发。
        let listener = manager.new_mailbox(64);
        manager.subscribe_state(core_id, &listener);
        manager.subscribe_state(agent_id, &listener);
        manager.subscribe_state(solution_id, &listener);
        manager.subscribe_state(asset_id, &listener);
        manager.subscribe_state(lua_id, &listener);
        manager.subscribe_state(cpp_id, &listener);
        manager.subscribe_state(missive_id, &listener);
        // 订阅时序补给 (竞态修复): driver 的 InitOk 翻转是异步任务, 可能抢在
        // subscribe_state 之前发布 — 订阅表还空, 启动状态事件被静默丢弃
        // (实测: 高负载并行下 watch 握手因此断链, 会话投影永不产生)。
        // 订阅后按快照补发等价事件: 与真事件同形 (from=Loading), 消费方幂等
        // (watch/agent_ready 均一次性守卫), 重复到达无害。
        for (id, name) in [
            (core_id, "core.fake"),
            (agent_id, "agent"),
            (solution_id, "solution"),
            (asset_id, "asset"),
            (lua_id, "lua"),
            (cpp_id, "cpp"),
            (missive_id, "missive"),
        ] {
            let Some(state) = manager.supervisor().state_of(id) else {
                continue; // 未装载: 不可能 (上文刚 load)
            };
            if state == ServiceState::Loading {
                continue; // 尚未翻转: 真事件晚些必达 (订阅已在位)
            }
            let env = Envelope::new(
                Route::Instance(listener.id()),
                listener.address().clone(),
                KIND_STATE_CHANGE,
                Payload::new(StateChange {
                    instance: id,
                    service: name.to_string().into(),
                    from: ServiceState::Loading,
                    to: state,
                }),
            );
            let _ = manager.tell(env);
        }
        Ok(ServiceLayer {
            manager,
            listener,
            core_id,
            agent_id,
            events_seen: 0,
            states: HashMap::new(),
            sessions_view: None,
            repo_status: HashMap::new(),
            notices: Vec::new(),
            pending_ops: HashMap::new(),
            pending_attach: HashMap::new(),
            created: Vec::new(),
            attach_results: Vec::new(),
            pending_config: HashMap::new(),
            successes: Vec::new(),
            sol_successes: Vec::new(),
            watch_sent: false,
            asset_watch_sent: false,
            #[cfg(test)]
            asset_register_sends: 0,
            #[cfg(test)]
            asset_refresh_sends: 0,
            #[cfg(test)]
            asset_action_sends: 0,
            #[cfg(test)]
            sol_action_sends: 0,
            agent_ready: false,
            solution_id,
            asset_id,
            lua_id,
            lua_watch_sent: false,
            lua_view: None,
            lua_hits: None,
            cpp_id,
            cpp_watch_sent: false,
            cpp_view: None,
            cpp_hits: None,
            pending_cpp_search: HashMap::new(),
            missive_id,
            missive_watch_sent: false,
            missive_view: None,
            missive_workspace: None,
            pending_missive_debug: None,
            missive_debug_result: None,
            missive_debug_seq: 0,
            pending_search: HashMap::new(),
            tree_view: None,
            asset_view: None,
            #[cfg(test)]
            tree_view_override: None,
            solution_watch_sent: false,
            pending_sol_ops: HashMap::new(),
            pending_loads: HashSet::new(),
            load_results: Vec::new(),
        })
    }

    /// 一次消息循环迭代：poll mailbox、逐条消费（状态事件更新本地快照，
    /// 控制回执/route_error 失败入 notice 队列，帧/投影入本地镜像）。
    /// 返回是否有新件——调用方据此 `notify`。
    pub fn pump(&mut self) -> bool {
        if !self.listener.poll() {
            return false;
        }
        let mut changed = false;
        // watch 地址先取: drain 循环持有 listener 可变借用 (循环内不能再碰)
        let watch_from = self.listener.address().clone();
        for env in self.listener.drain() {
            changed = true;
            // ---- service-config design D5: 配置 ask 回执按 corr 配对 ----
            // 回执 kind 归各服务契约 (GUI 不需要认识), 载荷 = ConfigOpResult;
            // route error 载荷不同 → 走下方 KIND_ROUTE_ERROR 臂 (其内同样
            // 配对 pending_config 点名)。受理 (Ok) 零噪音 — 服务已落盘,
            // 结果经快照推送推进。
            if env.kind != KIND_ROUTE_ERROR {
                let config_label = env.corr.and_then(|c| self.pending_config.remove(&c));
                if let Some(label) = config_label {
                    self.events_seen += 1;
                    match env.downcast::<ConfigOpResult>() {
                        Ok(Ok(())) => {}
                        Ok(Err(e)) => {
                            push_notice(&mut self.notices, None, format!("{label}失败: {e}"));
                        }
                        Err(_) => {
                            push_notice(
                                &mut self.notices,
                                None,
                                format!("{label}失败: 回执类型不匹配"),
                            );
                        }
                    }
                    continue;
                }
            }
            match env.kind {
                KIND_STATE_CHANGE => {
                    if let Ok(change) = env.downcast::<StateChange>() {
                        self.states.insert(change.instance, change.to);
                        // agent 就绪 → 补发 watch 握手 (D3: from 即订阅身份)
                        if !self.watch_sent
                            && change.instance == self.agent_id
                            && change.to == ServiceState::Available
                        {
                            let watch = Envelope::new(
                                Route::Instance(self.agent_id),
                                watch_from.clone(),
                                KIND_WATCH,
                                Payload::new(WatchReq),
                            );
                            if self.manager.tell(watch).is_ok() {
                                self.watch_sent = true;
                                self.agent_ready = true; // 一次性: app 补推主题
                            }
                        }
                        // change solution-service 2.2: solution watch 握手同款时序
                        if !self.solution_watch_sent
                            && change.instance == self.solution_id
                            && change.to == ServiceState::Available
                        {
                            let watch = Envelope::new(
                                Route::Instance(self.solution_id),
                                watch_from.clone(),
                                KIND_SOLUTION_WATCH,
                                Payload::new(SolWatchReq),
                            );
                            if self.manager.tell(watch).is_ok() {
                                self.solution_watch_sent = true;
                            }
                        }
                        // change asset-service 4.3: asset watch 握手同款时序
                        if !self.asset_watch_sent
                            && change.instance == self.asset_id
                            && change.to == ServiceState::Available
                        {
                            let watch = Envelope::new(
                                Route::Instance(self.asset_id),
                                watch_from.clone(),
                                KIND_ASSET_WATCH,
                                Payload::new(AssetWatchReq),
                            );
                            if self.manager.tell(watch).is_ok() {
                                self.asset_watch_sent = true;
                            }
                        }
                        // change lua-language-service-bus 2.2: lua watch
                        // 握手同款时序 (Available 后补发, 一次性守卫)。
                        if !self.lua_watch_sent
                            && change.instance == self.lua_id
                            && change.to == ServiceState::Available
                        {
                            let watch = Envelope::new(
                                Route::Instance(self.lua_id),
                                watch_from.clone(),
                                KIND_LUA_WATCH,
                                Payload::new(LuaWatchReq),
                            );
                            if self.manager.tell(watch).is_ok() {
                                self.lua_watch_sent = true;
                            }
                        }
                        // change cpp-language-service 4.1: cpp watch
                        // 握手同款时序 (Available 后补发, 一次性守卫)。
                        // workspace_dir=None — 绑定由配置面板开面板时
                        // 带 ws 补发 (design D10)。
                        if !self.cpp_watch_sent
                            && change.instance == self.cpp_id
                            && change.to == ServiceState::Available
                        {
                            let watch = Envelope::new(
                                Route::Instance(self.cpp_id),
                                watch_from.clone(),
                                KIND_CPP_WATCH,
                                Payload::new(CppWatchReq {
                                    workspace_dir: None,
                                }),
                            );
                            if self.manager.tell(watch).is_ok() {
                                self.cpp_watch_sent = true;
                            }
                        }
                        // change add-missive-service 4.1: missives watch
                        // 握手同款时序（Available 后补发, 一次性守卫）。
                        if !self.missive_watch_sent
                            && change.instance == self.missive_id
                            && change.to == ServiceState::Available
                        {
                            let watch = Envelope::new(
                                Route::Instance(self.missive_id),
                                watch_from.clone(),
                                KIND_MISSIVE_WATCH,
                                Payload::new(MissiveWatchReq),
                            );
                            if self.manager.tell(watch).is_ok() {
                                self.missive_watch_sent = true;
                            }
                        }
                    }
                    self.events_seen += 1;
                }
                KIND_ROUTE_ERROR => {
                    // ask 失败/超时 (带 corr, 配对台账点名 — spec delta)
                    self.events_seen += 1;
                    let msg = env
                        .downcast::<service_manager::RouteError>()
                        .map(|e| e.to_string())
                        .unwrap_or_else(|_| "route error".to_string());
                    // debug 书信调用: 路由失败同样成为可见回执（视图展示）。
                    if env.corr.is_some() && env.corr == self.pending_missive_debug {
                        self.pending_missive_debug = None;
                        self.missive_debug_seq += 1;
                        self.missive_debug_result = Some((
                            self.missive_debug_seq,
                            Err(missive_service::contract::OpError::Store(msg)),
                        ));
                        continue;
                    }
                    match env.corr.and_then(|c| self.pending_ops.remove(&c)) {
                        Some((op, label)) => {
                            if matches!(op, CtrlOp::Attach) {
                                // attach 路由失败同静默 (过渡期老后端无目标方法)
                                if let Some(c) = env.corr {
                                    self.pending_attach.remove(&c);
                                }
                                log::warn!("attach 路由失败: {msg}");
                            } else {
                                push_notice(&mut self.notices, None, format!("{label}失败: {msg}"));
                            }
                        }
                        None => {
                            // solution 动作台账 (design D7): route_error 与回执
                            // 同款配对 —— 按 action_id 点名 (不落笼统文案),
                            // 台账同步销账 (不悬挂泄漏)。
                            if let Some((action_id, label)) =
                                env.corr.and_then(|c| self.pending_sol_ops.remove(&c))
                            {
                                push_notice(
                                    &mut self.notices,
                                    Some(action_id.as_str()),
                                    format!("{label}失败: {msg}"),
                                );
                            } else if let Some(label) =
                                env.corr.and_then(|c| self.pending_config.remove(&c))
                            {
                                // 配置 ask 路由失败 (service-config D5): 同样点名操作
                                push_notice(&mut self.notices, None, format!("{label}失败: {msg}"));
                            } else if env
                                .corr
                                .is_some_and(|c| self.pending_search.remove(&c).is_some())
                            {
                                // search 失败: 静默——spec: no error is shown;
                                // 空列表由视图按"无回执"呈现 (design D3)。
                            } else if let Some(c) =
                                env.corr.filter(|c| self.pending_loads.remove(c))
                            {
                                // load 链路: 路由失败也进回执队列 (打开流程统一收口)
                                self.load_results.push((
                                    c,
                                    Err(SolOpError::Persist(format!(
                                        "solution 服务请求失败: {msg}"
                                    ))),
                                ));
                            } else {
                                push_notice(
                                    &mut self.notices,
                                    None,
                                    format!("服务请求失败: {msg}"),
                                );
                            }
                        }
                    }
                }
                // ---- change lua-language-service-bus 2.3: lua 镜像与回执 ----
                KIND_LUA_INDEX_CHANGED => {
                    self.events_seen += 1;
                    if let Ok(snap) = env.downcast::<IndexSnapshot>() {
                        self.lua_view = Some(snap.clone());
                    }
                }
                KIND_LUA_SEARCH_REPLY => {
                    self.events_seen += 1;
                    if let (Some(corr), Ok(hits)) = (env.corr, env.downcast::<SearchHits>()) {
                        // 仅当 corr 仍在台账 (未被新 submit 覆盖) 才落镜像——
                        // 陈旧回执直接丢 (design D3: query 回显 + corr 双保险)。
                        if self.pending_search.remove(&corr).is_some() {
                            self.lua_hits = Some((hits.query.clone(), hits.hits.clone()));
                        }
                    }
                }
                KIND_LUA_OP_REPLY => {
                    self.events_seen += 1;
                    let paired = env.corr.and_then(|c| self.pending_ops.remove(&c));
                    if let Some((_, label)) = paired {
                        match env.downcast::<LuaOpResult>() {
                            Ok(Ok(())) => {} // 受理: 索引结果经推送推进
                            Ok(Err(e)) => {
                                push_notice(&mut self.notices, None, format!("{label}失败: {e}"))
                            }
                            Err(_) => push_notice(
                                &mut self.notices,
                                None,
                                format!("{label}失败: 回执类型不匹配"),
                            ),
                        }
                    }
                }
                // ---- change cpp-language-service 4.1: 镜像与回执 ----
                KIND_CPP_INDEX_CHANGED => {
                    self.events_seen += 1;
                    if let Ok(snap) = env.downcast::<CppIndexSnapshot>() {
                        self.cpp_view = Some(snap.clone());
                    }
                }
                KIND_CPP_SEARCH_REPLY => {
                    self.events_seen += 1;
                    if let (Some(corr), Ok(hits)) = (env.corr, env.downcast::<CppSearchHits>()) {
                        // 仅当 corr 仍在本域台账才落镜像 — 陈旧回执直接丢
                        // (query 回显 + corr 双保险, lua 同款)。
                        if self.pending_cpp_search.remove(&corr).is_some() {
                            self.cpp_hits = Some((hits.query.clone(), hits.hits.clone()));
                        }
                    }
                }
                KIND_CPP_OP_REPLY => {
                    self.events_seen += 1;
                    let paired = env.corr.and_then(|c| self.pending_ops.remove(&c));
                    if let Some((_, label)) = paired {
                        match env.downcast::<CppOpResult>() {
                            Ok(Ok(())) => {} // 受理: 状态经推送推进
                            Ok(Err(e)) => {
                                push_notice(&mut self.notices, None, format!("{label}失败: {e}"))
                            }
                            Err(_) => push_notice(
                                &mut self.notices,
                                None,
                                format!("{label}失败: 回执类型不匹配"),
                            ),
                        }
                    }
                }
                // ---- change add-missive-service 4.2: 书信镜像与 debug 回执 ----
                KIND_MISSIVE_CHANGED => {
                    self.events_seen += 1;
                    if let Ok(changed) = env.downcast::<MissivesChanged>() {
                        self.missive_view = Some(changed.0.clone());
                    }
                }
                KIND_MISSIVE_REPLY => {
                    self.events_seen += 1;
                    // 只有 debug 视图发起的 ask 会入账；其它来源的回执静默
                    // 丢弃（本期书信面板只读）。
                    if env.corr.is_some() && env.corr == self.pending_missive_debug {
                        self.pending_missive_debug = None;
                        if let Ok(result) = env.downcast::<MissiveOpResult>() {
                            self.missive_debug_seq += 1;
                            self.missive_debug_result =
                                Some((self.missive_debug_seq, result.clone()));
                        }
                    }
                }
                // ---- task 3.1: 分流 ----
                KIND_SESSIONS_CHANGED => {
                    self.events_seen += 1;
                    if let Ok(changed) = env.downcast::<SessionsChanged>() {
                        self.sessions_view = Some(changed.0.clone());
                    }
                }
                KIND_CONTROL_REPLY => {
                    self.events_seen += 1;
                    let paired = env.corr.and_then(|c| self.pending_ops.remove(&c));
                    if let Some((op, label)) = paired {
                        let failed = match op {
                            CtrlOp::Select => failed_of::<SelectOk>(&env),
                            CtrlOp::Create => failed_of::<CreateOk>(&env),
                            CtrlOp::Close => failed_of::<CloseOk>(&env),
                            CtrlOp::Attach => failed_of::<AttachOk>(&env),
                            // LuaSetRoots 的回执走 KIND_LUA_OP_REPLY 分支,
                            // corr 唯一 ⇒ 本臂不可达; 防御性按无失败处理
                            // (不 panic、不误报)。
                            CtrlOp::LuaSetRoots => None,
                            // Cpp 回执走 KIND_CPP_OP_REPLY 分支 — 同款防御。
                            CtrlOp::CppSetRoots | CtrlOp::CppSetClangdPath => None,
                        };
                        match failed {
                            Some(err) => {
                                // attach 失败: 撤在途台账（不入结果队列）。
                                // Attach 失败**静默**（log::warn 落日志）——
                                // 过渡期老 ansi 后端会话 attach 必失败,
                                // 发 notice 会污染既有测试的 notice 断言;
                                // 真实故障看日志/回执配对已覆盖。
                                if matches!(op, CtrlOp::Attach) {
                                    if let Some(c) = env.corr {
                                        self.pending_attach.remove(&c);
                                    }
                                    log::warn!("attach 失败 (会话无 rpc 三件或已占用): {err}");
                                } else {
                                    push_notice(
                                        &mut self.notices,
                                        None,
                                        format!("{label}失败: {err}"),
                                    );
                                }
                            }
                            None => {
                                // 载荷提取内联（listener.drain 持 &mut self.listener，
                                // 方法调用会整体借用 —— 字段级分散借用方可）
                                match op {
                                    CtrlOp::Create => {
                                        if let Ok(r) = env.downcast::<ControlResult<CreateOk>>()
                                            && let Ok(CreateOk(id)) = r
                                        {
                                            self.created.push(*id);
                                        }
                                    }
                                    CtrlOp::Attach => {
                                        if let Some(c) = env.corr
                                            && let Some(id) = self.pending_attach.remove(&c)
                                            && let Ok(r) = env.downcast::<ControlResult<AttachOk>>()
                                            && let Ok(ok) = r
                                        {
                                            self.attach_results.push((id, ok.clone()));
                                        }
                                    }
                                    _ => {}
                                }
                                self.successes.push(op);
                            }
                        }
                    }
                }
                // ---- change solution-service 2.2: 树镜像 + 操作回执 ----
                KIND_SOLUTION_CHANGED => {
                    self.events_seen += 1;
                    if let Ok(changed) = env.downcast::<SolTreeChanged>() {
                        self.tree_view = Some(changed.0.clone());
                    }
                }
                // ---- change asset-service 4.2: 资产视图镜像 ----
                KIND_ASSET_CHANGED => {
                    self.events_seen += 1;
                    if let Ok(changed) = env.downcast::<AstTreeChanged>() {
                        self.asset_view = Some(changed.0.clone());
                    }
                }
                KIND_SOLUTION_REPLY => {
                    self.events_seen += 1;
                    let corr = env.corr;
                    let is_load = corr.is_some_and(|c| self.pending_loads.remove(&c));
                    let paired = corr.and_then(|c| self.pending_sol_ops.remove(&c));
                    match env.downcast::<SolOpResult>() {
                        Ok(res) => {
                            let res = res.clone();
                            if let Ok(snap) = &res {
                                // 回执自带快照: 镜像零回程（对齐 SessionsChanged 纪律）
                                self.tree_view = Some(snap.clone());
                            }
                            if is_load {
                                // 打开链路: 落回执队列, 由 begin_open 的轮询拉取
                                if let Some(c) = corr {
                                    self.load_results.push((c, res));
                                }
                            } else if let Err(e) = &res {
                                if let Some((action_id, label)) = &paired {
                                    // 路由键 = action_id, label 只进文案 (D7)
                                    push_notice(
                                        &mut self.notices,
                                        Some(action_id.as_str()),
                                        format!("{label}失败: {e}"),
                                    );
                                }
                            } else if let Some((action_id, _)) = &paired {
                                // 非 load 的 Ok 配对 → 成功队列 (表单签自关)
                                self.sol_successes.push(action_id.clone());
                            }
                        }
                        Err(_) => {
                            if let Some((action_id, label)) = &paired {
                                push_notice(
                                    &mut self.notices,
                                    Some(action_id.as_str()),
                                    format!("{label}失败: 回执类型不匹配"),
                                );
                            }
                        }
                    }
                }
                // ---- change solution-git-worktree 5.2: git 操作完成事件 ----
                // 无 corr 的 tell (design D1) —— 按 kind 直取, 不进销账表,
                // 迟到也无死信噪音; 按 action_id 入 notice (node-actions:
                // 按 id 路由不按 label)。
                KIND_GIT_OP_FINISHED => {
                    self.events_seen += 1;
                    if let Ok(done) = env.downcast::<GitOpFinished>() {
                        // 行徽标数据 (solution-git-sync D4): 本次运行检视过
                        // 的每个仓 → path→state (键经 badge_key 归一)
                        for st in &done.statuses {
                            self.repo_status
                                .insert(solution_service::contract::badge_key(&st.path), st.state);
                        }
                        // 文案用 label (solution-git-sync D5, 未知 id 回退裸
                        // id); 成功且带 detail（merge 摘要）→ 一并上屏
                        // (spec: completion notice reports the merge result)
                        let name = solution_service::contract::action_label(&done.action_id)
                            .unwrap_or(done.action_id.as_str());
                        let text = if done.ok {
                            if done.detail.is_empty() {
                                format!("{name}完成: {}", done.target)
                            } else {
                                format!("{name}完成: {} — {}", done.target, done.detail)
                            }
                        } else {
                            format!("{name}失败: {}", done.detail)
                        };
                        push_notice(&mut self.notices, Some(done.action_id.as_str()), text);
                    }
                }
                _ => {
                    self.events_seen += 1;
                }
            }
        }
        changed
    }

    /// 控制操作 ask 通道（task 3.1；D6 用户操作一律 ask）：发件并记台账，
    /// 回执/route_error 由 `pump` 配对 → 失败入 notice（spec delta 点名操作）。
    #[allow(dead_code)] // task 3.2 app 控制链接线
    pub fn submit_control(
        &mut self,
        route: Route,
        op: CtrlOp,
        kind: &'static str,
        payload: Payload,
        label: &'static str,
    ) -> Result<Corr, service_manager::RouteError> {
        // attach: 载荷先取 id（payload 随 submit 移动, task 2.4）
        let attach_id = if matches!(op, CtrlOp::Attach) {
            payload.downcast::<AttachReq>().map(|r| r.id)
        } else {
            None
        };
        let corr = self.listener.submit(route, kind, payload)?;
        self.pending_ops.insert(corr, (op, label));
        if let Some(id) = attach_id {
            self.pending_attach.insert(corr, id);
        }
        Ok(corr)
    }

    /// 取走 create 成功队列（attach 流程第一段, task 2.4）。
    pub fn take_created(&mut self) -> Vec<SessionId> {
        std::mem::take(&mut self.created)
    }

    /// 取走 attach 成功载荷（第二段 → from_parts, task 2.4）。
    pub fn take_attach_results(&mut self) -> Vec<(SessionId, AttachOk)> {
        std::mem::take(&mut self.attach_results)
    }

    /// 配置 ask 通道（service-config design D5）: 面板改配置**一律 ask**
    /// (不直写文件 — 单一写者是服务), 台账记 label; 回执/route_error 由
    /// `pump` 按 corr 配对 → `Err` 入 notice 点名操作 (spec: failure is
    /// surfaced as a failure notice naming the operation)。回执 kind 归各
    /// 服务契约 — GUI 按 corr 配对, 不需要认识 kind。
    ///
    /// 同步失败 (服务未装载/离线) 立即点名 — `submit_lua_set_roots` 同款。
    #[allow(dead_code)] // 首个调用方: change cpp-language-service 面板
    pub fn submit_config(
        &mut self,
        route: Route,
        kind: &'static str,
        payload: Payload,
        label: &'static str,
    ) -> Result<Corr, service_manager::RouteError> {
        match self.listener.submit(route, kind, payload) {
            Ok(corr) => {
                self.pending_config.insert(corr, label);
                Ok(corr)
            }
            Err(e) => {
                push_notice(&mut self.notices, None, format!("{label}失败: {e}"));
                Err(e)
            }
        }
    }

    /// solution 动作 ask 通道（design D6 写入口单点 / D7 路由键）：
    /// 统一发 `solution.action`，台账记 `(action_id, label)` — 回执配对后
    /// **按 id 路由、label 只进显示文案**（改文案不得改行为）。
    /// 回执/route_error 由 `pump` 配对，失败入 notice；成功回执自带树快照
    /// 进镜像。
    pub fn submit_action(
        &mut self,
        action_id: &str,
        node: Option<String>,
        args: Option<Payload>,
        label: &str,
    ) -> Result<Corr, service_manager::RouteError> {
        #[cfg(test)]
        {
            self.sol_action_sends += 1;
        }
        let corr = self.listener.submit(
            Route::Service("solution".into()),
            KIND_SOL_ACTION,
            Payload::new(ActionInvoke {
                node,
                action_id: action_id.to_string(),
                args,
            }),
        )?;
        self.pending_sol_ops
            .insert(corr, (action_id.to_string(), label.to_string()));
        Ok(corr)
    }

    /// 当前项目树镜像（视图/交树渲染源；`tree_changed` 快照 + 操作回执）。
    #[allow(dead_code)] // 视图读取在 5.x 接线
    pub fn tree_view(&self) -> Option<&TreeSnapshot> {
        #[cfg(test)]
        if let Some(snap) = self.tree_view_override.as_ref() {
            return Some(snap);
        }
        self.tree_view.as_ref()
    }

    /// 某仓的行徽标状态（None = 未观测 → 视图渲染未知灰）。
    pub fn repo_badge(&self, path: &str) -> Option<RepoState> {
        self.repo_status
            .get(&solution_service::contract::badge_key(path))
            .copied()
    }

    /// **资产视图镜像**（change asset-service task 4.2）——
    /// `AssetOverview` 的唯一渲染源（服务发布, 本层只收不造）。
    #[allow(dead_code)] // 任务 4.4 面板改读镜像后消费
    pub fn asset_view(&self) -> Option<&AstTreeSnapshot> {
        self.asset_view.as_ref()
    }

    /// 全量注册 ask（change asset-service 4.3）—— 取代对 `AssetManager`
    /// 的直调。**提交失败（服务尚未 Available）返回 Err 且不记状态**，
    /// 调用方下次 pump 重试（`sync_asset_registration` 的 `last_handoff`
    /// 守卫按"成功才记"实现 ⇒ 天然自愈）。
    pub fn submit_asset_register(
        &mut self,
        reg: AssetRegistration,
    ) -> Result<Corr, service_manager::RouteError> {
        #[cfg(test)]
        {
            self.asset_register_sends += 1;
        }
        self.listener.submit(
            Route::Service("asset".into()),
            KIND_ASSET_REGISTER,
            Payload::new(reg),
        )
    }

    /// 显式刷新 ask（⟳；supersede 在途、重读 filter 源）。
    pub fn submit_asset_refresh(&mut self) -> Result<Corr, service_manager::RouteError> {
        #[cfg(test)]
        {
            self.asset_refresh_sends += 1;
        }
        self.listener.submit(
            Route::Service("asset".into()),
            KIND_ASSET_REFRESH,
            Payload::new(AssetRefreshReq),
        )
    }

    /// 服务侧资产动作的 ask 通道（`KIND_ASSET_ACTION`）。
    ///
    /// **当前无调用方**：asset 的两个动作都标 `ExecutedBy::View`，视图
    /// 本地执行即可（design D5）。保留为未来服务侧动作的**唯一写入口**，
    /// 好让 `asset_action_sends == 0` 这条不变量有确定的递增点。
    #[allow(dead_code)] // 服务侧资产动作落地后由视图调用
    pub fn submit_asset_action(
        &mut self,
        node: Option<String>,
        action_id: String,
    ) -> Result<Corr, service_manager::RouteError> {
        #[cfg(test)]
        {
            self.asset_action_sends += 1;
        }
        self.listener.submit(
            Route::Service("asset".into()),
            KIND_ASSET_ACTION,
            Payload::new(asset_service::contract::ActionInvoke { node, action_id }),
        )
    }

    /// lua 符号搜索 ask（实时搜索 = 每次输入变化一发；task 2.4）。**新
    /// submit 覆盖清理旧 corr** — 旧回执/旧失败按陈旧处理（静默）。
    pub fn submit_lua_search(
        &mut self,
        query: String,
    ) -> Result<Corr, service_manager::RouteError> {
        self.pending_search.clear();
        let corr = self.listener.submit(
            Route::Service("lua".into()),
            KIND_LUA_SEARCH,
            Payload::new(SearchReq {
                query: query.clone(),
            }),
        )?;
        self.pending_search.insert(corr, query);
        Ok(corr)
    }

    /// lua root 注入 ask（task 2.4；design D7）：用户操作一律 ask
    /// （spec: GUI user operations report failures）——同步 fail-fast 与
    /// 回执失败都点名进 notice；受理后索引经推送推进。
    pub fn submit_lua_set_roots(
        &mut self,
        roots: Vec<PathBuf>,
    ) -> Result<Corr, service_manager::RouteError> {
        match self.listener.submit(
            Route::Service("lua".into()),
            KIND_LUA_SET_ROOTS,
            Payload::new(SetRootsReq { roots }),
        ) {
            Ok(corr) => {
                self.pending_ops.insert(corr, (CtrlOp::LuaSetRoots, "注入"));
                Ok(corr)
            }
            Err(e) => {
                // 同步失败 (loading/未装载/离线): 立即点名 — spec scenario
                // "Injection while the service is unavailable"。
                push_notice(&mut self.notices, None, format!("注入失败: {e}"));
                Err(e)
            }
        }
    }

    /// 书信视图镜像（`missive.changed` 落点；`MissivesPanel` 渲染源）。
    pub fn missive_view(&self) -> Option<&MissiveSnapshot> {
        self.missive_view.as_ref()
    }

    /// 绑定/切换书信服务的工作区（tell）。
    ///
    /// **成功才记** —— 服务尚未 Available 时 tell 会被 fail-fast 拒，
    /// 调用方（pump 周期）下次自愈重试（asset 注册同款纪律）。
    pub fn submit_missive_set_workspace(
        &mut self,
        workspace_dir: PathBuf,
    ) -> Result<(), service_manager::RouteError> {
        if self.missive_workspace.as_deref() == Some(workspace_dir.as_path()) {
            return Ok(());
        }
        let env = Envelope::new(
            Route::Service("missive".into()),
            self.listener.address().clone(),
            KIND_MISSIVE_SET_WORKSPACE,
            Payload::new(MissiveSetWorkspaceReq {
                workspace_dir: workspace_dir.clone(),
            }),
        );
        self.manager.tell(env)?;
        self.missive_workspace = Some(workspace_dir);
        Ok(())
    }

    /// debug 结构化调用的 ask 通道（唯一书信写入口；本期只有 debug 消费）。
    ///
    /// 在途 corr 入账 `pending_missive_debug` —— 回执 / 路由失败都落
    /// `missive_debug_result` 供视图按序号消费（spec: 服务拒绝可见）。
    pub fn submit_missive_op(
        &mut self,
        kind: &'static str,
        payload: Payload,
    ) -> Result<Corr, service_manager::RouteError> {
        let corr = self
            .listener
            .submit(Route::Service("missive".into()), kind, payload)?;
        self.pending_missive_debug = Some(corr);
        Ok(corr)
    }

    /// debug 视图消费的最近回执 `(序号, 结果)`。
    pub fn missive_debug_result(&self) -> Option<(u64, MissiveOpResult)> {
        self.missive_debug_result.clone()
    }

    /// lua 索引快照镜像（`lua.index_changed` 落点；`AppLuaHost` 读取源）。
    pub fn lua_view(&self) -> Option<&IndexSnapshot> {
        self.lua_view.as_ref()
    }

    /// cpp root 注入 ask（change cpp-language-service 4.1；design D7/D10）：
    /// workspace 随 ask 携带（服务据此读 `.balabala.clangd.json`）。同步
    /// fail-fast 与回执失败都点名进 notice（lua 同款纪律）。
    #[allow(dead_code)] // 生产首个消费方: 4.2 AppCppHost (release 构建 4.2 前仅测试用)
    pub fn submit_cpp_set_roots(
        &mut self,
        roots: Vec<PathBuf>,
        workspace_dir: Option<PathBuf>,
    ) -> Result<Corr, service_manager::RouteError> {
        match self.listener.submit(
            Route::Service("cpp".into()),
            KIND_CPP_SET_ROOTS,
            Payload::new(CppSetRootsReq {
                roots,
                workspace_dir,
            }),
        ) {
            Ok(corr) => {
                self.pending_ops
                    .insert(corr, (CtrlOp::CppSetRoots, "C++ 注入"));
                Ok(corr)
            }
            Err(e) => {
                push_notice(&mut self.notices, None, format!("C++ 注入失败: {e}"));
                Err(e)
            }
        }
    }

    /// cpp 符号搜索 ask（4.1；实时搜索 = 每次输入变化一发）。**新 submit
    /// 只清本域台账** — cpp 与 lua 分账, 两会话互不清除对方在途 corr。
    #[allow(dead_code)] // 生产首个消费方: 4.2 AppCppHost
    pub fn submit_cpp_search(
        &mut self,
        query: String,
    ) -> Result<Corr, service_manager::RouteError> {
        self.pending_cpp_search.clear();
        let corr = self.listener.submit(
            Route::Service("cpp".into()),
            KIND_CPP_SEARCH,
            Payload::new(CppSearchReq {
                query: query.clone(),
            }),
        )?;
        self.pending_cpp_search.insert(corr, query);
        Ok(corr)
    }

    /// clangd 安装目录配置 ask（4.1；design D6/D10）：面板无写路径 —
    /// 校验/落盘全在服务，`Err` → notice 点名操作。
    #[allow(dead_code)] // 生产首个消费方: 5.1 AppClangdHost
    pub fn submit_cpp_set_clangd_path(
        &mut self,
        workspace_dir: PathBuf,
        clangd_dir: PathBuf,
    ) -> Result<Corr, service_manager::RouteError> {
        match self.listener.submit(
            Route::Service("cpp".into()),
            KIND_CPP_SET_CLANGD_PATH,
            Payload::new(SetClangdPathReq {
                workspace_dir,
                clangd_dir,
            }),
        ) {
            Ok(corr) => {
                self.pending_ops
                    .insert(corr, (CtrlOp::CppSetClangdPath, "clangd 配置"));
                Ok(corr)
            }
            Err(e) => {
                push_notice(&mut self.notices, None, format!("clangd 配置失败: {e}"));
                Err(e)
            }
        }
    }

    /// cpp watch 握手 tell（4.1）：Available 时由 pump 补发（ws=None）；
    /// 配置面板开面板时带当前 workspace 补发（design D10 — 服务重载
    /// 配置并即推快照，面板预填源）。
    #[allow(dead_code)] // 生产首个消费方: 5.1 AppClangdHost::bind
    pub fn submit_cpp_watch(
        &mut self,
        workspace_dir: Option<PathBuf>,
    ) -> Result<(), service_manager::RouteError> {
        let env = Envelope::new(
            Route::Instance(self.cpp_id),
            self.listener.address().clone(),
            KIND_CPP_WATCH,
            Payload::new(CppWatchReq { workspace_dir }),
        );
        self.manager.tell(env)
    }

    /// cpp 索引快照镜像（`cpp.index_changed` 落点；CppIndexView 与
    /// clangd 配置面板读取源）。
    #[allow(dead_code)] // 生产首个消费方: 4.2/5.1 宿主实现
    pub fn cpp_view(&self) -> Option<&CppIndexSnapshot> {
        self.cpp_view.as_ref()
    }

    /// cpp 搜索结果镜像: (回显 query, 命中)——视图按当前输入比对新鲜度。
    #[allow(dead_code)] // 生产首个消费方: 4.2 AppCppHost
    pub fn cpp_hits(&self) -> Option<&(String, Vec<CppSymbolHit>)> {
        self.cpp_hits.as_ref()
    }

    /// lua 搜索结果镜像: (回显 query, 命中)——视图按当前输入比对新鲜度。
    pub fn lua_hits(&self) -> Option<&(String, Vec<SymbolHit>)> {
        self.lua_hits.as_ref()
    }

    /// 测试缝: 注入项目树镜像 (无头测试不经真实 load 时的视图数据源;
    /// 优先于真实镜像, 不被服务首推空快照踩掉)。
    #[cfg(test)]
    pub(crate) fn set_tree_view_for_test(&mut self, snap: TreeSnapshot) {
        self.tree_view_override = Some(snap);
    }

    /// solution load ask（打开链路；**pull 模式纪律**——回执经泵落
    /// [`Self::take_load_result`] 由调用点轮询拉取，不经 oneshot await：
    /// 确定性测试调度器禁止外线程唤醒，design D8）。
    pub fn submit_solution_load(
        &mut self,
        payload: Payload,
    ) -> Result<Corr, service_manager::RouteError> {
        let corr = self
            .listener
            .submit(Route::Service("solution".into()), KIND_LOAD, payload)?;
        self.pending_loads.insert(corr);
        Ok(corr)
    }

    /// 按 corr 取走一条 load 回执（打开链路轮询）。
    pub fn take_load_result(&mut self, corr: Corr) -> Option<SolOpResult> {
        let ix = self.load_results.iter().position(|(c, _)| *c == corr)?;
        Some(self.load_results.remove(ix).1)
    }

    /// 放弃一条 load（超时收尾：摘台账，迟到回执将被无主丢弃）。
    pub fn abandon_load(&mut self, corr: Corr) {
        self.pending_loads.remove(&corr);
    }

    /// 取走失败 notice `(action_id, 文案)`（app 消费 → `app.notice`;
    /// action_id 供表单签行内错误路由 — design D7）。
    #[allow(dead_code)] // task 3.2 app.notice 接线
    pub fn take_notices(&mut self) -> Vec<(Option<String>, String)> {
        std::mem::take(&mut self.notices)
    }

    /// 取走控制成功回执（app 据此切 console tab；失败已入 notice）。
    pub fn take_successes(&mut self) -> Vec<CtrlOp> {
        std::mem::take(&mut self.successes)
    }

    /// 取走 solution 操作成功回执的 **action_id**（表单签自关消费 —
    /// design D7: 按 id 配对, 不按 label 文案）。
    pub fn take_sol_successes(&mut self) -> Vec<String> {
        std::mem::take(&mut self.sol_successes)
    }

    /// 当前会话投影镜像（solution-overview/active 渲染源）。
    #[allow(dead_code)] // task 3.2 solution-overview/active 接线
    pub fn sessions_view(&self) -> Option<&SessionView> {
        self.sessions_view.as_ref()
    }

    /// GUI 用户操作的 ask 通道（约定：**一律 ask，不 tell**，D6）。
    /// 返回 executor-agnostic future，gpui executor 可直接 await。
    /// （6.2 验收边界：状态页/按钮 UX 归后续 GUI spec change，本 change 只
    /// 备好 ask 通道并测通；届时用户操作从 UI 调此方法。）
    #[allow(dead_code)] // UI 接入属后续 change — 通道已测通, 非死码
    pub fn ask_core(
        &self,
        seq: u64,
    ) -> impl Future<Output = Result<CorePong, service_manager::RouteError>> + Send + 'static {
        let env = service_manager::Envelope::new(
            Route::Instance(self.core_id),
            self.listener.address().clone(),
            "core.ping",
            Payload::new(CorePing(seq)),
        );
        let fut = self.manager.call(env); // 'static,急切分发 (D9)
        async move {
            let payload = fut.await?;
            payload.downcast::<CorePong>().copied().ok_or(
                service_manager::RouteError::TypeMismatch {
                    expected: "service_layer::CorePong",
                },
            )
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use agent_service::contract::SelectReq;
    use lua_language_service::IndexPhase;
    use service_manager::Address;
    use std::time::{Duration, Instant};

    /// 1.2: demo 与 agent 契约 marker 类型身份互异（类判据不串味）。
    ///
    /// 功能：断言两个契约 marker 铸出的 `ContractId` 不同。
    /// 输入：无。
    /// 输出：断言通过。
    #[test]
    fn contract_markers_are_distinct() {
        assert_ne!(
            ContractId::of::<contracts::demo::DemoContract>(),
            ContractId::of::<AgentContract>()
        );
    }

    fn wait_until(mut cond: impl FnMut() -> bool, timeout: Duration) -> bool {
        let deadline = Instant::now() + timeout;
        loop {
            if cond() {
                return true;
            }
            if Instant::now() >= deadline {
                return false;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    fn temp_scan(tag: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "smf-gui-{tag}-{}-{:04x}",
            std::process::id(),
            (Instant::now().elapsed().as_nanos() ^ 0x5155) as u16
        ));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn bootstrap_loads_core_fake_and_subscribes() {
        let dir = temp_scan("boot");
        let mut layer = ServiceLayer::bootstrap(&dir).expect("bootstrap");
        assert!(
            layer.manager.has_service(&"core.fake".into()),
            "Catalog 登记"
        );
        assert!(
            layer.manager.has_service(&"asset".into()),
            "Catalog 登记 asset"
        );
        assert_eq!(
            layer.manager.instance_count(),
            7,
            "core.fake + agent + solution + asset + lua + cpp + missives 均已装载"
        );

        // init 完成 (loading → available 事件应达订阅者)
        assert!(
            wait_until(
                || {
                    layer.pump();
                    layer.states.get(&layer.core_id) == Some(&ServiceState::Available)
                },
                Duration::from_secs(3)
            ),
            "状态翻转经订阅路由到达 GUI mailbox: {:?}",
            layer.states
        );
        assert!(layer.events_seen >= 1);

        // ask (GUI 用户操作约定): typed 一问一答
        let pong = futures::executor::block_on(layer.ask_core(41)).expect("ask ok");
        assert_eq!(pong, CorePong(41));
        std::fs::remove_dir_all(&dir).ok();
    }

    /// change asset-service task 3.4: 资产域服务注册/装载 + 状态翻转到达
    /// pump。（验证替代 `cargo run`：无头环境无法断言 GUI 内的 running。）
    #[test]
    fn asset_service_loads_and_reports_state() {
        let dir = temp_scan("asset-boot");
        let mut layer = ServiceLayer::bootstrap(&dir).expect("bootstrap");

        assert!(
            layer.manager.has_service(&"asset".into()),
            "Catalog 登记 asset"
        );
        assert_eq!(
            layer.manager.instance_count(),
            7,
            "core.fake + agent + solution + asset + lua + cpp + missives 均已装载"
        );
        assert!(
            wait_until(
                || {
                    layer.pump();
                    layer.states.get(&layer.asset_id) == Some(&ServiceState::Available)
                },
                Duration::from_secs(3)
            ),
            "asset 状态翻转经订阅到达 GUI mailbox: {:?}",
            layer.states
        );
        std::fs::remove_dir_all(&dir).ok();
    }

    /// change lua-language-service-bus task 2.1: Lua 索引域服务注册/装载
    /// + 状态翻转到达 pump（design D6: 注册不门控, 与其它域服务同流程）。
    #[test]
    fn lua_service_loads_and_reports_state() {
        let dir = temp_scan("lua-boot");
        let mut layer = ServiceLayer::bootstrap(&dir).expect("bootstrap");

        assert!(layer.manager.has_service(&"lua".into()), "Catalog 登记 lua");
        assert_eq!(
            layer.manager.instance_count(),
            7,
            "core.fake + agent + solution + asset + lua + cpp + missives 均已装载"
        );
        assert!(
            wait_until(
                || {
                    layer.pump();
                    layer.states.get(&layer.lua_id) == Some(&ServiceState::Available)
                },
                Duration::from_secs(3)
            ),
            "lua 状态翻转经订阅到达 GUI mailbox: {:?}",
            layer.states
        );
        std::fs::remove_dir_all(&dir).ok();
    }

    /// change add-missive-service task 4.1: 书信服务注册/装载 + 状态翻转到达
    /// pump（与 asset/lua/cpp 同流程）。
    #[test]
    fn missive_service_loads_and_reports_state() {
        let dir = temp_scan("missives-boot");
        let mut layer = ServiceLayer::bootstrap(&dir).expect("bootstrap");

        assert!(
            layer.manager.has_service(&"missive".into()),
            "Catalog 登记 missives"
        );
        assert!(
            wait_until(
                || {
                    layer.pump();
                    layer.states.get(&layer.missive_id) == Some(&ServiceState::Available)
                },
                Duration::from_secs(3)
            ),
            "missives 状态翻转经订阅到达 GUI mailbox: {:?}",
            layer.states
        );
        std::fs::remove_dir_all(&dir).ok();
    }

    /// change add-missive-service task 4.2: `missive.changed` 收包 → 镜像可读
    /// （**端到端**：真实服务真落 SQLite、经 watch 推达）。
    #[test]
    fn missive_changed_fills_the_mirror() {
        use missive_service::contract::{Actor, ActorType, CreateReq, KIND_CREATE};

        let dir = temp_scan("missives-mirror");
        let mut layer = ServiceLayer::bootstrap(&dir).expect("bootstrap");
        assert!(
            wait_until(
                || {
                    layer.pump();
                    layer.states.get(&layer.missive_id) == Some(&ServiceState::Available)
                },
                Duration::from_secs(3)
            ),
            "missives 服务应可用"
        );
        // 绑定工作区（tell）→ 服务在阻塞池内开库（给足落地时间）。
        layer
            .submit_missive_set_workspace(dir.clone())
            .expect("bind workspace");
        let _ = wait_until(
            || {
                layer.pump();
                false
            },
            Duration::from_millis(300),
        );
        layer
            .listener
            .submit(
                Route::Service("missive".into()),
                KIND_CREATE,
                Payload::new(CreateReq {
                    title: "mirror missive".into(),
                    content: "c".into(),
                    from: Actor {
                        kind: ActorType::Agent,
                        id: "agent-1".into(),
                    },
                    to: Actor {
                        kind: ActorType::User,
                        id: "operator".into(),
                    },
                    solution: None,
                    project: None,
                    prev: None,
                }),
            )
            .expect("create submit");

        assert!(
            wait_until(
                || {
                    layer.pump();
                    layer
                        .missive_view()
                        .is_some_and(|v| v.missives.iter().any(|t| t.title == "mirror missive"))
                },
                Duration::from_secs(5)
            ),
            "创建落地后镜像应可读, 当前 = {:?}",
            layer.missive_view()
        );
        std::fs::remove_dir_all(&dir).ok();
    }

    /// change lua-language-service-bus task 2.2: lua watch 握手时序——
    /// Available 前不发、Available 后恰好一次（`lua_watch_sent` 守卫）。
    #[test]
    fn lua_watch_handshake_sent_once_on_available() {
        let dir = temp_scan("lua-watch");
        let mut layer = ServiceLayer::bootstrap(&dir).expect("bootstrap");
        let count = |layer: &ServiceLayer| {
            layer
                .manager
                .trace_entries()
                .iter()
                .filter(|t| t.kind == KIND_LUA_WATCH && t.to == Route::Instance(layer.lua_id))
                .count()
        };
        layer.pump();
        // loading 期 (lua 尚未 Available) 不得发握手。
        if layer.states.get(&layer.lua_id) != Some(&ServiceState::Available) {
            assert_eq!(count(&layer), 0, "loading 期不发握手");
        }
        assert!(
            wait_until(
                || {
                    layer.pump();
                    count(&layer) >= 1
                },
                Duration::from_secs(3)
            ),
            "Available 后握手发出: {:?}",
            layer.states
        );
        // 多泵几次 → 仍恰好一次（一次性守卫）。
        for _ in 0..10 {
            layer.pump();
        }
        assert_eq!(count(&layer), 1, "握手恰好一次");
        std::fs::remove_dir_all(&dir).ok();
    }

    // ---------- change lua-language-service-bus 2.3/2.4: 镜像与回执 ----------

    /// 向 GUI mailbox 投一封构造信封并泵一次（端到端替身）。
    ///
    /// **corr = Some 走 Router pending 销账**（回复路径, D5/D6 不按 to
    /// 寻址）——corr 不在 pending 表 = 未知回执, Router 层即拒（纵深防御）。
    fn craft_and_pump(
        layer: &mut ServiceLayer,
        kind: &'static str,
        payload: Payload,
        corr: Corr,
    ) -> Result<(), service_manager::RouteError> {
        let env = Envelope::new(
            Route::Instance(layer.listener.id()),
            Address::instance(layer.lua_id),
            kind,
            payload,
        )
        .with_corr(corr);
        layer.manager.tell(env)?;
        layer.pump();
        Ok(())
    }

    /// 端到端: 真服务真注入 → 推送经 pump 落镜像 (InProgress → Idle +
    /// 诊断带内), 成功路径零噪音; 搜索回执落镜像且 query 回显。
    #[test]
    fn lua_injection_flow_fills_mirror_with_diagnostics() {
        let dir = temp_scan("lua-flow");
        let mut layer = ServiceLayer::bootstrap(&dir).expect("bootstrap");
        assert!(
            wait_until(
                || {
                    layer.pump();
                    layer.states.get(&layer.lua_id) == Some(&ServiceState::Available)
                },
                Duration::from_secs(3)
            ),
            "lua Available"
        );

        // 带语法错误 + 可搜符号的 fixture。
        let ws = std::env::temp_dir().join(format!("lua-svc-flow-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&ws);
        std::fs::create_dir_all(&ws).expect("mkdir ws");
        std::fs::write(ws.join("broken.lua"), "local x = (\n").expect("write broken");
        std::fs::write(ws.join("good.lua"), "function mirror_hit_fn()\nend\n").expect("write good");

        layer
            .submit_lua_set_roots(vec![ws.clone()])
            .expect("注入 ask 已受理");
        assert!(
            wait_until(
                || {
                    layer.pump();
                    layer
                        .lua_view
                        .as_ref()
                        .is_some_and(|s| s.status.phase == IndexPhase::Idle)
                },
                Duration::from_secs(30)
            ),
            "镜像推进到 Idle: {:?}",
            layer.lua_view
        );
        let snap = layer.lua_view.as_ref().expect("镜像在场");
        assert!(snap.status.file_count >= 1, "完成态含文件数");
        assert!(snap.status.elapsed_ms.is_some(), "完成态含耗时");
        assert!(!snap.diagnostics.is_empty(), "镜像携带诊断");
        assert!(
            snap.diagnostics[0].file.ends_with("broken.lua"),
            "诊断定位到坏文件: {:?}",
            snap.diagnostics[0]
        );
        assert!(layer.take_notices().is_empty(), "成功路径零噪音");

        // 搜索回执落镜像 (query 回显 + 命中)。
        layer
            .submit_lua_search("mirror_hit".into())
            .expect("search ask");
        assert!(
            wait_until(
                || {
                    layer.pump();
                    layer.lua_hits.is_some()
                },
                Duration::from_secs(5)
            ),
            "搜索回执落镜像"
        );
        let (q, hits) = layer.lua_hits.as_ref().expect("镜像在场");
        assert_eq!(q, "mirror_hit", "query 回显");
        assert!(
            hits.iter().any(|h| h.name == "mirror_hit_fn"),
            "命中真实符号: {hits:?}"
        );

        std::fs::remove_dir_all(&ws).ok();
        std::fs::remove_dir_all(&dir).ok();
    }

    /// 陈旧回执不覆盖: 新 submit 覆盖清理旧 corr → 旧回执一律丢
    /// (design D3)。
    ///
    /// **确定性编排**: 两次哑 ask 打到 core.fake（未知 kind → reject,
    /// 不回信封, corr 留在 Router pending），台账手工等价
    /// `submit_lua_search` 的 clear+insert——回执全部由 craft 提供,
    /// 消除与真服务回执的竞态（真路径由
    /// `lua_injection_flow_fills_mirror_with_diagnostics` 覆盖）。
    #[test]
    fn stale_search_reply_is_dropped() {
        let dir = temp_scan("lua-stale-reply");
        let mut layer = ServiceLayer::bootstrap(&dir).expect("bootstrap");
        assert!(
            wait_until(
                || {
                    layer.pump();
                    layer.states.get(&layer.lua_id) == Some(&ServiceState::Available)
                },
                Duration::from_secs(3)
            ),
            "lua Available"
        );

        let c1 = layer
            .listener
            .submit(
                Route::Instance(layer.core_id),
                "mystery.one",
                Payload::new(1u8),
            )
            .expect("哑 ask c1");
        layer.pending_search.clear();
        layer.pending_search.insert(c1, "q1".into());
        let c2 = layer
            .listener
            .submit(
                Route::Instance(layer.core_id),
                "mystery.two",
                Payload::new(1u8),
            )
            .expect("哑 ask c2");
        layer.pending_search.clear(); // 新 submit 覆盖清理旧 corr
        layer.pending_search.insert(c2, "q2".into());
        assert_ne!(c1, c2, "corr 单调");

        // 迟到的 q1 回执 (corr 已被覆盖清理) → 丢, 镜像不动。
        craft_and_pump(
            &mut layer,
            KIND_LUA_SEARCH_REPLY,
            Payload::new(SearchHits {
                query: "q1".into(),
                hits: vec![],
            }),
            c1,
        )
        .expect("c1 仍在 Router pending — 回执可达 GUI");
        assert!(layer.lua_hits.is_none(), "陈旧回执不得落镜像");
        assert!(layer.take_notices().is_empty(), "陈旧回执零噪音");

        // 当前 corr 回执 → 落。
        craft_and_pump(
            &mut layer,
            KIND_LUA_SEARCH_REPLY,
            Payload::new(SearchHits {
                query: "q2".into(),
                hits: vec![],
            }),
            c2,
        )
        .expect("c2 回执可达 GUI");
        assert_eq!(
            layer.lua_hits.as_ref().map(|(q, _)| q.as_str()),
            Some("q2"),
            "当前回执落镜像"
        );

        // 未知 corr 回执: Router 层即拒 (pending 表无此 corr) — GUI
        // 永远收不到, 镜像不动; 这是 pending_search 之外的第二道防线。
        craft_and_pump(
            &mut layer,
            KIND_LUA_SEARCH_REPLY,
            Payload::new(SearchHits {
                query: "q3".into(),
                hits: vec![],
            }),
            Corr(999_999),
        )
        .expect_err("未知 corr 回执应被 Router 拒");
        assert_eq!(
            layer.lua_hits.as_ref().map(|(q, _)| q.as_str()),
            Some("q2"),
            "未知 corr 回执不达 GUI"
        );

        std::fs::remove_dir_all(&dir).ok();
    }

    /// search 失败 (route error) 静默: 零 notice、镜像不动 —
    /// spec: no error is shown。（哑 ask 持 pending，同上消除竞态。）
    #[test]
    fn search_route_error_is_silent() {
        let dir = temp_scan("lua-search-err");
        let mut layer = ServiceLayer::bootstrap(&dir).expect("bootstrap");
        assert!(
            wait_until(
                || {
                    layer.pump();
                    layer.states.get(&layer.lua_id) == Some(&ServiceState::Available)
                },
                Duration::from_secs(3)
            ),
            "lua Available"
        );

        let corr = layer
            .listener
            .submit(
                Route::Instance(layer.core_id),
                "mystery.search",
                Payload::new(1u8),
            )
            .expect("哑 ask");
        layer.pending_search.clear();
        layer.pending_search.insert(corr, "q".into());
        craft_and_pump(
            &mut layer,
            KIND_ROUTE_ERROR,
            Payload::new(service_manager::RouteError::Timeout),
            corr,
        )
        .expect("route error 经 pending 销账可达 GUI");
        assert!(
            layer.take_notices().is_empty(),
            "search 失败零 notice (spec: no error is shown)"
        );
        assert!(layer.lua_hits.is_none(), "失败不落镜像");

        std::fs::remove_dir_all(&dir).ok();
    }

    /// 注入失败点名: 服务离线时同步 fail-fast → "注入失败: …" notice
    /// (spec: failure ... surfaced as a failure notice naming the
    /// operation)。
    #[test]
    fn set_roots_unavailable_surfaces_named_notice() {
        let dir = temp_scan("lua-set-err");
        let mut layer = ServiceLayer::bootstrap(&dir).expect("bootstrap");
        assert!(
            wait_until(
                || {
                    layer.pump();
                    layer.states.get(&layer.lua_id) == Some(&ServiceState::Available)
                },
                Duration::from_secs(3)
            ),
            "lua Available"
        );

        layer.manager.disable(layer.lua_id).expect("disable lua");
        layer
            .submit_lua_set_roots(vec![PathBuf::from("/tmp")])
            .expect_err("离线目标应同步失败");
        let notices = layer.take_notices();
        assert_eq!(notices.len(), 1, "点名一条失败 notice: {notices:?}");
        assert!(
            notices[0].1.contains("注入失败"),
            "文案点名操作: {:?}",
            notices[0]
        );

        std::fs::remove_dir_all(&dir).ok();
    }

    /// change asset-service task 4.2: `asset.tree_changed` 收包 → 镜像可读
    /// 且内容完整（**端到端**：真实服务真枚举、经 watch 推达）。
    #[test]
    fn asset_tree_changed_fills_the_mirror() {
        use asset_service::contract::{
            AssetRegistration, AssetState, KIND_WATCH, ModuleRegistration, ProjectRegistration,
            WatchReq,
        };

        let dir = temp_scan("asset-mirror");
        let proj = dir.join("proj");
        std::fs::create_dir_all(&proj).unwrap();
        std::fs::write(proj.join("main.rs"), "fn main() {}").unwrap();

        let mut layer = ServiceLayer::bootstrap(&dir).expect("bootstrap");
        assert!(
            wait_until(
                || {
                    layer.pump();
                    layer.states.get(&layer.asset_id) == Some(&ServiceState::Available)
                },
                Duration::from_secs(3)
            ),
            "asset 服务应可用"
        );

        // watch 握手（`from` = GUI mailbox ⇒ 服务记为订阅者）
        let watch = Envelope::new(
            Route::Instance(layer.asset_id),
            layer.listener.address().clone(),
            KIND_WATCH,
            Payload::new(WatchReq),
        );
        layer.manager.tell(watch).expect("watch tell");

        // 全量注册一个真实项目根
        let reg = AssetRegistration {
            workspace_dir: dir.clone(),
            projects: vec![ProjectRegistration {
                name: "proj".into(),
                root: proj.clone(),
                is_git: false,
                // 纯结构 — 过滤集由服务按 is_git+root 现场供给 (design D3)
                modules: vec![ModuleRegistration {
                    name: "proj".into(),
                    root: proj.clone(),
                    children: Vec::new(),
                }],
            }],
        };
        layer
            .listener
            .submit(
                Route::Service("asset".into()),
                asset_service::contract::KIND_REGISTER,
                Payload::new(reg),
            )
            .expect("register submit");

        // 枚举落地 → tell → pump → 镜像
        assert!(
            wait_until(
                || {
                    layer.pump();
                    matches!(
                        layer.asset_view().map(|v| &v.state),
                        Some(AssetState::Forest { .. })
                    )
                },
                Duration::from_secs(5)
            ),
            "枚举落地后镜像应可读, 当前 = {:?}",
            layer.asset_view().map(|v| &v.state)
        );

        let snap = layer.asset_view().expect("镜像存在");
        match &snap.state {
            AssetState::Forest { nodes } => {
                assert_eq!(nodes.len(), 1, "根节点数 = 注册的项目数");
                assert_eq!(nodes[0].label, "proj");
                assert!(nodes[0].id.ends_with("proj"), "根 = 项目目录");
                let mut found = false;
                fn walk(n: &asset_service::contract::AssetNode, hit: &mut bool) {
                    if n.label == "main.rs" {
                        *hit = true;
                    }
                    for c in &n.children {
                        walk(c, hit);
                    }
                }
                for root_node in nodes {
                    walk(root_node, &mut found);
                }
                assert!(
                    found,
                    "内容完整 — 枚举产物应含 main.rs, 实为 {:?}",
                    nodes[0].children
                );
            }
            other => panic!("应为 Forest, 实为 {other:?}"),
        }
        assert!(snap.generation >= 2, "失效 +1、落地 +1");
        std::fs::remove_dir_all(&dir).ok();
    }

    /// change agent-service task 1.3: agent 薄服务注册/装载 + 状态事件到 pump。
    #[test]
    fn agent_service_loads_and_reports_state() {
        let dir = temp_scan("agent-boot");
        let mut layer = ServiceLayer::bootstrap(&dir).expect("bootstrap");
        assert!(
            layer.manager.has_service(&"agent".into()),
            "Catalog 登记 agent"
        );
        assert_eq!(
            layer.manager.instance_count(),
            7,
            "core.fake + agent + solution + asset + lua + cpp + missives"
        );
        assert_ne!(layer.agent_id, layer.core_id, "实例 id 独立分配");

        // loading → available 翻转经订阅路由到达 GUI mailbox
        assert!(
            wait_until(
                || {
                    layer.pump();
                    layer.states.get(&layer.agent_id) == Some(&ServiceState::Available)
                },
                Duration::from_secs(3)
            ),
            "agent 状态翻转到 Available: {:?}",
            layer.states
        );
        assert!(layer.events_seen >= 1, "状态事件被 pump 消费");
        std::fs::remove_dir_all(&dir).ok();
    }

    /// change solution-service task 2.2 验证：create/configure 后树变更
    /// 通知到达且镜像更新（含注册门控对 handoff 的收缩）。
    #[test]
    fn solution_tree_changed_reaches_mirror() {
        use solution_service::contract::{
            ACTION_CONFIGURE_REGISTER, ACTION_CREATE, ConfigureReq, CreateReq, LoadReq,
        };

        let dir = temp_scan("sol-mirror");
        let mut layer = ServiceLayer::bootstrap(&dir).expect("bootstrap");
        assert!(
            layer.manager.has_service(&"solution".into()),
            "Catalog 登记 solution"
        );
        assert_eq!(
            layer.manager.instance_count(),
            7,
            "core.fake + agent + solution + asset + lua + cpp + missives"
        );

        // solution Available + watch 握手 → 首推全量快照进镜像
        assert!(
            wait_until(
                || {
                    layer.pump();
                    layer.tree_view.is_some()
                },
                Duration::from_secs(3)
            ),
            "watch 握手后首推快照进镜像: {:?}",
            layer.states
        );

        // 绑定工作区 (design D5): create 的落盘目标来自 load 绑定,
        // 不再随请求带 workspace_dir — 不先 load 就 create 会拿到
        // "no workspace bound"。
        let load_corr = layer
            .submit_solution_load(Payload::new(LoadReq {
                workspace_dir: dir.clone(),
            }))
            .expect("submit load");
        assert!(
            wait_until(
                || {
                    layer.pump();
                    layer.take_load_result(load_corr).is_some()
                },
                Duration::from_secs(3)
            ),
            "load 落定 (绑定)"
        );

        // create: 真实项目目录（simple item 的 path 必须存在）
        let proj = dir.join("proj");
        std::fs::create_dir_all(&proj).unwrap();
        layer
            .submit_action(
                ACTION_CREATE,
                None,
                Some(Payload::new(CreateReq {
                    path: proj.clone(),
                    register_to_asset_manager: None,
                    git_enabled: None,
                })),
                "创建 solution",
            )
            .expect("submit create");
        assert!(
            wait_until(
                || {
                    layer.pump();
                    matches!(layer.tree_view, Some(ref t) if t.tree().projects.len() == 1)
                },
                Duration::from_secs(3)
            ),
            "create 后树变更通知到达且镜像更新"
        );
        assert_eq!(
            layer.tree_view.as_ref().unwrap().handoff().projects.len(),
            1,
            "默认双 true: 交树含新 project"
        );

        // configure: 关注册 → handoff 收缩, 全量集保留 (spec: Asset
        // registration flag gates project handoff)
        layer
            .submit_action(
                ACTION_CONFIGURE_REGISTER,
                // 目标单源 = node (design D4); 值在 args
                Some(solution_service::solution_node_id(&proj)),
                Some(Payload::new(ConfigureReq {
                    register_to_asset_manager: Some(false),
                    git_enabled: None,
                })),
                "配置 solution",
            )
            .expect("submit configure");
        assert!(
            wait_until(
                || {
                    layer.pump();
                    matches!(
                        layer.tree_view,
                        Some(ref t) if t.handoff().projects.is_empty() && t.tree().projects.len() == 1
                    )
                },
                Duration::from_secs(3)
            ),
            "configure 后门控交树收缩, solution 的 project 集保留"
        );
        std::fs::remove_dir_all(&dir).ok();
    }

    /// change agent-service task 3.1 (spec delta 场景 1 的 reply 路径):
    /// 控制回执 Err → notice 点名操作 + 台账清空无重复。
    #[test]
    fn failed_control_reply_shows_notice() {
        use agent_service::contract::SessionId;

        let dir = temp_scan("ctrl-notice");
        let mut layer = ServiceLayer::bootstrap(&dir).expect("bootstrap");

        // select 未知 id: 服务 available 前 submit 会 fail-fast (重试到可投)
        let mut submitted = false;
        assert!(
            wait_until(
                || {
                    layer.pump();
                    if !submitted {
                        let r = layer.submit_control(
                            Route::Instance(layer.agent_id),
                            CtrlOp::Select,
                            agent_service::contract::KIND_SELECT,
                            Payload::new(SelectReq(SessionId(999))),
                            "切换会话",
                        );
                        submitted = r.is_ok();
                    }
                    submitted && {
                        layer.pump();
                        !layer.notices.is_empty()
                    }
                },
                Duration::from_secs(3)
            ),
            "失败回执必须产生 notice"
        );

        let notices = layer.take_notices();
        assert!(
            notices[0].1.contains("切换会话"),
            "notice 点名操作: {notices:?}"
        );
        assert!(
            notices[0].1.contains("no such session"),
            "携带服务错误文案: {notices:?}"
        );

        // 台账已清: 后续 pump 无重复 notice
        layer.pump();
        assert!(layer.take_notices().is_empty(), "无重复 notice");
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn disable_event_visible_to_gui_pump() {
        let dir = temp_scan("disable");
        let mut layer = ServiceLayer::bootstrap(&dir).expect("bootstrap");
        if !wait_until(
            || {
                layer.pump();
                layer.states.get(&layer.core_id) == Some(&ServiceState::Available)
            },
            Duration::from_secs(3),
        ) {
            // 诊断: 启动状态事件未达 — 区分"发布前订阅未就位(事件丢)"vs"慢"
            let trace: Vec<String> = layer
                .manager
                .trace_entries()
                .iter()
                .filter(|t| t.kind == KIND_STATE_CHANGE)
                .map(|t| format!("{:?}:{}", t.direction, t.kind))
                .collect();
            let dead: Vec<String> = layer
                .manager
                .dead_letters()
                .iter()
                .map(|d| format!("{}:{:?}", d.kind, d.reason))
                .collect();
            panic!(
                "core.fake 启动 Available 事件未达 (3s): state_sent={trace:?} \
                 dead={dead:?} seen={} states={:?}",
                layer.events_seen, layer.states
            );
        }
        let seen_before = layer.events_seen;

        layer.manager.disable(layer.core_id).expect("disable");
        if !wait_until(
            || {
                layer.pump();
                layer.states.get(&layer.core_id) == Some(&ServiceState::Offline)
            },
            Duration::from_secs(3),
        ) {
            // 诊断: Offline 事件未达 — state_sent 含补发/启动/本次, 分辨卡点
            let trace: Vec<String> = layer
                .manager
                .trace_entries()
                .iter()
                .filter(|t| t.kind == KIND_STATE_CHANGE)
                .map(|t| format!("{:?}:{}", t.direction, t.kind))
                .collect();
            let dead: Vec<String> = layer
                .manager
                .dead_letters()
                .iter()
                .map(|d| format!("{}:{:?}", d.kind, d.reason))
                .collect();
            panic!(
                "disable Offline 事件未达 (3s): state_sent={trace:?} dead={dead:?} \
                 seen={} states={:?}",
                layer.events_seen, layer.states
            );
        }
        assert!(layer.events_seen > seen_before, "新事件被消费");
        std::fs::remove_dir_all(&dir).ok();
    }

    /// change solution-git-worktree 5.2: `KIND_GIT_OP_FINISHED` 收包 →
    /// 成功/失败两态各出一条以 action_id 命名的 notice；无 corr 事件
    /// 不进销账表 → 迟到无死信噪音 (design D1)。
    #[test]
    fn git_op_finished_produces_notice_without_dead_letter() {
        use solution_service::contract::{GitOpFinished, KIND_GIT_OP_FINISHED};

        let dir = temp_scan("git-finished");
        let mut layer = ServiceLayer::bootstrap(&dir).expect("bootstrap");
        assert!(
            wait_until(
                || {
                    layer.pump();
                    layer.states.get(&layer.solution_id) == Some(&ServiceState::Available)
                },
                Duration::from_secs(3)
            ),
            "solution 服务应可用"
        );

        let inject = |layer: &mut ServiceLayer, done: GitOpFinished| {
            layer
                .manager
                .tell(Envelope::new(
                    Route::Instance(layer.listener.id()),
                    Address::instance(layer.solution_id),
                    KIND_GIT_OP_FINISHED,
                    Payload::new(done),
                ))
                .expect("inject git op finished");
        };

        // 成功态 → notice 点名 action + 目标
        inject(
            &mut layer,
            GitOpFinished {
                action_id: "git.pull".into(),
                target: "/ws/proj".into(),
                ok: true,
                detail: String::new(),
                statuses: Vec::new(),
            },
        );
        assert!(
            wait_until(
                || {
                    layer.pump();
                    !layer.notices.is_empty()
                },
                Duration::from_secs(3)
            ),
            "成功事件应出 notice"
        );
        let (action, text) = layer.take_notices().pop().expect("notice 在场");
        assert_eq!(action.as_deref(), Some("git.pull"), "路由键 = action_id");
        assert!(
            text.starts_with("拉取完成") && text.contains("/ws/proj"),
            "文案用 label (D5): {text}"
        );

        // 成功带 detail（merge 摘要）→ 一并上屏 (spec: reports the result)
        inject(
            &mut layer,
            GitOpFinished {
                action_id: "git.pull".into(),
                target: "/ws/proj".into(),
                ok: true,
                detail: "Fast-forward".into(),
                statuses: Vec::new(),
            },
        );
        assert!(
            wait_until(
                || {
                    layer.pump();
                    !layer.notices.is_empty()
                },
                Duration::from_secs(3)
            ),
            "带 detail 的成功事件应出 notice"
        );
        let (_, text) = layer.take_notices().pop().expect("notice 在场");
        assert!(text.contains("Fast-forward"), "成功 detail 上屏: {text}");

        // 未知 id → 回退裸 id（未来新动作不崩文案）
        inject(
            &mut layer,
            GitOpFinished {
                action_id: "git.future_op".into(),
                target: "/ws/proj".into(),
                ok: false,
                detail: "boom".into(),
                statuses: Vec::new(),
            },
        );
        assert!(
            wait_until(
                || {
                    layer.pump();
                    !layer.notices.is_empty()
                },
                Duration::from_secs(3)
            ),
            "未知 id 事件应出 notice"
        );
        let (_, text) = layer.take_notices().pop().expect("notice 在场");
        assert!(
            text.starts_with("git.future_op失败"),
            "未知 id 回退裸 id: {text}"
        );

        // 失败态 → notice 点名 action + stderr 摘要
        inject(
            &mut layer,
            GitOpFinished {
                action_id: "git.push".into(),
                target: "/ws/proj".into(),
                ok: false,
                detail: "remote rejected: non-fast-forward".into(),
                statuses: Vec::new(),
            },
        );
        assert!(
            wait_until(
                || {
                    layer.pump();
                    !layer.notices.is_empty()
                },
                Duration::from_secs(3)
            ),
            "失败事件应出 notice"
        );
        let (action, text) = layer.take_notices().pop().expect("notice 在场");
        assert_eq!(action.as_deref(), Some("git.push"));
        assert!(
            text.starts_with("推送失败") && text.contains("non-fast-forward"),
            "文案用 label (D5): {text}"
        );

        // 迟到/无 corr: 事件不进 pending 表 → 零死信 (design D1)
        let dead_before = layer.manager.dead_letters().len();
        inject(
            &mut layer,
            GitOpFinished {
                action_id: "git.pull".into(),
                target: "/ws/proj".into(),
                ok: true,
                detail: String::new(),
                statuses: Vec::new(),
            },
        );
        assert!(
            wait_until(
                || {
                    layer.pump();
                    !layer.notices.is_empty()
                },
                Duration::from_secs(3)
            ),
            "重复事件照常出 notice"
        );
        layer.take_notices();
        assert_eq!(
            layer.manager.dead_letters().len(),
            dead_before,
            "无 corr 事件不得产生死信噪音"
        );
        std::fs::remove_dir_all(&dir).ok();
    }

    /// change solution-git-worktree (route_error 配对补全): solution 动作在途
    /// 收到 `KIND_ROUTE_ERROR`（超时/路由失败/reject）→ 与回执同款按
    /// action_id 点名出 notice（不落笼统文案）且 `pending_sol_ops` 台账
    /// 同步销账（design D7: id 路由, label 只进文案）；load 台账与无 corr
    /// 两支不受影响。
    ///
    /// 投递保真：带 corr 的 `tell` 走 router `complete()` 销账 → 按 pending
    /// 表投进提交者邮箱 —— 与真实超时路径（5s 定时器 `tx.try_send`）同一条
    /// 链。故先发**真 ask** 造出 pending（载荷类型对不上 → 服务第一支
    /// `reject` 静默丢弃, 不抢先回执），再合成 route_error 完成它；不等 5s。
    #[test]
    fn route_error_pairs_solution_action_ledger() {
        let dir = temp_scan("route-error-sol");
        let mut layer = ServiceLayer::bootstrap(&dir).expect("bootstrap");
        assert!(
            wait_until(
                || {
                    layer.pump();
                    layer.states.get(&layer.solution_id) == Some(&ServiceState::Available)
                },
                Duration::from_secs(3)
            ),
            "solution 服务应可用"
        );
        layer.take_notices();

        let ask = |layer: &mut ServiceLayer, kind: &'static str| -> Corr {
            layer
                .listener
                .submit(
                    Route::Service("solution".into()),
                    kind,
                    Payload::new(CorePing(1)), // 类型对不上 → 服务 reject, pending 留存
                )
                .expect("ask 应急切成功 (服务 Available)")
        };
        let inject_error = |layer: &mut ServiceLayer, corr: Option<Corr>| {
            let env = Envelope::new(
                Route::Instance(layer.listener.id()),
                Address::instance(layer.solution_id),
                KIND_ROUTE_ERROR,
                Payload::new(service_manager::RouteError::Timeout),
            );
            let env = match corr {
                Some(c) => env.with_corr(c),
                None => env,
            };
            layer.manager.tell(env).expect("route_error 投递");
        };

        // 支 1: solution 动作台账 → 点名 notice + 台账销账
        let corr = ask(&mut layer, KIND_SOL_ACTION);
        layer
            .pending_sol_ops
            .insert(corr, ("git.pull".into(), "拉取".into()));
        inject_error(&mut layer, Some(corr));
        assert!(
            wait_until(
                || {
                    layer.pump();
                    !layer.notices.is_empty()
                },
                Duration::from_secs(3)
            ),
            "route_error 应出点名 notice"
        );
        let (action, text) = layer.take_notices().pop().expect("notice 在场");
        assert_eq!(
            action.as_deref(),
            Some("git.pull"),
            "路由键 = action_id (D7)"
        );
        assert!(
            text.contains("拉取失败") && text.contains("timed out"),
            "{text}"
        );
        assert!(
            layer.pending_sol_ops.is_empty(),
            "route_error 配对后台账不悬挂 (防泄漏)"
        );

        // 支 2: load 台账 → 回执队列收 Err, 不出 notice (打开链路统一收口)
        let load_corr = layer
            .submit_solution_load(Payload::new(CorePing(1)))
            .expect("load ask 应急切成功");
        inject_error(&mut layer, Some(load_corr));
        assert!(
            wait_until(
                || {
                    layer.pump();
                    layer.load_results.iter().any(|(c, _)| *c == load_corr)
                },
                Duration::from_secs(3)
            ),
            "load 链路 route_error 应进回执队列"
        );
        assert!(layer.take_notices().is_empty(), "load 支不出 notice");
        match layer.take_load_result(load_corr) {
            Some(Err(SolOpError::Persist(t))) => {
                assert!(t.contains("solution 服务请求失败"), "{t}")
            }
            other => panic!("load 回执应是 Persist 错, 实际: {:?}", other.map(|_| "ok")),
        }

        // 支 3: 无 corr → 兜底文案 (action = None), 不误配台账
        inject_error(&mut layer, None);
        assert!(
            wait_until(
                || {
                    layer.pump();
                    !layer.notices.is_empty()
                },
                Duration::from_secs(3)
            ),
            "无 corr route_error 应出兜底 notice"
        );
        let (action, text) = layer.take_notices().pop().expect("notice 在场");
        assert_eq!(action, None, "无 corr 无路由键");
        assert!(text.starts_with("服务请求失败"), "{text}");

        std::fs::remove_dir_all(&dir).ok();
    }

    // ---------- change service-config 4.1: 配置 ask 写路径端到端 ----------

    /// 测试配置服务的写点 = workspace 下约定文件 (与面板同款路径约定,
    /// 但**只有服务**调 `config_file::save` — 面板无写路径)。
    fn cfgtest_file() -> PathBuf {
        crate::settings::config_file::path(&std::env::temp_dir(), "cfgtest")
    }

    /// 测试配置服务收到的设置请求 (面板 ask 载荷)。
    struct CfgSetReq {
        value: String,
    }

    /// cfgtest 契约 marker (类身份, 与他服务判据互异)。
    struct CfgTestContract;

    /// 测试配置服务: 校验 → **服务侧唯一写点**落盘 → 回 [`ConfigOpResult`]。
    /// `value == "bad"` 模拟校验拒绝 (不落盘)。
    struct CfgTestService {
        ctx: ServiceCtx,
    }

    impl Service for CfgTestService {
        fn start(&mut self) -> Result<(), String> {
            Ok(())
        }

        fn handle(&mut self, env: Envelope) -> ServiceFuture<'_> {
            let Ok(req) = env.downcast::<CfgSetReq>() else {
                let _ = self.ctx.messaging.reject(&env);
                return Box::pin(std::future::ready(()));
            };
            let result: ConfigOpResult = if req.value == "bad" {
                Err("非法值".into())
            } else {
                crate::settings::config_file::save(&cfgtest_file(), &req.value)
            };
            if env.corr.is_some() {
                let _ = self
                    .ctx
                    .messaging
                    .reply(&env, "cfgtest.op.reply", Payload::new(result));
            }
            Box::pin(std::future::ready(()))
        }
    }

    fn cfgtest_factory(ctx: ServiceCtx) -> Box<dyn Service> {
        Box::new(CfgTestService { ctx })
    }

    /// 面板侧的**唯一**改配置路径: ask (`submit_config`) — 测试面板借它
    /// 发设置, 自身不碰文件 (spec: the panel never writes the file directly)。
    fn panel_set_value(
        layer: &mut ServiceLayer,
        value: &str,
    ) -> Result<Corr, service_manager::RouteError> {
        layer.submit_config(
            Route::Service("cfgtest".into()),
            "cfgtest.set",
            Payload::new(CfgSetReq {
                value: value.into(),
            }),
            "配置修改",
        )
    }

    /// task 4.1 端到端: 面板 ask → 服务校验/落盘 → `OpResult` 回执按 corr
    /// 配对; `Err` → notice **点名操作**; 服务侧落盘单点 (面板无写路径)。
    #[test]
    fn config_ask_e2e_pairs_receipt_and_names_failure() {
        let dir = temp_scan("cfg-e2e");
        let mut layer = ServiceLayer::bootstrap(&dir).expect("bootstrap");

        // 注册/装载测试配置服务 (与 bootstrap 各服务同流程)
        layer
            .manager
            .register_internal(
                "cfgtest",
                cfgtest_factory,
                ContractId::of::<CfgTestContract>(),
            )
            .expect("register cfgtest");
        let id = layer.manager.load(&"cfgtest".into()).expect("load cfgtest");
        assert!(
            wait_until(
                || {
                    layer.pump();
                    layer.manager.supervisor().state_of(id) == Some(ServiceState::Available)
                },
                Duration::from_secs(3)
            ),
            "cfgtest Available"
        );
        layer.take_notices(); // 排干启动期噪音, 下述断言只看本链路

        let file = cfgtest_file();
        let _ = std::fs::remove_file(&file);

        // ---- 合法值: 受理 → 服务落盘, 回执配对销账, 零噪音 ----
        let corr = panel_set_value(&mut layer, "on").expect("ask 已发出");
        assert!(layer.pending_config.contains_key(&corr), "发出即记台账");
        assert!(
            wait_until(
                || {
                    layer.pump();
                    !layer.pending_config.contains_key(&corr)
                },
                Duration::from_secs(3)
            ),
            "回执按 corr 配对销账"
        );
        assert!(
            layer.take_notices().is_empty(),
            "受理 (Ok) 零噪音 — 服务已落盘"
        );
        assert_eq!(
            crate::settings::config_file::load::<String>(&file),
            Some("on".into()),
            "服务侧落盘 (写点唯一在服务)"
        );

        // ---- 非法值: 服务拒绝 → notice 点名操作 + 带拒绝原因; 不落盘 ----
        let corr = panel_set_value(&mut layer, "bad").expect("ask 已发出");
        assert!(
            wait_until(
                || {
                    layer.pump();
                    !layer.pending_config.contains_key(&corr)
                },
                Duration::from_secs(3)
            ),
            "拒绝回执同样配对销账"
        );
        let notices = layer.take_notices();
        assert_eq!(notices.len(), 1, "拒绝恰好一条 notice: {notices:?}");
        let text = &notices[0].1;
        assert!(text.starts_with("配置修改失败"), "notice 点名操作: {text}");
        assert!(text.contains("非法值"), "带服务拒绝原因: {text}");
        assert_eq!(
            crate::settings::config_file::load::<String>(&file),
            Some("on".into()),
            "拒绝不落盘 — 文件保持上次受理值"
        );

        // ---- 面板无写路径 (结构断言): 面板/注册表源码零写调用 ----
        // (落盘单点 = config_file::save, 只由服务调用)
        for rel in ["src/settings/panel.rs", "src/settings/mod.rs"] {
            let src =
                std::fs::read_to_string(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join(rel))
                    .expect("读面板源码");
            assert!(
                !src.contains("config_file::save") && !src.contains("fs::write"),
                "{rel} 不得有配置写路径 (服务是唯一写者)"
            );
        }

        let _ = std::fs::remove_file(&file);
        std::fs::remove_dir_all(&dir).ok();
    }

    // ---------- change cpp-language-service 4.1: GUI 接线 ----------

    /// 4.1 端到端 (便携): watch 握手恰好一次 + 面板绑定路径 (design D10,
    /// watch 带 ws → 服务重载配置即推快照, 面板预填源) + 配置拒绝
    /// notice **点名操作**。全程不 spawn (校验先行/无配置文件)。
    #[test]
    fn cpp_watch_bind_and_failure_notice() {
        use cpp_language_service::ClangdSource;
        let dir = temp_scan("cpp-notice");
        let mut layer = ServiceLayer::bootstrap(&dir).expect("bootstrap");
        assert!(
            wait_until(
                || {
                    layer.pump();
                    layer.states.get(&layer.cpp_id) == Some(&ServiceState::Available)
                },
                Duration::from_secs(3)
            ),
            "cpp Available"
        );
        // watch 握手恰好一次 (lua 同款一次性守卫)。
        let watch_count = |layer: &ServiceLayer| {
            layer
                .manager
                .trace_entries()
                .iter()
                .filter(|t| t.kind == KIND_CPP_WATCH && t.to == Route::Instance(layer.cpp_id))
                .count()
        };
        for _ in 0..5 {
            layer.pump();
        }
        assert_eq!(watch_count(&layer), 1, "Available 后握手恰好一次");
        layer.take_notices();

        // 面板绑定路径 (D10): 先落一份配置文件, watch 带 ws → 服务重载
        // 配置并即推 — 快照携带 configured_dir (面板预填源)。
        let ws = temp_scan("cpp-bind-ws");
        let cfg_dir = PathBuf::from("/opt/fake-llvm/bin");
        service_config::save(
            &service_config::path(&ws, "clangd"),
            &cfg_dir.to_string_lossy().into_owned(),
        )
        .expect("写配置文件");
        layer
            .submit_cpp_watch(Some(ws.clone()))
            .expect("watch tell 可达");
        assert!(
            wait_until(
                || {
                    layer.pump();
                    layer.cpp_view.as_ref().is_some_and(|s| {
                        s.status.configured_dir.as_deref() == Some(cfg_dir.as_path())
                    })
                },
                Duration::from_secs(3)
            ),
            "绑定后快照携带配置目录: {:?}",
            layer.cpp_view
        );
        assert_eq!(
            layer
                .cpp_view
                .as_ref()
                .and_then(|s| s.status.configured_dir.clone()),
            Some(cfg_dir.clone()),
            "快照携带配置目录 (spec: configured visible in status)"
        );
        assert_eq!(
            layer.cpp_view.as_ref().map(|s| s.status.clangd_source),
            Some(ClangdSource::Unresolved),
            "未注入前 = 未解析"
        );

        // 配置 ask 被服务拒绝 (无 workspace) → notice 点名操作 + 原因。
        let corr = layer
            .submit_cpp_set_clangd_path(PathBuf::new(), PathBuf::from("/nowhere"))
            .expect("ask 已发出");
        assert!(
            wait_until(
                || {
                    layer.pump();
                    !layer.pending_ops.contains_key(&corr)
                },
                Duration::from_secs(3)
            ),
            "回执按 corr 配对销账"
        );
        let notices = layer.take_notices();
        assert_eq!(notices.len(), 1, "恰好一条 notice: {notices:?}");
        assert!(
            notices[0].1.starts_with("clangd 配置失败"),
            "notice 点名操作: {:?}",
            notices[0].1
        );
        assert!(
            notices[0].1.contains("no workspace"),
            "带拒绝原因: {:?}",
            notices[0].1
        );

        std::fs::remove_dir_all(&ws).ok();
        std::fs::remove_dir_all(&dir).ok();
    }

    /// cpp 回执 craft (from=cpp 实例; corr 走 Router pending 销账 —
    /// `craft_and_pump` 的 cpp 同款)。
    fn craft_cpp_and_pump(
        layer: &mut ServiceLayer,
        payload: Payload,
        corr: Corr,
    ) -> Result<(), service_manager::RouteError> {
        let env = Envelope::new(
            Route::Instance(layer.listener.id()),
            Address::instance(layer.cpp_id),
            KIND_CPP_SEARCH_REPLY,
            payload,
        )
        .with_corr(corr);
        layer.manager.tell(env)?;
        layer.pump();
        Ok(())
    }

    /// 4.1 (unix, 需桩进程): 镜像落点 — 注入快照落 `cpp_view` (Idle +
    /// 解析来源 + 诊断), 搜索回执 query 配对落 `cpp_hits`; 陈旧回执
    /// (台账外 corr) 丢且零噪音 (lua 镜像测试同构)。
    #[cfg(unix)]
    #[test]
    fn cpp_mirrors_land_and_stale_reply_is_dropped() {
        use cpp_language_service::ClangdSource;
        use cpp_language_service::IndexPhase as CppPhase;

        let dir = temp_scan("cpp-mirror");
        let mut layer = ServiceLayer::bootstrap(&dir).expect("bootstrap");
        assert!(
            wait_until(
                || {
                    layer.pump();
                    layer.states.get(&layer.cpp_id) == Some(&ServiceState::Available)
                },
                Duration::from_secs(3)
            ),
            "cpp Available"
        );
        layer.take_notices();

        // 桩 (test-support feature — 单一桩写入器) + fixture + workspace。
        let tag = format!("w41-{}", std::process::id());
        let stub = cpp_language_service::test_support::write_stub_clangd(
            &std::env::temp_dir().join(format!("cpp-stub-{tag}")),
        );
        let ws = temp_scan(&format!("cpp-ws-{tag}"));
        let fx = temp_scan(&format!("cpp-fx-{tag}"));
        std::fs::write(fx.join("a.cpp"), "int a;\n").expect("fixture");

        // 配置 ask → 受理 (服务校验 + 落盘)。
        let corr = layer
            .submit_cpp_set_clangd_path(ws.clone(), stub.clone())
            .expect("ask 已发出");
        assert!(
            wait_until(
                || {
                    layer.pump();
                    !layer.pending_ops.contains_key(&corr)
                },
                Duration::from_secs(3)
            ),
            "配置回执配对"
        );
        assert!(layer.take_notices().is_empty(), "受理零噪音");

        // 注入 → cpp_view 镜像落点 (Idle + Configured 来源)。
        layer
            .submit_cpp_set_roots(vec![fx.clone()], Some(ws.clone()))
            .expect("注入 ask");
        assert!(
            wait_until(
                || {
                    layer.pump();
                    layer
                        .cpp_view
                        .as_ref()
                        .is_some_and(|s| s.status.phase == CppPhase::Idle)
                },
                Duration::from_secs(30)
            ),
            "镜像推进 Idle: {:?}",
            layer.cpp_view
        );
        let snap = layer.cpp_view.as_ref().expect("镜像在场");
        assert_eq!(
            snap.status.clangd_source,
            ClangdSource::Configured,
            "配置命中落镜像"
        );
        assert!(snap.status.file_count >= 1, "文件数落镜像");
        assert!(snap.status.elapsed_ms.is_some(), "耗时落镜像");
        // 诊断经 publishDiagnostics (+ 尾推) 到达镜像。
        assert!(
            wait_until(
                || {
                    layer.pump();
                    layer
                        .cpp_view
                        .as_ref()
                        .is_some_and(|s| !s.diagnostics.is_empty())
                },
                Duration::from_secs(5)
            ),
            "诊断落镜像: {:?}",
            layer.cpp_view
        );
        assert!(layer.take_notices().is_empty(), "成功路径零噪音");

        // 搜索 → cpp_hits 落镜像 (query 回显)。
        layer.submit_cpp_search("stub".into()).expect("search ask");
        assert!(
            wait_until(
                || {
                    layer.pump();
                    layer.cpp_hits.is_some()
                },
                Duration::from_secs(5)
            ),
            "搜索回执落镜像"
        );
        let (q, hits) = layer.cpp_hits.as_ref().expect("镜像在场");
        assert_eq!(q, "stub", "query 回显");
        assert!(
            hits.iter().any(|h| h.name == "stub_connect"),
            "命中真实符号: {hits:?}"
        );

        // 陈旧回执不覆盖 (lua 同款确定性编排): 哑 ask c1/c2 打到 core.fake
        // (未知 kind → reject, 不回信封, corr 留 Router pending), 台账手工
        // 等价 submit 的 clear+insert — 回执全由 craft 提供。
        let before = layer.cpp_hits.clone();
        let c1 = layer
            .listener
            .submit(
                Route::Instance(layer.core_id),
                "mystery.one",
                Payload::new(1u8),
            )
            .expect("哑 ask c1");
        layer.pending_cpp_search.clear();
        layer.pending_cpp_search.insert(c1, "q1".into());
        let c2 = layer
            .listener
            .submit(
                Route::Instance(layer.core_id),
                "mystery.two",
                Payload::new(1u8),
            )
            .expect("哑 ask c2");
        layer.pending_cpp_search.clear(); // 新 submit 只清本域台账
        layer.pending_cpp_search.insert(c2, "q2".into());
        assert_ne!(c1, c2, "corr 单调");

        // 迟到的 q1 回执 (台账已覆盖清理) → 丢, 镜像不动, 零噪音。
        craft_cpp_and_pump(
            &mut layer,
            Payload::new(CppSearchHits {
                query: "q1".into(),
                hits: vec![],
            }),
            c1,
        )
        .expect("c1 仍在 Router pending — 回执可达 GUI");
        assert_eq!(layer.cpp_hits, before, "陈旧回执不得落镜像");
        assert!(layer.take_notices().is_empty(), "陈旧回执零噪音");

        // 当前 corr 回执 → 落。
        craft_cpp_and_pump(
            &mut layer,
            Payload::new(CppSearchHits {
                query: "q2".into(),
                hits: vec![],
            }),
            c2,
        )
        .expect("c2 回执可达 GUI");
        assert_eq!(
            layer.cpp_hits.as_ref().map(|(q, _)| q.as_str()),
            Some("q2"),
            "当前回执落镜像"
        );

        std::fs::remove_dir_all(&ws).ok();
        std::fs::remove_dir_all(&fx).ok();
        std::fs::remove_dir_all(&stub).ok();
        std::fs::remove_dir_all(&dir).ok();
    }
}
