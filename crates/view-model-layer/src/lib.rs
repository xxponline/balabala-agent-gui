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

use std::collections::HashMap;
use std::path::Path;
use std::sync::Arc;

use agent_service::contract::{AgentContract, Watch};
use agent_service::service::AgentService;
use asset_service::contract::AssetContract;
use asset_service::service::{asset_service_factory, AssetService};
use cpp_language_service::contract::CppContract;
use cpp_language_service::cpp_service_factory;
use cpp_language_service::service::CppIndexService;
use lua_language_service::contract::LuaContract;
use lua_language_service::lua_service_factory;
use lua_language_service::service::LuaIndexService;
use missive_service::contract::MissiveContract;
use missive_service::missive_service_factory;
use missive_service::service::MissiveService;
use service_manager::{
    ContractId, Envelope, InstanceId, Listener, Payload, Route, Service,
    ServiceCtx, ServiceFactory, ServiceFuture, ServiceManager, ServiceState, StateChange,
    KIND_STATE_CHANGE,
};
use workspace_service::contract::{ClosePort, SolutionContract};
use workspace_service::service::WorkspaceService;
use workspace_service::service::workspace_service_factory;

pub mod domains;

pub mod project;
pub mod sink;
pub mod types;

pub use domains::{
    AgentRow, plan, apply_to_site, ActorDomainCounts, AssetCounters, AssetDomain, AssetSnapshot, AssetVM, BusHealthVM,
    CppCounters, CppDomain, CppEffect, CppVM, CppVmSnapshot, LuaCounters, LuaDomain, LuaEffect, LuaVM, LuaVmSnapshot,
    MissiveCounters, MissiveDomain, MissiveVM,
    MissiveVmSnapshot, ProjectRow, SessionsCounters, SessionsDomain, SessionsSnapshot,
    SessionsVM, SessionsVmEffect, Slot, SlotLedger,
    SolutionRow, TabEdit, TabKey, TabKind, TabsVM, VmEffect, Workspace, WorkspaceVM, WsView,
    WorktreeRow,
};
// change workspace-kameo-migration 3.1: workspace VM actor 随域 crate 走
// (asset 同款); domains 单源再导出上方读口, 此处补域句柄/快照/计数/门。
pub use workspace_service::vm::{
    VmEffect as WsVmEffect, WorkspaceCounters, WorkspaceDomain, WorkspaceSnapshot, worktree_gate,
};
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
    /// agent 就绪的一次性位（app 据它补推主题）。
    pub agent_ready: bool,
    /// agent 推口已注册的 actor 身份（实例重建换 actor 即重注册；
    /// 同 id 幂等 —— 一次性守卫的 actor 级等价物）。
    pub agent_actor: Option<kameo::actor::ActorId>,
}

/// B2 清场端口的 **typed** 实现（change agent-sessions-kameo-migration
/// D6）：旧 Router+地址+envelope 清场实现退役 —— 清场经
/// `SessionsDomain::close_silent` 命令 → VM ask `AgentService`（句柄随
/// 实例重建自愈；依赖方向不变：workspace crate 不摸 agent/transport）。
struct SessionsClosePort {
    sessions: SessionsDomain,
}

impl ClosePort for SessionsClosePort {
    fn close_session(&self, id: contracts::shared::SessionId) {
        // fire-and-forget 等价: silent = 失败只留痕 (旧直发无回执面)
        let _ = self.sessions.close_silent(id);
    }
}

/// 控制操作类别（change agent-sessions-kameo-migration D3：控制面词汇
/// 随三本 corr 台账迁 `agent_service::contract` —— 原路径 re-export，
/// 主 crate 经 `service_layer::CtrlOp` 继续可用，既有 use 零改写）。
pub use agent_service::contract::CtrlOp;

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
    /// 签账本域（task 3.2, D8/D19/D20）：四槽分区成员账本，一个实体
    /// 三格 surface 共订阅。**真身在 `TerminalApp.tabs`**（3.2 起），
    /// 此处为装配期占位、无读写方。
    pub tabs: TabsVM,
    /// **asset 域 handle（change asset-kameo-actor-pilot 试点模板）**：
    /// 域状态住在 worker 线程上的 `AssetVM` actor；本字段是 GUI 侧唯一
    /// 入口（快照读 / 命令出口 / 效果取件 / 观测计数）。
    pub asset: AssetDomain,
    /// **missive 域 handle（change clean-batch-actor-migration，asset 同款
    /// 模板）**：域状态住 worker 线程上的 `MissiveVM` actor；本字段是 GUI
    /// 侧唯一入口（快照读 / 命令出口 / 观测计数）。
    pub missive: MissiveDomain,
    /// **lua 域 handle（change clean-batch-actor-migration，asset 同款
    /// 模板）**：域状态住 worker 线程上的 `LuaVM` actor；本字段是 GUI
    /// 侧唯一入口（快照读 / 命令出口 / 效果取件 / 观测计数）。
    pub lua: LuaDomain,
    /// **cpp 域 handle（change clean-batch-actor-migration，asset 同款
    /// 模板）**：域状态住 worker 线程上的 `CppVM` actor。
    pub cpp: CppDomain,
    /// **workspace 域 handle（change workspace-kameo-migration D1，asset
    /// 同款模板）**：域状态住 worker 线程上的 `WorkspaceVM` actor；本字段
    /// 是 GUI 侧唯一入口（快照读 / 命令出口 / 效果取件 / 观测计数）。
    pub workspace: WorkspaceDomain,
    /// **sessions 域 handle（change agent-sessions-kameo-migration D1，
    /// asset/workspace 同款模板）**：域状态住 `SessionsVM` actor；本字段
    /// 是 GUI 侧唯一入口（快照读 / 命令出口 / 效果取件 / 观测计数）。
    pub sessions: SessionsDomain,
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
                workspace_service_factory,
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
        // 域整对迁移 (design D5): VM actor 随装载起（handle 注入实例 id,
        // 服务句柄现查 —— 重建后自动接新）。
        let asset_vm = AssetDomain::spawn(manager.actor_handle::<AssetService>(asset_id));
        // change lua-language-service-bus task 2.1: Lua 索引域服务
        // (design D6: 注册不门控 — release 常驻 idle 实例, 零线程)。
        manager.register_contract("lua", ContractId::of::<LuaContract>());
        manager
            .register_internal("lua", lua_service_factory, ContractId::of::<LuaContract>())
            .map_err(|e| format!("register lua: {e}"))?;
        let lua_id = manager
            .load(&"lua".into())
            .map_err(|e| format!("load lua: {e}"))?;
        // 域整对迁移 (clean-batch design D2): VM actor 随装载起，服务句柄
        // 从 manager 实例槽读回后直注（asset 同款）。
        let lua_vm = LuaDomain::spawn(manager.actor_handle::<LuaIndexService>(lua_id));
        // change cpp-language-service 4.1: C++ 索引域服务 (design D1/D7 —
        // 注册不门控, release 常驻 idle 实例, 进程随首个注入惰性起)。
        manager.register_contract("cpp", ContractId::of::<CppContract>());
        manager
            .register_internal("cpp", cpp_service_factory, ContractId::of::<CppContract>())
            .map_err(|e| format!("register cpp: {e}"))?;
        let cpp_id = manager
            .load(&"cpp".into())
            .map_err(|e| format!("load cpp: {e}"))?;
        // 域整对迁移 (clean-batch design D3/D4): VM actor 随装载起。
        let cpp_vm = CppDomain::spawn(manager.actor_handle::<CppIndexService>(cpp_id));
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
        // 域整对迁移 (clean-batch design D5): VM actor 随装载起，服务句柄
        // 从 manager 实例槽读回后直注（asset 同款）。
        let missive_vm = MissiveDomain::spawn(manager.actor_handle::<MissiveService>(missive_id));
        // GUI = 普通参与者: 自己的 mailbox + 订阅 (= 往路由表加规则, D7/D9)
        // watch 握手不在这里发: 刚 load 的实例仍 loading, tell 会被 fail-fast
        // 拒 (target not available) — 由 pump 见 agent Available 事件时补发。
        let listener = manager.new_mailbox(64);
        // change agent-sessions-kameo-migration D1/D5: sessions VM actor 随
        // 装载起（服务句柄直注）；agent PushPort 双直订在下方注册 ——
        // P1: 两 VM 各自订源, 不经对方转手。
        let sessions_vm = SessionsDomain::spawn(manager.actor_handle::<AgentService>(agent_id));
        // change workspace-kameo-migration D1/D8 + agent D6: workspace VM
        // actor 随装载起；B2 清场端口改 **typed**（SessionsDomain 命令 →
        // VM ask，句柄随重建自愈）—— 旧 Router+地址+envelope 清场实现退役。
        let close_port: std::sync::Arc<dyn workspace_service::contract::ClosePort> =
            std::sync::Arc::new(SessionsClosePort {
                sessions: sessions_vm.clone(),
            });
        let workspace_vm = WorkspaceDomain::spawn(
            manager.actor_handle::<WorkspaceService>(solution_id),
            Some(close_port),
        );
        // change agent-sessions-kameo-migration D5: agent PushPort 双直订
        // （typed Watch 注册即推冷启动; kameo actor 装载即收信, 不再等
        // Available —— envelope watch 握手退役）。
        let agent_actor = manager.actor_handle::<AgentService>(agent_id);
        let mut agent_watch_sent = false;
        let mut agent_watch_actor = None;
        if let Some(agent) = agent_actor.as_ref() {
            let s = sessions_vm.clone();
            let w = workspace_vm.clone();
            let ok_s = agent
                .tell(Watch {
                    deliver: Arc::new(move |v| {
                        s.push_projection(v);
                    }),
                })
                .try_send()
                .is_ok();
            let ok_w = agent
                .tell(Watch {
                    deliver: Arc::new(move |v| {
                        w.sessions(v);
                    }),
                })
                .try_send()
                .is_ok();
            agent_watch_sent = ok_s && ok_w;
            if agent_watch_sent {
                agent_watch_actor = Some(agent.id());
            }
        }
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
            asset: asset_vm,
            lua_id,
            lua: lua_vm,
            cpp_id,
            cpp: cpp_vm,
            missive_id,
            missive: missive_vm,
            workspace: workspace_vm,
            sessions: sessions_vm,
            events_seen: 0,
            states: HashMap::new(),
            watch: WatchLedger {
                agent_watch_sent,
                agent_ready: agent_watch_sent, // 注册即接上 (app 补推主题同位)
                agent_actor: agent_watch_actor,
            },
            tabs: TabsVM::default(),
        })
    }
}

/// `pump_once` 的返回：按域归组的入站件（design D3/D4a）。
///
/// 1.4：主泵接线据 [`InboundBatch::is_empty`] 决定 notify（今天
/// `ServiceLayer::pump() -> bool` 的等价物）；1.5 起实体壳按域消费
/// （`m.apply(items)`）。跨域三臂（STATE_CHANGE / ROUTE_ERROR）归
/// `transport` 桶。
#[derive(Default)]
pub struct InboundBatch {
    /// change workspace-kameo-migration: solution 桶随整对迁移退役 ——
    /// 树变更/git 完成经 typed push 直达 VM actor, 不再经 Listener/泵。
    /// change clean-batch-actor-migration: cpp 桶同前退役。
    /// change agent-sessions-kameo-migration: sessions 桶随整对迁移退役
    /// —— 投影/控制回执经 PushPort/typed ask 直达 VM actor。
    pub transport: Vec<Envelope>,
    /// 本轮产生的失败提示（配置回执 + 各域 `on_event` + route error 认领）。
    /// drain 只生不落（`bus_health` 也是域），由 dispatch 收尾时统一回灌。
    pub notices: Vec<Notice>,
}

impl InboundBatch {
    /// 有件 = 本轮有消费（`ServiceLayer::pump` 的 bool 契约）。
    pub fn is_empty(&self) -> bool {
        self.transport.is_empty() && self.notices.is_empty()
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
    /// 根自己落的两件事（D25: transport 事实归 transport 层）：
    /// - `events_seen` 计数（循环顶逐件，每件恰好计一次）；
    /// - `STATE_CHANGE` → 本地状态快照 + 六域 watch 握手补发。
    ///
    /// `ROUTE_ERROR` 只入 `transport` 桶：配对键分属各域，由 dispatch
    /// 逐域试配（各域 `note_route_error` 自查，非本域 corr = no-op）。
    pub fn drain(&mut self) -> InboundBatch {
        if !self.listener.poll() {
            return InboundBatch::default();
        }
        let envs: Vec<Envelope> = self.listener.drain().collect();
        let mut batch = InboundBatch::default();
        for env in envs {
            self.events_seen += 1;
            match env.kind {
                // ---- 跨域三臂之二: 留 transport 层 (选项 B) ----
                KIND_STATE_CHANGE => {
                    self.on_state_change(&env);
                    batch.transport.push(env);
                }
                // change workspace-kameo-migration: solution 桶退役 ——
                // 树变更/git 完成 typed 直达 VM actor (整对迁移 D1)。
                // ROUTE_ERROR 与未知 kind: 归 transport 桶 (前者待 dispatch
                // 逐域试配, 后者原 catch-all 臂)
                _ => batch.transport.push(env),
            }
        }
        batch
    }


    /// `KIND_STATE_CHANGE` 臂（跨域，选项 B 留 transport 层）：本地状态
    /// 快照 + agent 推口换绑（Available 后按 actor 身份幂等重注册 ——
    /// typed Watch 已不经 transport，装配期注册在 bootstrap；换绑只服务
    /// 实例重建。握手要 `manager`/域句柄，域 VM 摸不到，故整臂归根）。
    fn on_state_change(&mut self, env: &Envelope) {
        let Ok(change) = env.downcast::<StateChange>() else {
            return;
        };
        self.states.insert(change.instance, change.to);
        // agent 就绪 → 推口/句柄换绑 (change agent-sessions-kameo-migration
        // D5: typed Watch 注册即推; 实例重建换 actor 即重注册 —— 同 id
        // 幂等, 一次性守卫语义不变)。
        if change.instance == self.agent_id && change.to == ServiceState::Available {
            if let Some(agent) = self.manager.actor_handle::<AgentService>(self.agent_id)
                && self.watch.agent_actor != Some(agent.id())
            {
                let s = self.sessions.clone();
                let w = self.workspace.clone();
                let ok_s = agent
                    .tell(Watch {
                        deliver: Arc::new(move |v| {
                            s.push_projection(v);
                        }),
                    })
                    .try_send()
                    .is_ok();
                let ok_w = agent
                    .tell(Watch {
                        deliver: Arc::new(move |v| {
                            w.sessions(v);
                        }),
                    })
                    .try_send()
                    .is_ok();
                if ok_s && ok_w {
                    self.sessions.set_agent(Some(agent.clone()));
                    self.watch.agent_watch_sent = true;
                    self.watch.agent_ready = true; // 一次性: app 补推主题
                    self.watch.agent_actor = Some(agent.id());
                }
            }
        }
        // change workspace-kameo-migration: workspace watch 握手改 typed
        // (VM `ensure_service` 自持, 服务重建自动重发) —— envelope 握手退役。
    }
}

#[cfg(test)]
mod bootstrap_tests;
