//! GUI 侧 view-model 层（change `introduce-view-model-layer`）。
//!
//! **模型区**（design D25 四分区之一）：本 crate 持有 [`ViewModelRoot`]——
//! GUI 侧唯一的总线参与形态。纪律（spec `view-model-layer`）：
//!
//! - **零 gpui**：不依赖 gpui / gpui-kit；VM 是纯状态机，可无头驱动与断言
//!   （实体壳在主 crate，见 spec "bridged by entity shells"）。
//! - **零 IO**：不读写磁盘、不起进程、不弹对话框（宿主能力在主 crate）；
//!   外部事实一律以命令参数回灌 VM（task 2.10 的 grep 门守这条）。
//! - **职责四件**：与服务沟通、整合数据供 View 读、管理 View 的状态、
//!   提供 View 对外操作的接口。
//!
//! 迁移进度（task 1.1）：transport 骨架——扫描 / 契约登记 / 装载 core.fake +
//! 六服务 / 建 listener / 订阅 + 订阅时序补给——已从
//! `src/service_layer.rs` 的 `ServiceLayer::bootstrap` 迁入
//! [`ViewModelRoot::bootstrap`]。域五件套随后迁 `domains/`（task 1.2），
//! `pump` 分发随之迁入（task 1.3）。

use std::any::Any;
use std::collections::HashMap;
use std::path::Path;

use agent_service::contract::{
    AgentContract, ControlResult, KIND_CONTROL_REPLY, KIND_SESSIONS_CHANGED, KIND_WATCH, WatchReq,
};
use asset_service::contract::{
    AssetContract, KIND_TREE_CHANGED as KIND_ASSET_CHANGED, KIND_WATCH as KIND_ASSET_WATCH,
    WatchReq as AssetWatchReq,
};
use asset_service::service::asset_service_factory;
use cpp_language_service::contract::{
    CppContract, KIND_CPP_INDEX_CHANGED, KIND_CPP_OP_REPLY, KIND_CPP_SEARCH_REPLY,
    KIND_CPP_WATCH, WatchReq as CppWatchReq,
};
use cpp_language_service::cpp_service_factory;
use lua_language_service::contract::{
    KIND_LUA_INDEX_CHANGED, KIND_LUA_OP_REPLY, KIND_LUA_SEARCH_REPLY, KIND_LUA_WATCH,
    LuaContract, WatchReq as LuaWatchReq,
};
use lua_language_service::lua_service_factory;
use missive_service::contract::{
    KIND_CHANGED as KIND_MISSIVE_CHANGED, KIND_OP_REPLY as KIND_MISSIVE_REPLY,
    KIND_WATCH as KIND_MISSIVE_WATCH, MissiveContract, WatchReq as MissiveWatchReq,
};
use missive_service::missive_service_factory;
use service_manager::{
    Address, ContractId, Envelope, InstanceId, Listener, Payload, Route, Service,
    ServiceCtx, ServiceFactory, ServiceFuture, ServiceManager, ServiceState, StateChange,
    KIND_ROUTE_ERROR, KIND_STATE_CHANGE,
};
use solution_service::contract::{
    KIND_GIT_OP_FINISHED, KIND_OP_REPLY as KIND_SOLUTION_REPLY,
    KIND_TREE_CHANGED as KIND_SOLUTION_CHANGED, KIND_WATCH as KIND_SOLUTION_WATCH,
    SolutionContract, WatchReq as SolWatchReq,
};
use solution_service::service::solution_service_factory;

pub mod domains;

pub mod project;
pub mod sink;
pub mod types;

pub use domains::{
    plan, apply_to_site, AssetVM, BusHealthVM, ConfigVM, CppVM, LoadResolved, LoadState, LuaVM,
    MissiveVM, SessionsVM, SolutionVM, Slot, SlotLedger, TabEdit, TabKey, TabKind, TabsVM,
    Workspace, WorkspaceVM,
};
pub use domains::solution::worktree_gate;
pub use domains::theme_pref::{Appearance, ThemePreference, ThemePrefVM};
pub use sink::SinkRef;
pub use project::{Module, Project};

/// 入失败 notice 队列 (design D7: 路由键 = action_id, 文案只显示)。
///
/// **自由函数而非域方法**：域 `on_event` 借自己的字段 + 借 root 的
/// `notices`（不相交投影，合法）；队列本体归根级（3.8 状态归位时随
/// notice 族定域）。原 `src/service_layer.rs` 同款，task 1.3 随泵迁入。
pub fn push_notice(
    notices: &mut Vec<Notice>,
    action: Option<&str>,
    text: String,
) {
    notices.push((action.map(str::to_string), text));
}

/// 一条失败提示：`(路由键, 文案)`。路由键可空（点名操作时非空）。
pub type Notice = (Option<String>, String);

/// 六域 watch 握手的一次性守卫（design D25 分区：握手要 `manager.tell`，
/// 属 transport 事实 ⇒ 归根，不随域 VM 进实体壳）。
///
/// 原先散在各域 VM 的 `*_watch_sent`（`sessions.watch_sent` 等），
/// 5.x 迁壳时收拢到此 —— 根是唯一能发握手的地方，守卫跟着走。
#[derive(Default)]
pub struct WatchLedger {
    pub agent_watch_sent: bool,
    pub solution_watch_sent: bool,
    pub asset_watch_sent: bool,
    pub lua_watch_sent: bool,
    pub cpp_watch_sent: bool,
    pub missive_watch_sent: bool,
    /// agent 就绪的一次性位（app 据它补推主题）。
    pub agent_ready: bool,
}

/// `KIND_ROUTE_ERROR` 广播的认领结果（design D29）。
///
/// route error 不再由根横扫五张台账 —— 各域自查自己的 corr（corr 全局
/// 唯一 ⇒ 各域台账互不相交，**试配顺序不影响结果**），非本域 →
/// `Unclaimed` 交下一域；`Claimed(None)` = 认领但按 spec 静默。
#[derive(Debug)]
pub enum RouteErr {
    Unclaimed,
    Claimed(Option<Notice>),
}

/// 回执 `ControlResult<T>` 拆错（Ok → None；Err/类型不匹配 → Some 文案）。
/// task 1.3 随控制回执臂迁入 `domains::sessions`。
pub(crate) fn failed_of<T: Any + Send + Sync>(env: &Envelope) -> Option<String> {
    match env.downcast::<ControlResult<T>>() {
        Ok(Ok(_)) => None,
        Ok(Err(e)) => Some(e.0.clone()),
        Err(_) => Some("回执类型不匹配".to_string()),
    }
}

/// 配置 ask 的回执载荷（service-config design D5）: `Ok(())` = 已受理
/// (服务已校验并落盘), `Err` = 拒绝原因 — 由 `pump_once` 配对
/// `pending_config` 后点名进 notice ("{label}失败: …")。
///
/// 就是 std 的 `Result<(), String>` — 服务侧零依赖即可回执
/// (TypeId 天然一致, 跨 crate 不需要共享类型)。task 1.3 随配置配对
/// 臂迁入（downcast 的 TypeId 必须与回执方同一类型）。
pub type ConfigOpResult = Result<(), String>;

/// 控制操作类别（回执 downcast 分派；task 3.1）。
///
/// task 1.2 随控制台账迁入本 crate：`SessionsVM::pending_ops` 的值类型
/// 必须与台账同区。主 crate 经 `service_layer::CtrlOp` re-export 继续可用。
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

/// core.fake 契约类标记（change `singleton-per-contract`, design D1）：
/// 内部核心假服务的骨架类身份（零大小 marker，只承载 `ContractId`）。
struct CoreFakeContract;

/// GUI 侧 view-model 根（design D18 装配拓扑：模型区唯一挂总线者）。
///
/// task 1.1 只持 **transport 骨架**（门面 / mailbox / 七服务实例 id）——
/// 域五件套随后迁入（task 1.2），`pump` 分发随之迁入（task 1.3）。
/// 字段全 `pub` 是过渡期的转发面：主 crate `ServiceLayer` 暂解包回直读
/// 字段（pump 的字段级借用依赖），1.2 起改为持 root 转发。
pub struct ViewModelRoot {
    /// 总线门面（宿主 API，零 tokio/kameo 类型，D9）。
    pub manager: ServiceManager,
    /// GUI 自己的 mailbox（拉模式 actor 句柄）。
    pub listener: Listener,
    /// 核心假服务实例 id。
    pub core_id: InstanceId,
    /// agent 会话薄服务实例 id（change agent-service task 1.3；控制/帧路由目标）。
    pub agent_id: InstanceId,
    /// solution 域服务实例 id（change solution-service task 2.2；树路由目标）。
    pub solution_id: InstanceId,
    /// 资产域服务实例 id（change asset-service task 3.4；注册/刷新/状态路由目标）。
    pub asset_id: InstanceId,
    /// Lua 索引域服务实例 id（change lua-language-service-bus task 2.1；
    /// 注入/搜索 ask 路由目标 + watch 握手时序判据）。
    pub lua_id: InstanceId,
    /// C++ 索引域服务实例 id（change cpp-language-service 4.1；注入/搜索
    /// ask 路由目标 + watch 握手时序判据）。
    pub cpp_id: InstanceId,
    /// 书信域服务实例 id（change add-missive-service task 4.1；工作区绑定/
    /// watch/ask 路由目标）。
    pub missive_id: InstanceId,
    /// 经泵消费到的事件数（测试观测面：证明 Listener 接入 gpui 泵）。
    /// task 1.2 随泵迁入；5.5 归 BusHealthVM(原 2.5)（外部直读面零改动）。
    pub events_seen: usize,
    /// 各实例最新状态（D10 本地快照按实例口径；状态页 UX 属后续 change）。
    /// 单槽"最近翻转"会被后到的无关实例事件踩掉（实测: agent 启动事件迟到
    /// 覆盖 core 的 Offline）— 断言/消费方一律按实例查表。
    /// task 1.2 暂留根级；5.5 随采样归 BusHealthVM(原 2.5)。
    pub states: HashMap<InstanceId, ServiceState>,
    /// **六服务域已迁出根**（task 5.x, design D29）：状态住在主 crate 的
    /// 实体壳 `TerminalApp.<域>_vm: Entity<XxxVM>` —— 一域一实体，无关域
    /// 翻转不唤醒本域（spec "notify their own observers only"）。
    ///
    /// 根只留 **transport 事实**：六域 watch 握手的一次性守卫（原分散在
    /// 各域 VM 的 `*_watch_sent` —— 握手要 `manager.tell`，域 VM 摸不到
    /// transport，故归根；D25 分区）。`agent_ready` 同理（app 据它补推主题）。
    pub watch: WatchLedger,
    /// GUI 域（task 1.2 补建；填充分别在 2.6 / 1.2 / 5.5）。
    pub workspace: WorkspaceVM,
    pub config: ConfigVM,
    /// 签账本域（task 3.2, D8/D19/D20）：四槽分区成员账本，一个实体
    /// 三格 surface 共订阅。
    pub tabs: TabsVM,
    /// 主题偏好域（task 2.10, D16 修正）：mode + 已应用位 + 存失败回灌。
    pub theme_pref: ThemePrefVM,
    pub bus_health: BusHealthVM,
}

impl ViewModelRoot {
    /// 扫描 / 注册契约 / 装载 core.fake + 六服务 / 建 listener / 订阅
    /// （+ 订阅时序补给）——原 `ServiceLayer::bootstrap` 骨架（task 1.1 迁入）。
    ///
    /// **agent 工厂由调用方传入**：`cfg(test)` 指**主 crate** 的测试构建
    /// （可检视测试会话，登记表按 root 隔离），链接进来的本 crate 恒为非
    /// 测试编译——构建期选择留在调用方才看得见测试配置，故不内联。
    pub fn bootstrap(scan_dir: &Path, agent_factory: ServiceFactory) -> Result<Self, String> {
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
        // 工厂由调用方按编译目标选择: 生产 = 真 spawn; 测试构建 = 可检视
        // 测试会话 (登记表按 root 隔离 — 并行测试零互扰)。
        manager
            .register_internal("agent", agent_factory, ContractId::of::<AgentContract>())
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
        Ok(Self {
            manager,
            listener,
            core_id,
            agent_id,
            solution_id,
            asset_id,
            lua_id,
            cpp_id,
            missive_id,
            events_seen: 0,
            states: HashMap::new(),
            watch: WatchLedger::default(),
            workspace: WorkspaceVM::default(),
            config: ConfigVM::default(),
            tabs: TabsVM::default(),
            theme_pref: ThemePrefVM::default(),
            bus_health: BusHealthVM::default(),
        })
    }
}

/// `pump_once` 的返回：按域归组的入站件（design D3/D4a）。
///
/// 1.4：主泵接线据 [`InboundBatch::is_empty`] 决定 notify（今天
/// `ServiceLayer::pump() -> bool` 的等价物）；1.5 起实体壳按域消费
/// （`m.apply(items)`）。跨域三臂（STATE_CHANGE / ROUTE_ERROR）与
/// 配置回执归 `transport` / `config` 桶。
#[derive(Default)]
pub struct InboundBatch {
    pub sessions: Vec<Envelope>,
    pub solution: Vec<Envelope>,
    pub asset: Vec<Envelope>,
    pub lua: Vec<Envelope>,
    pub cpp: Vec<Envelope>,
    pub missive: Vec<Envelope>,
    pub config: Vec<Envelope>,
    pub transport: Vec<Envelope>,
    /// 本轮产生的失败提示（配置回执 + 各域 `on_event` + route error 认领）。
    /// drain 只生不落（`bus_health` 也是域），由 dispatch 收尾时统一回灌。
    pub notices: Vec<Notice>,
}

impl InboundBatch {
    /// 有件 = 本轮有消费（`ServiceLayer::pump` 的 bool 契约）。
    pub fn is_empty(&self) -> bool {
        self.sessions.is_empty()
            && self.solution.is_empty()
            && self.asset.is_empty()
            && self.lua.is_empty()
            && self.cpp.is_empty()
            && self.missive.is_empty()
            && self.config.is_empty()
            && self.transport.is_empty()
            && self.notices.is_empty()
    }
}

impl ViewModelRoot {
    /// 一次 **drain**：拉 mailbox → 按 KIND 归组 → 返回按域的入站件。
    ///
    /// **只分发归属、不落地状态**（design D29）：域状态住在实体壳里，
    /// 根摸不到 —— 落地由调用方按桶做（生产 = `TerminalApp::dispatch`
    /// 走 `Entity::update`；测试 = `Domains::dispatch`）。空桶即零唤醒，
    /// 这是 spec "an unrelated domain flip does not wake a domain" 的
    /// **结构性兑现**（不是纪律）。
    ///
    /// 根自己落的三件事（D25: transport 事实归 transport 层）：
    /// - `events_seen` 计数（循环顶逐件，每件恰好计一次）；
    /// - 配置回执按 corr 配对（`config` 台账留根 —— 配对就在本循环内）；
    /// - `STATE_CHANGE` → 本地状态快照 + 六域 watch 握手补发。
    ///
    /// `ROUTE_ERROR` 只入 `transport` 桶：配对键分属各域，由 dispatch
    /// 逐域试配（各域 `note_route_error` 自查，非本域 corr = no-op）。
    pub fn drain(&mut self) -> InboundBatch {
        if !self.listener.poll() {
            return InboundBatch::default();
        }
        // watch 地址先取: 后续随发随用 (STATE_CHANGE 臂)
        let watch_from = self.listener.address().clone();
        let envs: Vec<Envelope> = self.listener.drain().collect();
        let mut batch = InboundBatch::default();
        for env in envs {
            self.events_seen += 1;
            // ---- service-config design D5: 配置 ask 回执按 corr 配对 ----
            // 回执 kind 归各服务契约 (GUI 不需要认识), 载荷 = ConfigOpResult;
            // route error 载荷不同 → 走下方 KIND_ROUTE_ERROR 臂 (其内同样
            // 配对 pending_config 点名)。受理 (Ok) 零噪音 — 服务已落盘,
            // 结果经快照推送推进。
            if env.kind != KIND_ROUTE_ERROR
                && let Some(label) = env.corr.and_then(|c| self.config.pending_config.remove(&c))
            {
                match env.downcast::<ConfigOpResult>() {
                    Ok(Ok(())) => {}
                    Ok(Err(e)) => push_notice(&mut batch.notices, None, format!("{label}失败: {e}")),
                    Err(_) => push_notice(
                        &mut batch.notices,
                        None,
                        format!("{label}失败: 回执类型不匹配"),
                    ),
                }
                batch.config.push(env);
                continue;
            }
            match env.kind {
                // ---- 跨域三臂之二: 留 transport 层 (选项 B) ----
                KIND_STATE_CHANGE => {
                    self.on_state_change(&env, &watch_from);
                    batch.transport.push(env);
                }
                // ---- 控制台账族: 台账拥有者 (sessions) 配对 (选项 B) ----
                KIND_SESSIONS_CHANGED
                | KIND_CONTROL_REPLY
                | KIND_LUA_OP_REPLY
                | KIND_CPP_OP_REPLY => batch.sessions.push(env),
                // ---- solution: 树镜像 + 操作回执 + git 完成 ----
                KIND_SOLUTION_CHANGED | KIND_SOLUTION_REPLY | KIND_GIT_OP_FINISHED => {
                    batch.solution.push(env)
                }
                // ---- asset: 资产视图镜像 ----
                KIND_ASSET_CHANGED => batch.asset.push(env),
                // ---- lua: 索引快照 + 搜索回执 (陈旧丢弃) ----
                KIND_LUA_INDEX_CHANGED | KIND_LUA_SEARCH_REPLY => batch.lua.push(env),
                // ---- cpp: 索引快照 + 搜索回执 (陈旧丢弃) ----
                KIND_CPP_INDEX_CHANGED | KIND_CPP_SEARCH_REPLY => batch.cpp.push(env),
                // ---- missive: 镜像 + debug 回执 ----
                KIND_MISSIVE_CHANGED | KIND_MISSIVE_REPLY => batch.missive.push(env),
                // ROUTE_ERROR 与未知 kind: 归 transport 桶 (前者待 dispatch
                // 逐域试配, 后者原 catch-all 臂)
                _ => batch.transport.push(env),
            }
        }
        batch
    }


    /// `KIND_STATE_CHANGE` 臂（跨域，选项 B 留 transport 层）：本地状态
    /// 快照 + 六域 watch 握手（Available 后补发，一次性守卫）——握手要
    /// `manager.tell`，域 VM 摸不到 transport，故整臂归根。
    fn on_state_change(&mut self, env: &Envelope, watch_from: &Address) {
        let Ok(change) = env.downcast::<StateChange>() else {
            return;
        };
        self.states.insert(change.instance, change.to);
        // agent 就绪 → 补发 watch 握手 (D3: from 即订阅身份)
        if !self.watch.agent_watch_sent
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
                self.watch.agent_watch_sent = true;
                self.watch.agent_ready = true; // 一次性: app 补推主题
            }
        }
        // change solution-service 2.2: solution watch 握手同款时序
        if !self.watch.solution_watch_sent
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
                self.watch.solution_watch_sent = true;
            }
        }
        // change asset-service 4.3: asset watch 握手同款时序
        if !self.watch.asset_watch_sent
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
                self.watch.asset_watch_sent = true;
            }
        }
        // change lua-language-service-bus 2.2: lua watch 握手同款时序
        // (Available 后补发, 一次性守卫)。
        if !self.watch.lua_watch_sent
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
                self.watch.lua_watch_sent = true;
            }
        }
        // change cpp-language-service 4.1: cpp watch 握手同款时序
        // (Available 后补发, 一次性守卫)。workspace_dir=None — 绑定由
        // 配置面板开面板时带 ws 补发 (design D10)。
        if !self.watch.cpp_watch_sent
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
                self.watch.cpp_watch_sent = true;
            }
        }
        // change add-missive-service 4.1: missives watch 握手同款时序
        // （Available 后补发, 一次性守卫）。
        if !self.watch.missive_watch_sent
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
                self.watch.missive_watch_sent = true;
            }
        }
    }
}

#[cfg(test)]
mod bootstrap_tests;
