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

use view_model_layer::types::agent::contract::{
    AttachOk, SessionId, SessionView,
};
use view_model_layer::types::{
    Corr, Payload, Route, Service, ServiceCtx,
};
// test-only: 状态快照/路由错误断言。
#[cfg(test)]
use view_model_layer::types::KIND_STATE_CHANGE;
// test-only: 测试夹具注入信封 (git 完成 / route_error); 生产分发不构信封。
#[cfg(test)]
use view_model_layer::types::Envelope;
use view_model_layer::types::{InstanceId, ServiceState};
use view_model_layer::types::KIND_ROUTE_ERROR;
// test-only: 契约 marker 断言 / 测试服务 stub (mod tests 经 use super::* 取)。
#[cfg(test)]
use view_model_layer::types::agent::contract::AgentContract;
#[cfg(test)]
use view_model_layer::types::ContractId;
// change solution-service task 2.2: Solution/Project 域服务接入（design D1）。
use view_model_layer::types::solution::contract::{
    ActionInvoke, KIND_ACTION as KIND_SOL_ACTION, KIND_LOAD, OpResult as SolOpResult, TreeSnapshot,
};
// test-only: repo_badge 门面已随 3.3 join 迁 VM 退役 (渲染断言走
// `repo-badge-{key}-{state}` 锚点) —— `RepoState` 导入随之退役。
// test-only: 回执错误配对断言 (git 完成用例在函数内自带 use)。
#[cfg(test)]
use view_model_layer::types::solution::contract::OpError as SolOpError;
// change asset-kameo-actor-pilot (task 2.4): asset 域退出 envelope 通路 —
// kind 常量与 ask 提交面随整对迁移退役; 面板镜像读 VM actor 快照口。
use view_model_layer::types::asset::contract::AssetRegistration;
#[cfg(test)]
use view_model_layer::types::asset::contract::TreeSnapshot as AstTreeSnapshot;
// change lua-language-service-bus task 2.1–2.4（clean-batch 改 actor 通路）。
// test-only: lua_hits / lua_view 读口 (task 5.3 起生产走 DomainHandles)。
#[cfg(test)]
use view_model_layer::types::lua::SymbolHit;
#[cfg(test)]
use view_model_layer::types::lua::contract::IndexSnapshot;
// change cpp-language-service task 4.1（clean-batch 改 actor 通路）。
use view_model_layer::types::cpp::SymbolHit as CppSymbolHit;
use view_model_layer::types::cpp::contract::IndexSnapshot as CppIndexSnapshot;
// test-only: missive_view / missive_debug_result 读口 (clean-batch 后读
// MissiveDomain 快照口, 返回 owned)。
#[cfg(test)]
use view_model_layer::types::missive::contract::{MissiveSnapshot, OpResult as MissiveOpResult};
// change introduce-view-model-layer task 1.1/1.2: transport 骨架、core.fake
// 契约类型与 CtrlOp (控制台账值类型) 迁 view-model-layer (模型区, 零 gpui)。
use view_model_layer::{
    BusHealthVM, CorePing, CorePong, CppDomain, InboundBatch, LuaDomain, MissiveDomain, RouteErr,
    SessionsVM,
    SinkRef, ThemePrefVM, ViewModelRoot, WorkspaceVM, push_notice,
};
use gpui_kit::App;
#[cfg(not(test))]
use gpui_kit::{AppContext, Entity};
// 旧 API 面保留: `crate::service_layer::CtrlOp` 路径不变 (app.rs 等现读点)。
pub use view_model_layer::CtrlOp;
use std::future::Future;
use std::path::{Path, PathBuf};

// task 1.2/1.3 已迁 `view_model_layer` 的项：`CtrlOp`（上方 pub use）、
// `push_notice`（顶部 use 引入，本文件 submit_* 仍用）；`failed_of` 随控制
// 回执臂迁走，本文件不再需要。

/// 生产会话工厂: `RpcSession` 后端 (embed change task 2.4, design D2 ——
/// 服务侧持有 RpcSession 生死, attach 三件来源)。原 PiAgentShell/EmbeddedApp
/// ansi 包装随 group4 删除。
/// 测试构建不编译本函数 — 测试工厂由 task 3.3 接入 (cfg 选择见 bootstrap)。
#[cfg(not(test))]
fn spawn_pi_session(
    _name: String,
    root: std::path::PathBuf,
) -> Result<Box<dyn view_model_layer::types::agent::session::SessionIo>, String> {
    Ok(Box::new(view_model_layer::types::agent::rpc_io::RpcSessionIo::spawn(root)?))
}

/// 生产工厂: `AgentService` + 真实 spawn (task 3.2, design D2)。
#[cfg(not(test))]
fn gui_agent_factory(ctx: ServiceCtx) -> Box<dyn Service> {
    Box::new(view_model_layer::types::agent::AgentService::with_factory(
        ctx,
        std::sync::Arc::new(spawn_pi_session),
    ))
}

#[cfg(test)]
pub(crate) mod test_sessions;

/// 测试工厂: 可检视测试会话 (登记表按 root 隔离; task 3.2/3.3)。
#[cfg(test)]
fn gui_test_agent_factory(ctx: ServiceCtx) -> Box<dyn Service> {
    Box::new(view_model_layer::types::agent::AgentService::with_factory(
        ctx,
        test_sessions::factory(),
    ))
}

/// GUI 参与者的服务层 —— **薄壳**（task 1.2, design D18/D21）。
///
/// transport 与域状态已迁 `view_model_layer::ViewModelRoot`（六域五件套 +
/// GUI 域），本结构只持 `root` 与测试观测面。字段直读经 `Deref` 转发
/// （过渡期 API 面：`app.service_layer.states` 等现读点零改动；方法调用
/// 按 ServiceLayer 自身优先解析，签名全部保留 = "暂保留旧 API 面"，
/// 切换清场见 `WorkspaceVM::clear_all_sessions`（3.4 迁出）。
///
/// **壳内一律用 `self.root.…` 直路径**：Deref 是整体借用，pump 的
/// drain 循环（借 `listener`）与循环体（借 `notices`/台账）若都走
/// Deref 会互相冲突——借用必须走不相交的字段投影。
pub struct ServiceLayer {
    /// 模型区根（transport + 六服务域 + GUI 域）。
    pub root: ViewModelRoot,
    /// (change asset-kameo-actor-pilot: asset 受理计数移
    /// `view_model_layer::AssetCounters` —— 见 `asset_register_sends()` 等
    /// 方法; 旧 cfg(test) 字段随实体壳退役。)
    /// 测试观测面：`solution.action` 发送次数 —— task 5.1 会话前置门
    /// （design D3 路线 A; agent-worktree-sessions D2 删前清场）的判据：
    /// 有会话（任何状态, 含 Exited）拦下 ⇒ 本计数不增；无任何会话放行
    /// ⇒ 增 1。[`Self::submit_action`] 是 solution 动作的唯一写入口。
    #[cfg(test)]
    pub(crate) sol_action_sends: usize,
    /// 测试注入覆盖已单源化搬入 `WorkspaceVM::tree_view_override`
    /// (change merge-workspace-domain 3.3: join 住 VM, 抗踩保护同处)。
    /// **六服务域值载体（仅测试构建）** —— design D29。
    ///
    /// 生产侧状态住在 `TerminalApp` 的六个 `Entity<XxxVM>` 里（一域一实体，
    /// 无关域翻转不唤醒）；本 crate 的测试构建没有窗口、也拿不到 `cx`，
    /// 于是同一批纯 VM 直接挂在这（**不经 `Deref`** —— 字段在本结构上，
    /// `layer.lua` 等现读点零改动）。两处都是同一套纯状态机，生产多一层
    /// notify 而已。
    ///
    /// **两态同名**（design D29）：生产 = `Entity<XxxVM>`（实体壳，翻转才
    /// `notify` 本域订阅者）；测试 = 同一套纯 VM 值（无窗口、无 `cx`）。
    /// 访问一律经 `*_of` / `with_*_mut` 助手 —— 签名两态相同，调用方写法
    /// 统一为 `foo(Some(cx))`（生产）/ `foo(None)`（测试）。
    #[cfg(not(test))]
    pub sessions: Entity<SessionsVM>,
    #[cfg(test)]
    pub sessions: SessionsVM,
    /// asset 域 handle（change asset-kameo-actor-pilot 试点）：状态住在
    /// worker 线程的 VM actor, 本字段是唯一出入口 —— 两态同型, 实体壳
    /// 对该域退役。
    pub asset: view_model_layer::AssetDomain,
    /// lua 域 handle（change clean-batch-actor-migration，asset 同款）：
    /// 状态住 worker 线程的 VM actor, 本字段是唯一出入口 —— 两态同型。
    pub lua: LuaDomain,
    /// cpp 域 handle（change clean-batch-actor-migration，asset 同款）。
    pub cpp: CppDomain,
    /// missive 域 handle（change clean-batch-actor-migration，asset 同款）：
    /// 状态住 worker 线程的 VM actor, 本字段是唯一出入口 —— 两态同型,
    /// 实体壳对该域退役。
    pub missive: MissiveDomain,
    /// 主题偏好域（task 2.10, D16 修正）：mode + 已应用位 + 存失败回灌。
    #[cfg(not(test))]
    pub theme_pref: Entity<ThemePrefVM>,
    #[cfg(test)]
    pub theme_pref: ThemePrefVM,
    /// 工作区域（task 2.6）：打开编排 `LoadState` + 折叠集 + 历史判决。
    #[cfg(not(test))]
    pub workspace: Entity<WorkspaceVM>,
    #[cfg(test)]
    pub workspace: WorkspaceVM,
    /// 总线健康域（task 5.5, design D14）：采样 + 脏门 + notice 两件套。
    #[cfg(not(test))]
    pub bus_health: Entity<BusHealthVM>,
    #[cfg(test)]
    pub bus_health: BusHealthVM,
}

// task 1.2 薄壳转发：字段直读经 Deref 落到 root（过渡期 API 面，4.5 随
// 薄壳一起退役）。**壳内代码不要用这条路径** — 见结构体文档的借用注记。
impl std::ops::Deref for ServiceLayer {
    type Target = ViewModelRoot;

    fn deref(&self) -> &ViewModelRoot {
        &self.root
    }
}

impl std::ops::DerefMut for ServiceLayer {
    fn deref_mut(&mut self) -> &mut ViewModelRoot {
        &mut self.root
    }
}

impl ServiceLayer {
    // ---- delete-worktree 门比较键（change merge-workspace-domain 3.2, 方案 1）----
    //
    // 跨源路径必须 canonicalize 才能正确比较（macOS `/var` vs
    // `/private/var` 同目录不同串），而 canon 读 symlink = **IO** ——
    // 只能住 shell：VM 禁 IO（D27 + spec *View-models perform no IO and
    // external facts enter as parameters*）。D26 口径：**事件边界先规范
    // 后入参** —— 本模块在信封落地时把比较键算好、作参数写回 VM，门在
    // VM 内只剩纯比较。
    //
    // raw 字段（`tree_view` / `sessions_view`）**不动**：它们供渲染与行 id
    // （`project-name-{root}`），改 canon 会让锚点失配、破断言零改写。

    /// 树快照 → 门比较键：`(project 名, [canon worktree 路径], canon root)`。
    fn gate_projects_of(snap: &TreeSnapshot) -> Vec<(String, Vec<PathBuf>, PathBuf)> {
        let canon = crate::host::canonicalize_or_self;
        snap.hierarchy
            .iter()
            .flat_map(|s| s.projects.iter())
            .map(|p| {
                (
                    p.desc.name.clone(),
                    p.worktrees.iter().map(|w| canon(&w.path)).collect(),
                    canon(&p.desc.root),
                )
            })
            .collect()
    }

    /// 会话投影 → 门比较键：`(会话名, canon project_root)`。
    fn gate_sessions_of(view: &SessionView) -> Vec<(String, PathBuf)> {
        let canon = crate::host::canonicalize_or_self;
        view.sessions
            .iter()
            .map(|s| (s.name.clone(), canon(&s.project_root)))
            .collect()
    }

    /// 从 VM 的 raw 快照重建门比较键并回写（canon 在此 = shell 侧 IO）。
    ///
    /// 树读 `override.or(tree_view)` —— 与 [`WorkspaceVM::ws_view`] 同源
    /// （注入覆盖优先，不被服务首推空快照踩掉）。无树/无投影 → 键清空 →
    /// 门放行，与旧 `tree_view()?` / `sessions_view()?` 的早退语义等价。
    fn refresh_gate_keys(&mut self, cx: Option<&mut App>) {
        let (snap, view) = {
            let vm = self.workspace_of(cx.as_deref());
            (
                vm.tree_view_override
                    .as_ref()
                    .or(vm.tree_view.as_ref())
                    .cloned(),
                vm.sessions_view.clone(),
            )
        };
        let projects = snap.as_ref().map(Self::gate_projects_of).unwrap_or_default();
        let sessions = view.as_ref().map(Self::gate_sessions_of).unwrap_or_default();
        self.with_workspace_mut(cx, |vm| {
            vm.gate_projects = projects;
            vm.gate_sessions = sessions;
        });
    }

    //
    // 生产 = 实体壳（`Entity::read` / `Entity::update`，翻转才 `notify`
    // 本域订阅者）；测试 = 本结构上的同名纯值字段（无窗口、无 `cx`）。
    // 调用方一律 `foo(Some(cx))` / `foo(None)`，不必知道态别 —— 这是
    // "prod 代码在测试构建里也要能编译" 的唯一无 `cfg` 解。

    /// `sessions` 域读口（共享借用）。
    pub fn sessions_of<'a>(&'a self, cx: Option<&'a App>) -> &'a SessionsVM {
        #[cfg(not(test))]
        {
            self.sessions.read(cx.expect("生产侧读 sessions 域必须带 cx"))
        }
        #[cfg(test)]
        {
            let _ = cx;
            &self.sessions
        }
    }

    /// `sessions` 域写口（独占借用；生产走 `Entity::update` = 落地 + 本域
    /// notify，测试直接给 `&mut` 纯值）。
    pub fn with_sessions_mut<R>(
        &mut self,
        cx: Option<&mut App>,
        f: impl FnOnce(&mut SessionsVM) -> R,
    ) -> R {
        #[cfg(not(test))]
        {
            // R4「域状态翻转 SHALL 唤醒本域全部订阅者」—— 显式 notify
            // (gpui 合并同实体同拍的重复 notify: 一拍一域只醒一次)。
            self.sessions
                .update(cx.expect("生产侧写 sessions 域必须带 cx"), |vm, cx| {
                    let out = f(vm);
                    cx.notify();
                    out
                })
        }
        #[cfg(test)]
        {
            let _ = cx;
            f(&mut self.sessions)
        }
    }

    // change merge-workspace-domain 3.1: 原 `solution_of` / `with_solution_mut`
    // 退役 —— SolutionVM 并入 WorkspaceVM, 读写一律经 `workspace_of` /
    // `with_workspace_mut`（同一实体, 同一 notify 面）。

    // ---- asset 域（actor 化, change asset-kameo-actor-pilot）----
    // 旧 `asset_of`/`with_asset_mut`（实体壳借用面）随迁移退役: 读 =
    // `asset.snapshot()/asset.view()`（无锁快照）, 写 = 命令口
    // `submit_asset_*`（try_send fail-fast）。

    /// 受理计数（旧 cfg(test) 字段的后继; task 5.1 观测口同源）。
    /// **仅测试构建**：生产读面走 `asset.counters()`（bus_health 采样），
    /// 这三个方法只被断言调用 —— cfg 门如实标注, 消 dead_code 警告。
    #[cfg(test)]
    pub fn asset_register_sends(&self) -> usize {
        self.asset.counters().register_sends
    }
    #[cfg(test)]
    pub fn asset_refresh_sends(&self) -> usize {
        self.asset.counters().refresh_sends
    }
    #[cfg(test)]
    pub fn asset_action_sends(&self) -> usize {
        self.asset.counters().action_sends
    }

    /// `theme_pref` 域读口（共享借用）。
    pub fn theme_pref_of<'a>(&'a self, cx: Option<&'a App>) -> &'a ThemePrefVM {
        #[cfg(not(test))]
        {
            self.theme_pref.read(cx.expect("生产侧读 theme_pref 域必须带 cx"))
        }
        #[cfg(test)]
        {
            let _ = cx;
            &self.theme_pref
        }
    }

    /// `theme_pref` 域写口（独占借用）。
    pub fn with_theme_pref_mut<R>(
        &mut self,
        cx: Option<&mut App>,
        f: impl FnOnce(&mut ThemePrefVM) -> R,
    ) -> R {
        #[cfg(not(test))]
        {
            // R4: 翻转才 notify 本域订阅者。
            self.theme_pref
                .update(cx.expect("生产侧写 theme_pref 域必须带 cx"), |vm, cx| {
                    let out = f(vm);
                    cx.notify();
                    out
                })
        }
        #[cfg(test)]
        {
            let _ = cx;
            f(&mut self.theme_pref)
        }
    }

    /// `workspace` 域读口（共享借用）。
    pub fn workspace_of<'a>(&'a self, cx: Option<&'a App>) -> &'a WorkspaceVM {
        #[cfg(not(test))]
        {
            self.workspace.read(cx.expect("生产侧读 workspace 域必须带 cx"))
        }
        #[cfg(test)]
        {
            let _ = cx;
            &self.workspace
        }
    }

    /// `workspace` 域写口（独占借用）。
    pub fn with_workspace_mut<R>(
        &mut self,
        cx: Option<&mut App>,
        f: impl FnOnce(&mut WorkspaceVM) -> R,
    ) -> R {
        #[cfg(not(test))]
        {
            // R4: 翻转才 notify 本域订阅者。
            self.workspace
                .update(cx.expect("生产侧写 workspace 域必须带 cx"), |vm, cx| {
                    let out = f(vm);
                    cx.notify();
                    out
                })
        }
        #[cfg(test)]
        {
            let _ = cx;
            f(&mut self.workspace)
        }
    }

    /// `bus_health` 域读口（共享借用）。
    /// 消费方 = threads-pipeline render (debug-only 模块) 与测试分支 ——
    /// release 无调用点, 故 `cfg(debug_assertions)` 而非 `cfg(test)`。
    #[cfg(debug_assertions)]
    pub fn bus_health_of<'a>(&'a self, cx: Option<&'a App>) -> &'a BusHealthVM {
        #[cfg(not(test))]
        {
            self.bus_health.read(cx.expect("生产侧读 bus_health 域必须带 cx"))
        }
        #[cfg(test)]
        {
            let _ = cx;
            &self.bus_health
        }
    }

    /// `bus_health` 域写口（独占借用）。
    pub fn with_bus_health_mut<R>(
        &mut self,
        cx: Option<&mut App>,
        f: impl FnOnce(&mut BusHealthVM) -> R,
    ) -> R {
        #[cfg(not(test))]
        {
            // R4: 翻转才 notify 本域订阅者 (采样脏门在 VM 内, 同值不进这)。
            self.bus_health
                .update(cx.expect("生产侧写 bus_health 域必须带 cx"), |vm, cx| {
                    let out = f(vm);
                    cx.notify();
                    out
                })
        }
        #[cfg(test)]
        {
            let _ = cx;
            f(&mut self.bus_health)
        }
    }

    /// task 5.5 (D14): **每拍泵采样**总线三件 `{pending, listener_backlog,
    /// states}` → BusHealthVM。脏门在 VM 内 —— 逐项同值返回 `false`,
    /// 本方法据此**不 notify** (R4 "翻转才唤醒" 在采样路径上的落点;
    /// notify 的同轮去重只吃同拍重复, 不吃跨拍同值)。
    pub fn sample_bus(
        &mut self,
        cx: Option<&mut App>,
        pending: usize,
        listener_backlog: usize,
        states: &std::collections::HashMap<InstanceId, ServiceState>,
    ) -> bool {
        #[cfg(not(test))]
        {
            let mut changed = false;
            self.bus_health
                .update(cx.expect("生产侧采样须带 cx"), |vm, cx| {
                    if vm.sample_bus(pending, listener_backlog, states) {
                        cx.notify();
                        changed = true;
                    }
                });
            changed
        }
        #[cfg(test)]
        {
            let _ = cx;
            self.bus_health.sample_bus(pending, listener_backlog, states)
        }
    }

    /// 环境拍 (threads/dropped/sessions) —— 由 threads-pipeline section
    /// **可见时**回灌 (OS 查询按 spec 受可见性门控, 不进泵); 同脏门。
    /// 消费方在 `#![cfg(debug_assertions)]` 的 debug 模块 —— release 无调用点。
    #[cfg(debug_assertions)]
    pub fn sample_env(
        &mut self,
        cx: Option<&mut App>,
        threads: Option<u32>,
        dropped_frames: u64,
        sessions: usize,
    ) -> bool {
        #[cfg(not(test))]
        {
            let mut changed = false;
            self.bus_health
                .update(cx.expect("生产侧采样须带 cx"), |vm, cx| {
                    if vm.sample_env(threads, dropped_frames, sessions) {
                        cx.notify();
                        changed = true;
                    }
                });
            changed
        }
        #[cfg(test)]
        {
            let _ = cx;
            self.bus_health.sample_env(threads, dropped_frames, sessions)
        }
    }

    /// actor 路计数采样（按域；change clean-batch task 5.1）：域 VM/服务
    /// 面失败计数 → BusHealthVM（debug 签总线健康读数语义等价、来源
    /// 换位; 同脏门口径）。
    pub fn sample_actor(
        &mut self,
        cx: Option<&mut App>,
        domain: &'static str,
        send_fails: usize,
        ask_timeouts: usize,
    ) -> bool {
        #[cfg(not(test))]
        let mut cx = cx;
        #[cfg(not(test))]
        {
            let mut changed = false;
            self.bus_health
                .update(cx.as_deref_mut().expect("生产侧采样须带 cx"), |vm, cx| {
                    if vm.sample_actor(domain, send_fails, ask_timeouts) {
                        cx.notify();
                        changed = true;
                    }
                });
            changed
        }
        #[cfg(test)]
        {
            let _ = cx;
            self.bus_health.sample_actor(domain, send_fails, ask_timeouts)
        }
    }

    /// 启动接线：扫描 `scan_dir`（= 设计中的 `plugins/` 落点）建 Catalog，
    /// 注册并装载核心假服务，注册 GUI mailbox、订阅其状态翻转。
    /// `cx`：生产传 `Some(cx)`（六域在此升格为**实体壳**），测试无窗口
    /// 传 `None`（域状态直接挂本结构的纯值字段）。签名两态相同 —— 调用点
    /// 不需要 `cfg`（design D29）。
    pub fn bootstrap(scan_dir: &Path, cx: Option<&mut App>) -> Result<Self, String> {
        #[cfg(not(test))]
        let cx = cx.expect("生产 bootstrap 必须传 Some(cx)");
        #[cfg(test)]
        let _ = cx;
        // task 1.1: 扫描 / 注册契约 / 装载 core.fake + 六服务 / 建 listener /
        // 订阅的骨架已迁 `view_model_layer::ViewModelRoot::bootstrap`。
        // **工厂选择留在这**: `cfg(test)` 指主 crate 的测试构建 (可检视测试
        // 会话, 登记表按 root 隔离), 链接进来的下游 crate 恒为非测试编译 —
        // 构建期选择必须留在调用方才看得见测试配置。
        #[cfg(not(test))]
        let factory: view_model_layer::types::ServiceFactory = gui_agent_factory;
        #[cfg(test)]
        let factory: view_model_layer::types::ServiceFactory = gui_test_agent_factory;
        // task 1.2 薄壳装配: 状态已随五件套迁 ViewModelRoot, 本函数只剩
        // 工厂选择与壳装配 (root 内含 transport + 六域 + GUI 域初始值)。
        let root = ViewModelRoot::bootstrap(scan_dir, factory)?;
        // asset 域 handle 随根装配 (VM actor 已在 worker 线程起, design D5)
        let asset = root.asset.clone();
        // missive 域 handle 随根装配 (clean-batch, asset 同款)
        let missive = root.missive.clone();
        // lua 域 handle 随根装配 (clean-batch, asset 同款)
        let lua = root.lua.clone();
        // cpp 域 handle 随根装配 (clean-batch, asset 同款)
        let cpp = root.cpp.clone();
        // 3.4 (B2): 总线发送口注入 workspace 域 —— VM 作为节点自己发信
        // (route 解析到当前实例, 同旧 manager.tell)。回执地址取 GUI 参与者
        // (listener), 保证回执路径与旧实现一致。
        let router = root.manager.router().clone();
        let addr = root.listener.address().clone();
        Ok(ServiceLayer {
            root,
            #[cfg(not(test))]
            sessions: cx.new(|_| SessionsVM::default()),
            #[cfg(test)]
            sessions: SessionsVM::default(),
            asset,
            lua,
            cpp,
            missive,
            #[cfg(not(test))]
            theme_pref: cx.new(|_| ThemePrefVM::default()),
            #[cfg(test)]
            theme_pref: ThemePrefVM::default(),
            #[cfg(not(test))]
            workspace: cx.new(|_| WorkspaceVM {
                router: Some(router.clone()),
                addr: Some(addr.clone()),
                ..WorkspaceVM::default()
            }),
            #[cfg(test)]
            workspace: WorkspaceVM {
                router: Some(router),
                addr: Some(addr),
                ..WorkspaceVM::default()
            },
            #[cfg(not(test))]
            bus_health: cx.new(|_| BusHealthVM::default()),
            #[cfg(test)]
            bus_health: BusHealthVM::default(),
            #[cfg(test)]
            sol_action_sends: 0,
        })
    }

    /// 一次消息循环迭代 —— task 1.3 转发到模型区：drain / KIND 分发 /
    /// 落地已迁 `ViewModelRoot::pump_once`（按域归组返回入站件）；本方法
    /// 保留 `bool` 契约（有件 = true）。泵节奏与"取到帧即停"判据在调用方
    /// 不变（task 1.4 再把调用点切到 `pump_once`）。
    /// 兼容驱动口: 新代码一律 pump_once (task 1.4); begin_open 轮询删除后
    /// 生产无调用点, 只剩同文件测试在驱 —— cfg(test) 挂身。
    /// 一次消息循环迭代（测试驱动口）：`drain` 归组 → `dispatch` 落地。
    #[cfg(test)]
    pub fn pump(&mut self) -> bool {
        let batch = self.root.drain();
        if batch.is_empty() {
            return false;
        }
        self.dispatch(None, &batch);
        true
    }

    /// **落地一拍入站件**（design D29：`drain` 只归组，落地在此）。
    ///
    /// 空桶即 `continue` —— 无关域零唤醒是**结构性事实**（spec
    /// "an unrelated domain flip does not wake a domain"）。本方法两态
    /// 同签名：测试走纯值字段，生产走 `Entity::update` + 本域 `notify`，
    /// 因此**全仓只有这一份分发臂**（原先准备的两份对齐副本已合并）。
    ///
    /// ROUTE_ERROR 广播逐域试配：corr 全局唯一 ⇒ 各域台账互不相交，
    /// 顺序只影响"谁先认领"的等价性，此处保留原 notice 文案的先后。
    pub fn dispatch(&mut self, cx: Option<&mut App>, batch: &InboundBatch) -> Vec<(Option<String>, String)> {
        let mut cx = cx;
        // 3.2: 本拍树/会话投影是否落地 —— 落了才重建门比较键 (省掉无关拍的 canon)。
        let mut gate_dirty = false;
        let mut notices: Vec<(Option<String>, String)> = batch.notices.clone();
        for env in &batch.sessions {
            self.with_sessions_mut(cx.as_deref_mut(), |vm| vm.on_event(env, &mut notices));
            // 双订阅 (T2 甲): agent 投影同时喂 workspace 域 —— 两 VM 各自
            // 收同一件, 不经对方拉取 (P1 禁长链)。控制回执只归 sessions。
            if env.kind == view_model_layer::types::agent::contract::KIND_SESSIONS_CHANGED {
                self.with_workspace_mut(cx.as_deref_mut(), |vm| vm.on_event(env, &mut notices));
                gate_dirty = true; // 会话投影变了 → 门键同源重建
            }
        }
        for env in &batch.solution {
            self.with_workspace_mut(cx.as_deref_mut(), |vm| vm.on_event(env, &mut notices));
            // 3.2 方案 1: 树镜像可能变了 → 门比较键需在**事件边界**重建
            // (canon 是 IO, 只能住 shell; 结果作参数回写 VM)。
            gate_dirty = true;
        }
        // change asset-kameo-actor-pilot (task 2.4): asset 桶随整对迁移退役
        // —— 服务推送经 typed tell 直达 VM actor, 不再过泵。
        // change clean-batch-actor-migration: lua/cpp 桶随整对迁移退役 ——
        // 服务推送经 typed tell 直达 VM actor, 不再过泵。
        // change clean-batch-actor-migration: missive 桶随整对迁移退役 ——
        // 服务推送经 typed tell 直达 VM actor, 不再过泵。
        for env in batch.transport.iter().filter(|e| e.kind == KIND_ROUTE_ERROR) {
            let msg = env
                .downcast::<view_model_layer::types::RouteError>()
                .map(|e| e.to_string())
                .unwrap_or_else(|_| "route error".to_string());
            let corr = env.corr;
            let mut claim = RouteErr::Unclaimed;
            if let RouteErr::Unclaimed = claim {
                claim = self.with_sessions_mut(cx.as_deref_mut(), |vm| vm.note_route_error(corr, &msg));
            }
            if let RouteErr::Unclaimed = claim {
                claim = self.with_workspace_mut(cx.as_deref_mut(), |vm| vm.note_route_error(corr, &msg));
            }
            match claim {
                RouteErr::Claimed(Some(n)) => notices.push(n),
                RouteErr::Claimed(None) => {}
                RouteErr::Unclaimed => notices.push((None, format!("服务请求失败: {msg}"))),
            }
        }
        // notice 回灌总线健康域 (5.5 迁实体后改为该域的 update)。
        for (action, text) in notices.drain(..) {
            self.with_bus_health_mut(cx.as_deref_mut(), |vm| {
                push_notice(&mut vm.queue, action.as_deref(), text);
            });
        }
        // 3.2 方案 1: 事件边界重建门比较键 (canon = shell 侧 IO, 结果作
        // 参数回写 VM —— spec: external facts enter as parameters)。
        if gate_dirty {
            self.refresh_gate_keys(cx);
        }
        Vec::new()
    }

    /// 控制操作 ask 通道（task 3.1；D6 用户操作一律 ask）：发件并记台账，
    /// 回执/route_error 由 `pump` 配对 → 失败入 notice（spec delta 点名操作）。
    #[allow(dead_code)] // task 3.2 app 控制链接线
    pub fn submit_control(
        &mut self,
        cx: Option<&mut App>,
        route: Route,
        op: CtrlOp,
        kind: &'static str,
        payload: Payload,
        label: &'static str,
    ) -> Result<Corr, view_model_layer::types::RouteError> {
        // task 4.5 (D2): 本体下沉 `ViewModelRoot::submit_control`
        // (attach 载荷需 SinkRef, 台账配对归 root), 此处留转发薄口。
        // 台账在 sessions 域 ⇒ 经助手落位 (两态同签名)。
        let ServiceLayer {
            root, sessions, ..
        } = self;
        #[cfg(not(test))]
        {
            sessions.update(cx.expect("生产侧写 sessions 域必须带 cx"), |vm, _| {
                root.submit_control(vm, route, op, kind, payload, label)
            })
        }
        #[cfg(test)]
        {
            let _ = cx;
            root.submit_control(sessions, route, op, kind, payload, label)
        }
    }

    /// 起 sink + 提交 Attach ask（design D29: 台账在 sessions 域, 经
    /// 本结构的实体/纯值两态落位；`ViewModelRoot::spawn_and_attach` 的
    /// 域参数版由本方法代填）。
    pub fn spawn_and_attach(
        &mut self,
        cx: Option<&mut App>,
        id: SessionId,
    ) -> Result<(SinkRef, Corr), view_model_layer::types::RouteError> {
        let ServiceLayer {
            root, sessions, ..
        } = self;
        #[cfg(not(test))]
        {
            sessions.update(cx.expect("生产侧写 sessions 域必须带 cx"), |vm, _| {
                root.spawn_and_attach(vm, id)
            })
        }
        #[cfg(test)]
        {
            let _ = cx;
            root.spawn_and_attach(sessions, id)
        }
    }

    /// 挂载对齐 API (task 3.6, design D7) —— attach 流程从"消费队列"升级为
    /// "读状态差集": VM 持 `attached: session -> AttachOk` 真值, 壳每拍据
    /// 现场 (components/mounting) 决定建/补。以下三法即 D7 的判决读口。
    pub fn wants_submit(&mut self, cx: Option<&mut App>) -> Vec<SessionId> {
        let mut cx = cx;
        self.with_sessions_mut(cx.as_deref_mut(), |vm| vm.wants_submit())
    }
    /// "该挂"集: 已收 AttachOk 的会话 (非破坏, 壳比对 components)。
    pub fn wants_mount(&self, cx: Option<&App>) -> Vec<(SessionId, AttachOk)> {
        self.sessions_of(cx).mount_wants()
    }
    /// 组件建成销账 (壳在 from_parts 后调, spec: mounted 确认)。
    pub fn finish_mount(&mut self, cx: Option<&mut App>, sid: SessionId) {
        self.with_sessions_mut(cx, |vm| vm.finish_mount(sid));
    }
    /// 投影掉行 → 提交/待挂两集同步收缩 (D7 摘臂的 VM 半边)。
    pub fn note_live(&mut self, cx: Option<&mut App>, live: &[SessionId]) {
        self.with_sessions_mut(cx, |vm| vm.note_live(live));
    }

    /// solution 动作 ask 通道（design D6 写入口单点 / D7 路由键）：
    /// 统一发 `solution.action`，台账记 `(action_id, label)` — 回执配对后
    /// **按 id 路由、label 只进显示文案**（改文案不得改行为）。
    /// 回执/route_error 由 `pump` 配对，失败入 notice；成功回执自带树快照
    /// 进镜像。
    pub fn submit_action(
        &mut self,
        cx: Option<&mut App>,
        action_id: &str,
        node: Option<String>,
        args: Option<Payload>,
        label: &str,
    ) -> Result<Corr, view_model_layer::types::RouteError> {
        #[cfg(test)]
        {
            self.sol_action_sends += 1;
        }
        let corr = self.root.listener.submit(
            Route::Service("solution".into()),
            KIND_SOL_ACTION,
            Payload::new(ActionInvoke {
                node,
                action_id: action_id.to_string(),
                args,
            }),
        )?;
        self.with_workspace_mut(cx, |vm| {
            vm.pending_sol_ops
                .insert(corr, (action_id.to_string(), label.to_string()));
        });
        Ok(corr)
    }

    /// 当前项目树镜像（视图/交树渲染源；`tree_changed` 快照 + 操作回执）。
    #[allow(dead_code)] // 视图读取在 5.x 接线
    pub fn tree_view<'a>(&'a self, cx: Option<&'a App>) -> Option<&'a TreeSnapshot> {
        let vm = self.workspace_of(cx);
        vm.tree_view_override.as_ref().or(vm.tree_view.as_ref())
    }

    /// **资产视图镜像**（change asset-service task 4.2; actor 化后继任）。
    /// 生产渲染源 = `DomainHandles::asset_view` 直读 `AssetDomain` 快照口;
    /// 本方法为**测试构建的同形读口**（旧两态签名兼容, 实参无用）。
    #[cfg(test)]
    pub fn asset_view(&self, _cx: Option<&App>) -> Option<AstTreeSnapshot> {
        self.asset.view()
    }

    /// 全量注册命令（change asset-kameo-actor-pilot task 4.3）：意图经
    /// VM actor 命令口入信箱, **GUI 不再直接 submit 服务**。返回 `false`
    /// = 投递即败（fail-fast, VM 信箱满/已停）—— 调用方不记 last_handoff,
    /// 下一拍自愈重试（旧提交失败纪律逐字）。
    pub fn submit_asset_register(&mut self, reg: AssetRegistration) -> Result<(), ()> {
        if self.asset.register(reg) {
            Ok(())
        } else {
            Err(())
        }
    }

    /// ⟳ 显式刷新命令（supersede 在途、重读 filter 源归服务; 失败点名
    /// 回显走效果消息队列, 由 watcher 应用 —— task 4.1/4.2）。
    pub fn submit_asset_refresh(&mut self) -> Result<(), ()> {
        if self.asset.refresh() {
            Ok(())
        } else {
            Err(())
        }
    }

    /// 服务侧资产动作命令（**当前无调用方** —— 两动作均
    /// `ExecutedBy::View`，视图本地执行；`action_sends` 恒 0 的不变量钉
    /// 保持点, 旧 `submit_asset_action` 继任）。
    #[allow(dead_code)]
    pub fn submit_asset_action(
        &mut self,
        node: Option<String>,
        action_id: String,
    ) -> Result<(), ()> {
        if self.asset.action(node, action_id) {
            Ok(())
        } else {
            Err(())
        }
    }

    /// lua 符号搜索命令出口（实时搜索 = 每次输入变化一发；clean-batch
    /// 后走 VM actor 命令信箱，失败静默 — spec: no error is shown）。
    /// 消费方在 `#![cfg(debug_assertions)]` 的 debug 模块 —— release 无调用点。
    #[cfg(debug_assertions)]
    pub fn submit_lua_search(&mut self, cx: Option<&mut App>, query: String) -> bool {
        let _ = cx;
        self.lua.search(query)
    }

    /// lua root 注入命令出口（clean-batch：用户操作一律经 VM actor ask
    /// 服务）——失败点名经 VM 效果消息落红条（spec: naming the operation）；
    /// 受理后索引经推送推进。消费方 debug-only —— release 无调用点。
    #[cfg(debug_assertions)]
    pub fn submit_lua_set_roots(&mut self, cx: Option<&mut App>, roots: Vec<PathBuf>) -> bool {
        let _ = cx;
        self.lua.set_roots(roots)
    }

    /// 书信视图镜像（clean-batch 后读 `MissiveDomain` 快照口；面板渲染源）。
    /// task 5.3 起**仅测试构建**: 生产读口已改走 `DomainHandles`。
    #[cfg(test)]
    pub fn missive_view(&self, cx: Option<&App>) -> Option<MissiveSnapshot> {
        let _ = cx;
        self.missive.view()
    }

    /// 绑定/切换书信服务的工作区（命令出口；域内同值去重 + 自愈重试）。
    ///
    /// 返回 `false` = 投递即败（VM 信箱满 / actor 已停）—— 域内自愈
    /// 重试（旧 submit 失败纪律逐字）。
    pub fn submit_missive_set_workspace(
        &mut self,
        cx: Option<&mut App>,
        workspace_dir: PathBuf,
    ) -> bool {
        let _ = cx;
        self.missive.bind_workspace(workspace_dir)
    }

    /// debug 结构化调用的命令出口（唯一书信写入口；本期只有 debug 消费）。
    ///
    /// 回执经嵌入式通道落 `debug_result`（序号 + 结果）供视图按序号消费
    /// （spec: 服务拒绝可见）。消费方在 `#![cfg(debug_assertions)]` 的
    /// debug 模块 —— release 无调用点。
    #[cfg(debug_assertions)]
    pub fn submit_missive_op(
        &mut self,
        cx: Option<&mut App>,
        op: view_model_layer::types::missive::ops::ParsedRequest,
    ) -> bool {
        let _ = cx;
        self.missive.debug_op(op)
    }

    /// debug 视图消费的最近回执 `(序号, 结果)`。
    /// task 5.3 起**仅测试构建**: 生产读口已改走 `DomainHandles`。
    #[cfg(test)]
    pub fn missive_debug_result(&self, cx: Option<&App>) -> Option<(u64, MissiveOpResult)> {
        let _ = cx;
        self.missive.debug_result()
    }

    /// lua 索引快照镜像（clean-batch 后读 `LuaDomain` 快照口）。
    /// task 5.3 起**仅测试构建**: 生产读口已改走 `DomainHandles`。
    #[cfg(test)]
    pub fn lua_view(&self, cx: Option<&App>) -> Option<IndexSnapshot> {
        let _ = cx;
        self.lua.view()
    }

    /// cpp root 注入命令出口（clean-batch：VM actor ask 服务，失败点名
    /// 经效果消息）。workspace 随命令携带（服务据此读配置）。
    pub fn submit_cpp_set_roots(
        &mut self,
        cx: Option<&mut App>,
        roots: Vec<PathBuf>,
        workspace_dir: Option<PathBuf>,
    ) -> bool {
        let _ = cx;
        self.cpp.set_roots(roots, workspace_dir)
    }

    /// cpp 符号搜索命令出口（实时搜索；失败静默 — spec: no error is shown）。
    pub fn submit_cpp_search(&mut self, cx: Option<&mut App>, query: String) -> bool {
        let _ = cx;
        self.cpp.search(query)
    }

    /// clangd 安装目录配置命令出口（design D6/D10：面板无写路径 —
    /// 校验/落盘全在服务，失败经效果消息点名）。
    pub fn submit_cpp_set_clangd_path(
        &mut self,
        cx: Option<&mut App>,
        workspace_dir: PathBuf,
        clangd_dir: PathBuf,
    ) -> bool {
        let _ = cx;
        self.cpp.set_clangd_path(workspace_dir, clangd_dir)
    }

    /// cpp watch 绑定命令（配置面板开面板时带 ws 补发 — 服务重载配置
    /// 并即推快照，面板预填源；clean-batch 后走 VM actor）。
    pub fn submit_cpp_watch(&mut self, workspace_dir: Option<PathBuf>) -> bool {
        self.cpp.watch(workspace_dir)
    }

    /// cpp 索引快照镜像（clean-batch 后读 `CppDomain` 快照口）。
    #[allow(dead_code)] // 生产读口走 DomainHandles; 此口供测试/宿主缝
    pub fn cpp_view(&self, cx: Option<&App>) -> Option<CppIndexSnapshot> {
        let _ = cx;
        self.cpp.view()
    }

    /// cpp 搜索结果镜像: (回显 query, 命中)——视图按当前输入比对新鲜度。
    #[allow(dead_code)]
    pub fn cpp_hits(&self, cx: Option<&App>) -> Option<(String, Vec<CppSymbolHit>)> {
        let _ = cx;
        self.cpp.hits()
    }

    /// lua 搜索结果镜像: (回显 query, 命中)——视图按当前输入比对新鲜度。
    /// task 5.3 起**仅测试构建**: 生产读口已改走 `DomainHandles`。
    #[cfg(test)]
    pub fn lua_hits(&self, cx: Option<&App>) -> Option<(String, Vec<SymbolHit>)> {
        let _ = cx;
        self.lua.hits()
    }

    /// 测试缝: 注入项目树镜像 (无头测试不经真实 load 时的视图数据源;
    /// 优先于真实镜像, 不被服务首推空快照踩掉)。
    ///
    /// change merge-workspace-domain 3.3: join (`WorkspaceVM::ws_view`)
    /// 读 VM 自己的 `tree_view` —— 注入必须**同源**写入, 否则侧栏 join
    /// 看不见注入值。`tree_view_override` 仍写 (保住 `tree_view()` 读口的
    /// 抗踩语义)。
    #[cfg(test)]
    pub(crate) fn set_tree_view_for_test(&mut self, snap: TreeSnapshot) {
        self.workspace.tree_view_override = Some(snap.clone());
        self.workspace.tree_view = Some(snap);
        // 同源: 注入即重建门比较键 (不经 dispatch, 否则门看不见注入值)。
        self.refresh_gate_keys(None);
    }

    /// 测试缝: 注入会话投影 (同 `set_tree_view_for_test` 的同源理由 —
    /// join 读 `workspace.sessions_view`, 只写 SessionsVM 侧看不见)。
    /// 两副本各自独立 (T2 甲 双订阅的测试面镜像)。
    #[cfg(test)]
    pub(crate) fn set_sessions_view_for_test(
        &mut self,
        view: view_model_layer::types::agent::contract::SessionView,
    ) {
        self.sessions.sessions_view = Some(view.clone());
        self.workspace.sessions_view = Some(view);
        // 同源: 注入即重建门比较键 (方案 1)。
        self.refresh_gate_keys(None);
    }

    /// solution load ask（打开链路；**pull 模式纪律**——回执经泵落
    /// [`Self::take_load_result`] 由调用点轮询拉取，不经 oneshot await：
    /// 确定性测试调度器禁止外线程唤醒，design D8）。
    pub fn submit_solution_load(
        &mut self,
        cx: Option<&mut App>,
        payload: Payload,
    ) -> Result<Corr, view_model_layer::types::RouteError> {
        let corr = self
            .root.listener
            .submit(Route::Service("solution".into()), KIND_LOAD, payload)?;
        self.with_workspace_mut(cx, |vm| vm.pending_loads.insert(corr));
        Ok(corr)
    }

    /// 按 corr 取走一条 load 回执（打开链路轮询）。
    pub fn take_load_result(
        &mut self,
        cx: Option<&mut App>,
        corr: Corr,
    ) -> Option<SolOpResult> {
        self.with_workspace_mut(cx, |vm| {
            let ix = vm.load_results.iter().position(|(c, _)| *c == corr)?;
            Some(vm.load_results.remove(ix).1)
        })
    }

    /// 放弃一条 load（超时收尾：摘台账，迟到回执将被无主丢弃）。
    pub fn abandon_load(&mut self, cx: Option<&mut App>, corr: Corr) {
        self.with_workspace_mut(cx, |vm| {
            vm.pending_loads.remove(&corr);
        });
    }

    /// 取走失败 notice `(action_id, 文案)`（app 消费 → `app.service_layer.bus_health.notice`;
    /// action_id 供表单签行内错误路由 — design D7）。
    #[allow(dead_code)] // task 3.2 app.service_layer.bus_health.notice 接线
    pub fn take_notices(&mut self, cx: Option<&mut App>) -> Vec<(Option<String>, String)> {
        self.with_bus_health_mut(cx, |vm| std::mem::take(&mut vm.queue))
    }

    /// 取走控制成功回执（app 据此切 console tab；失败已入 notice）。
    pub fn take_successes(&mut self, cx: Option<&mut App>) -> Vec<CtrlOp> {
        self.with_sessions_mut(cx, |vm| std::mem::take(&mut vm.successes))
    }

    /// 取走 solution 操作成功回执的 **action_id**（表单签自关消费 —
    /// design D7: 按 id 配对, 不按 label 文案）。
    pub fn take_sol_successes(&mut self, cx: Option<&mut App>) -> Vec<String> {
        self.with_workspace_mut(cx, |vm| std::mem::take(&mut vm.sol_successes))
    }

    /// 当前会话投影镜像（workspace-overview/active 渲染源）。
    #[allow(dead_code)] // task 3.2 workspace-overview/active 接线
    pub fn sessions_view<'a>(&'a self, cx: Option<&'a App>) -> Option<&'a SessionView> {
        self.sessions_of(cx).sessions_view.as_ref()
    }

    // 切换清场已迁 `WorkspaceVM::clear_all_sessions`（change
    // merge-workspace-domain 3.4, B2 直调）—— 判决与发信都在 VM：读它
    // 自持的投影、经注入的 `router` 直发 agent-service。本结构不再持
    // 逐 id `KIND_CLOSE` 循环。

    /// GUI 用户操作的 ask 通道（约定：**一律 ask，不 tell**，D6）。
    /// 返回 executor-agnostic future，gpui executor 可直接 await。
    /// （6.2 验收边界：状态页/按钮 UX 归后续 GUI spec change，本 change 只
    /// 备好 ask 通道并测通；届时用户操作从 UI 调此方法。）
    #[allow(dead_code)] // UI 接入属后续 change — 通道已测通, 非死码
    pub fn ask_core(
        &self,
        seq: u64,
    ) -> impl Future<Output = Result<CorePong, view_model_layer::types::RouteError>> + Send + 'static {
        let env = view_model_layer::types::Envelope::new(
            Route::Instance(self.root.core_id),
            self.root.listener.address().clone(),
            "core.ping",
            Payload::new(CorePing(seq)),
        );
        let fut = self.root.manager.call(env); // 'static,急切分发 (D9)
        async move {
            let payload = fut.await?;
            payload.downcast::<CorePong>().copied().ok_or(
                view_model_layer::types::RouteError::TypeMismatch {
                    expected: "view_model_layer::CorePong",
                },
            )
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use view_model_layer::types::agent::contract::SelectReq;
    use view_model_layer::types::lua::IndexPhase;
    use view_model_layer::types::Address;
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

    /// change merge-workspace-domain 3.2 方案 1: 门比较键在**事件边界**
    /// canonicalize —— raw 保持原样 (渲染/行 id 用), 键才是 canon 后的。
    /// 没有这条钉, "canon 落地" 无从得知 (门测试用假路径, canon 恒为恒等)。
    #[test]
    fn refresh_gate_keys_canonicalizes_raw_paths() {
        use view_model_layer::types::solution::{
            ProjectDesc, ProjectNode, SolutionItem, SolutionNode, TreeSnapshot,
        };

        let dir = temp_scan("gatekey");
        let real_root = dir.join("proj");
        std::fs::create_dir_all(&real_root).unwrap();
        // 同一目录的**非 canonical 拼写** (含 `.` 段) —— 字符串与真值不同。
        let raw_root = dir.join(".").join("proj");

        let mut layer = ServiceLayer::bootstrap(&dir, None).expect("bootstrap");
        layer.workspace.tree_view = Some(TreeSnapshot {
            solutions: std::sync::Arc::from(vec![]),
            hierarchy: std::sync::Arc::from(vec![SolutionNode {
                item: SolutionItem::Simple {
                    path: raw_root.clone(),
                    register_to_asset_manager: false,
                    git_enabled: false,
                },
                projects: std::sync::Arc::from(vec![ProjectNode {
                    desc: ProjectDesc {
                        name: "proj".into(),
                        root: raw_root.clone(),
                        is_git: false,
                    },
                    worktrees: std::sync::Arc::from([]),
                    actions: std::sync::Arc::from([]),
                }]),
                actions: std::sync::Arc::from([]),
            }]),
        });

        layer.refresh_gate_keys(None);

        let vm = layer.workspace_of(None);
        let key_root = &vm.gate_projects[0].2;
        assert_ne!(
            key_root, &raw_root,
            "比较键必须 canonicalize (raw 带 `.` 段, 与真值不同串)"
        );
        assert_eq!(
            key_root,
            &crate::host::canonicalize_or_self(&raw_root),
            "canon 语义与宿主能力一致"
        );
        assert_eq!(
            &vm.tree_view.as_ref().unwrap().hierarchy[0].projects[0].desc.root,
            &raw_root,
            "raw 字段不动 —— 行 id/渲染仍用原串 (断言零改写的前提)"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn bootstrap_loads_core_fake_and_subscribes() {
        let dir = temp_scan("boot");
        let mut layer = ServiceLayer::bootstrap(&dir, None).expect("bootstrap");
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
        let mut layer = ServiceLayer::bootstrap(&dir, None).expect("bootstrap");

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
        let mut layer = ServiceLayer::bootstrap(&dir, None).expect("bootstrap");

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
        let mut layer = ServiceLayer::bootstrap(&dir, None).expect("bootstrap");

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

    /// change add-missive-service task 4.2（clean-batch 改 actor 链路）:
    /// 绑定 + 创建命令 → 服务真落 SQLite → 推送直达 VM 快照口（零泵相位）。
    #[test]
    fn missive_changed_fills_the_mirror() {
        use view_model_layer::types::missive::contract::{Actor, ActorType, CreateReq};
        use view_model_layer::types::missive::ops::ParsedRequest;

        let dir = temp_scan("missives-mirror");
        let mut layer = ServiceLayer::bootstrap(&dir, None).expect("bootstrap");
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
        // 绑定工作区（命令）→ 服务在阻塞池内开库；等开库落地帧
        // （清场 gen+1、开库完成 gen+1）再发写，避免 NoWorkspace 竞态。
        assert!(
            layer.submit_missive_set_workspace(None, dir.clone()),
            "bind 命令受理"
        );
        assert!(
            wait_until(
                || layer
                    .missive_view(None)
                    .is_some_and(|v| v.generation >= 2),
                Duration::from_secs(5)
            ),
            "工作区绑定应落地"
        );
        assert!(
            layer.submit_missive_op(
                None,
                ParsedRequest::Create(CreateReq {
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
            ),
            "create 命令受理"
        );

        assert!(
            wait_until(
                || layer
                    .missive_view(None)
                    .is_some_and(|v| v.missives.iter().any(|t| t.title == "mirror missive")),
                Duration::from_secs(5)
            ),
            "创建落地后镜像应可读, 当前 = {:?}",
            layer.missive_view(None)
        );
        std::fs::remove_dir_all(&dir).ok();
    }

    // ---------- change lua-language-service-bus 2.3/2.4（clean-batch 改 actor 链路） ----------
    // watch 握手时序 / corr 陈旧丢弃 / route_error 静默的钉随整对迁移下移
    // 域 crate（lua vm/service 测试）——旧 envelope 台账退役，此处留真链路。

    /// 端到端: 真服务真注入 → 推送直达 VM 快照口 (InProgress → Idle +
    /// 诊断带内), 成功路径零噪音; 搜索命中落镜像且 query 回显（零泵相位）。
    #[test]
    fn lua_injection_flow_fills_mirror_with_diagnostics() {
        let dir = temp_scan("lua-flow");
        let mut layer = ServiceLayer::bootstrap(&dir, None).expect("bootstrap");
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

        let ws = std::env::temp_dir().join(format!("lua-svc-flow-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&ws);
        std::fs::create_dir_all(&ws).expect("mkdir ws");
        std::fs::write(ws.join("broken.lua"), "local x = (\n").expect("write broken");
        std::fs::write(ws.join("good.lua"), "function mirror_hit_fn()\nend\n").expect("write good");

        assert!(
            layer.submit_lua_set_roots(None, vec![ws.clone()]),
            "注入命令受理"
        );
        assert!(
            wait_until(
                || layer
                    .lua_view(None)
                    .is_some_and(|s| s.status.phase == IndexPhase::Idle),
                Duration::from_secs(30)
            ),
            "镜像推进到 Idle: {:?}",
            layer.lua_view(None)
        );
        let snap = layer.lua_view(None).expect("镜像在场");
        assert!(snap.status.file_count >= 1, "完成态含文件数");
        assert!(snap.status.elapsed_ms.is_some(), "完成态含耗时");
        assert!(!snap.diagnostics.is_empty(), "镜像携带诊断");
        assert!(
            snap.diagnostics[0].file.ends_with("broken.lua"),
            "诊断定位到坏文件: {:?}",
            snap.diagnostics[0]
        );
        assert!(layer.take_notices(None).is_empty(), "成功路径零噪音");

        assert!(layer.submit_lua_search(None, "mirror_hit".into()), "search 命令受理");
        assert!(
            wait_until(|| layer.lua_hits(None).is_some(), Duration::from_secs(5)),
            "搜索命中落镜像"
        );
        let (q, hits) = layer.lua_hits(None).expect("镜像在场");
        assert_eq!(q, "mirror_hit", "query 回显");
        assert!(hits.iter().any(|h| h.name == "mirror_hit_fn"), "命中真实符号: {hits:?}");

        std::fs::remove_dir_all(&ws).ok();
        std::fs::remove_dir_all(&dir).ok();
    }

    /// 注入失败点名: 服务离线 → VM ask 失败 → 效果消息点名 "注入失败"
    /// (spec: failure surfaced naming the operation)。效果由前台 watcher
    /// 取件落红条；无头测试直读域效果队列。
    #[test]
    fn set_roots_unavailable_surfaces_named_notice() {
        let dir = temp_scan("lua-set-err");
        let mut layer = ServiceLayer::bootstrap(&dir, None).expect("bootstrap");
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
        assert!(
            layer.submit_lua_set_roots(None, vec![PathBuf::from("/tmp")]),
            "命令受理（投递面）"
        );
        let deadline = Instant::now() + Duration::from_secs(5);
        let named = loop {
            let effs = layer.lua.take_effects();
            if let Some(view_model_layer::LuaEffect::Notice(text)) = effs.first() {
                break text.clone();
            }
            assert!(Instant::now() < deadline, "失败效果未在窗口内落地");
            std::thread::sleep(Duration::from_millis(5));
        };
        assert!(named.contains("注入失败"), "文案点名操作: {named}");

        std::fs::remove_dir_all(&dir).ok();
    }

    /// change asset-kameo-actor-pilot (task 3.2 端到端半边)：register 命令入
    /// VM actor 信箱 → 自发握手 + ask 服务 → 枚举落地推送 → 版本化快照可读。
    /// **全程不经泵**（wake 替换相位; 断言用等待循环, 无 notify 依赖）。
    #[test]
    fn asset_tree_changed_fills_the_mirror() {
        use view_model_layer::types::asset::contract::{
            AssetRegistration, AssetState, ModuleRegistration, ProjectRegistration,
        };

        let dir = temp_scan("asset-mirror");
        let proj = dir.join("proj");
        std::fs::create_dir_all(&proj).unwrap();
        std::fs::write(proj.join("main.rs"), "fn main() {}").unwrap();

        let mut layer = ServiceLayer::bootstrap(&dir, None).expect("bootstrap");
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

        // (watch 握手已移入 VM actor 首条命令前自发, design D5 —— 无需手工)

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
        layer.submit_asset_register(reg).expect("命令受理 (fail-fast 口)");

        // 枚举落地 → typed 推送直达 VM → 快照可读 (零泵拍)
        assert!(
            wait_until(
                || {
                    matches!(
                        layer.asset_view(None).map(|v| v.state),
                        Some(AssetState::Forest { .. })
                    )
                },
                Duration::from_secs(5)
            ),
            "枚举落地后镜像应可读, 当前 = {:?}",
            layer.asset_view(None).map(|v| v.state)
        );

        let snap = layer.asset_view(None, ).expect("镜像存在");
        match &snap.state {
            AssetState::Forest { nodes } => {
                assert_eq!(nodes.len(), 1, "根节点数 = 注册的项目数");
                assert_eq!(nodes[0].label, "proj");
                assert!(nodes[0].id.ends_with("proj"), "根 = 项目目录");
                let mut found = false;
                fn walk(n: &view_model_layer::types::asset::contract::AssetNode, hit: &mut bool) {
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
        let mut layer = ServiceLayer::bootstrap(&dir, None).expect("bootstrap");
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
        use view_model_layer::types::solution::contract::{
            ACTION_CONFIGURE_REGISTER, ACTION_CREATE, ConfigureReq, CreateReq, LoadReq,
        };

        let dir = temp_scan("sol-mirror");
        let mut layer = ServiceLayer::bootstrap(&dir, None).expect("bootstrap");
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
                    layer.workspace.tree_view.is_some()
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
            .submit_solution_load(None, Payload::new(LoadReq {
                workspace_dir: dir.clone(),
            }))
            .expect("submit load");
        assert!(
            wait_until(
                || {
                    layer.pump();
                    layer.take_load_result(None, load_corr).is_some()
                },
                Duration::from_secs(3)
            ),
            "load 落定 (绑定)"
        );

        // create: 真实项目目录（simple item 的 path 必须存在）
        let proj = dir.join("proj");
        std::fs::create_dir_all(&proj).unwrap();
        layer
            .submit_action(None,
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
                    matches!(layer.workspace.tree_view, Some(ref t) if t.tree().projects.len() == 1)
                },
                Duration::from_secs(3)
            ),
            "create 后树变更通知到达且镜像更新"
        );
        assert_eq!(
            layer.workspace.tree_view.as_ref().unwrap().handoff().projects.len(),
            1,
            "默认双 true: 交树含新 project"
        );

        // configure: 关注册 → handoff 收缩, 全量集保留 (spec: Asset
        // registration flag gates project handoff)
        layer
            .submit_action(None,
                ACTION_CONFIGURE_REGISTER,
                // 目标单源 = node (design D4); 值在 args
                Some(view_model_layer::types::solution::solution_node_id(&proj)),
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
                        layer.workspace.tree_view,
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
        use view_model_layer::types::agent::contract::SessionId;

        let dir = temp_scan("ctrl-notice");
        let mut layer = ServiceLayer::bootstrap(&dir, None).expect("bootstrap");

        // select 未知 id: 服务 available 前 submit 会 fail-fast (重试到可投)
        let mut submitted = false;
        assert!(
            wait_until(
                || {
                    layer.pump();
                    if !submitted {
                        let r = layer.submit_control(None, 
                            Route::Instance(layer.agent_id),
                            CtrlOp::Select,
                            view_model_layer::types::agent::contract::KIND_SELECT,
                            Payload::new(SelectReq(SessionId(999))),
                            "切换会话",
                        );
                        submitted = r.is_ok();
                    }
                    submitted && {
                        layer.pump();
                        !layer.bus_health.queue.is_empty()
                    }
                },
                Duration::from_secs(3)
            ),
            "失败回执必须产生 notice"
        );

        let notices = layer.take_notices(None);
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
        assert!(layer.take_notices(None).is_empty(), "无重复 notice");
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn disable_event_visible_to_gui_pump() {
        let dir = temp_scan("disable");
        let mut layer = ServiceLayer::bootstrap(&dir, None).expect("bootstrap");
        if !wait_until(
            || {
                layer.pump();
                layer.states.get(&layer.core_id) == Some(&ServiceState::Available)
            },
            Duration::from_secs(3),
        ) {
            // 诊断: 启动状态事件未达 — 区分"发布前订阅未就位(事件丢)"vs"慢"
            let trace: Vec<String> = layer
                .root.manager
                .trace_entries()
                .iter()
                .filter(|t| t.kind == KIND_STATE_CHANGE)
                .map(|t| format!("{:?}:{}", t.direction, t.kind))
                .collect();
            let dead: Vec<String> = layer
                .root.manager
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
                .root.manager
                .trace_entries()
                .iter()
                .filter(|t| t.kind == KIND_STATE_CHANGE)
                .map(|t| format!("{:?}:{}", t.direction, t.kind))
                .collect();
            let dead: Vec<String> = layer
                .root.manager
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
        use view_model_layer::types::solution::contract::{GitOpFinished, KIND_GIT_OP_FINISHED};

        let dir = temp_scan("git-finished");
        let mut layer = ServiceLayer::bootstrap(&dir, None).expect("bootstrap");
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
                .root.manager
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
                    !layer.bus_health.queue.is_empty()
                },
                Duration::from_secs(3)
            ),
            "成功事件应出 notice"
        );
        let (action, text) = layer.take_notices(None).pop().expect("notice 在场");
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
                    !layer.bus_health.queue.is_empty()
                },
                Duration::from_secs(3)
            ),
            "带 detail 的成功事件应出 notice"
        );
        let (_, text) = layer.take_notices(None).pop().expect("notice 在场");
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
                    !layer.bus_health.queue.is_empty()
                },
                Duration::from_secs(3)
            ),
            "未知 id 事件应出 notice"
        );
        let (_, text) = layer.take_notices(None).pop().expect("notice 在场");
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
                    !layer.bus_health.queue.is_empty()
                },
                Duration::from_secs(3)
            ),
            "失败事件应出 notice"
        );
        let (action, text) = layer.take_notices(None).pop().expect("notice 在场");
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
                    !layer.bus_health.queue.is_empty()
                },
                Duration::from_secs(3)
            ),
            "重复事件照常出 notice"
        );
        layer.take_notices(None);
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
        let mut layer = ServiceLayer::bootstrap(&dir, None).expect("bootstrap");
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
        layer.take_notices(None);

        let ask = |layer: &mut ServiceLayer, kind: &'static str| -> Corr {
            layer
                .root.listener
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
                Payload::new(view_model_layer::types::RouteError::Timeout),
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
            .workspace.pending_sol_ops
            .insert(corr, ("git.pull".into(), "拉取".into()));
        inject_error(&mut layer, Some(corr));
        assert!(
            wait_until(
                || {
                    layer.pump();
                    !layer.bus_health.queue.is_empty()
                },
                Duration::from_secs(3)
            ),
            "route_error 应出点名 notice"
        );
        let (action, text) = layer.take_notices(None).pop().expect("notice 在场");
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
            layer.workspace.pending_sol_ops.is_empty(),
            "route_error 配对后台账不悬挂 (防泄漏)"
        );

        // 支 2: load 台账 → 回执队列收 Err, 不出 notice (打开链路统一收口)
        let load_corr = layer
            .submit_solution_load(None, Payload::new(CorePing(1)))
            .expect("load ask 应急切成功");
        inject_error(&mut layer, Some(load_corr));
        assert!(
            wait_until(
                || {
                    layer.pump();
                    layer.workspace.load_results.iter().any(|(c, _)| *c == load_corr)
                },
                Duration::from_secs(3)
            ),
            "load 链路 route_error 应进回执队列"
        );
        assert!(layer.take_notices(None).is_empty(), "load 支不出 notice");
        match layer.take_load_result(None, load_corr) {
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
                    !layer.bus_health.queue.is_empty()
                },
                Duration::from_secs(3)
            ),
            "无 corr route_error 应出兜底 notice"
        );
        let (action, text) = layer.take_notices(None).pop().expect("notice 在场");
        assert_eq!(action, None, "无 corr 无路由键");
        assert!(text.starts_with("服务请求失败"), "{text}");

        std::fs::remove_dir_all(&dir).ok();
    }

    // ---------- change cpp-language-service 4.1（clean-batch 改 actor 链路） ----------
    // watch 一次性守卫 / corr 陈旧丢弃的钉随整对迁移下移域 crate；此处留
    // 面板绑定路径 + 配置拒绝点名 + 真桩镜像链路。

    /// 面板绑定路径 (design D10): watch 带 ws → 服务重载配置即推快照
    /// (面板预填源) + 配置拒绝经 VM 效果点名操作。全程不 spawn。
    #[test]
    fn cpp_watch_bind_and_failure_notice() {
        use view_model_layer::types::cpp::ClangdSource;
        let dir = temp_scan("cpp-notice");
        let mut layer = ServiceLayer::bootstrap(&dir, None).expect("bootstrap");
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

        // 面板绑定路径: 先落配置文件, watch 带 ws → 服务重载即推。
        let ws = temp_scan("cpp-bind-ws");
        let cfg_dir = PathBuf::from("/opt/fake-llvm/bin");
        service_config::save(
            &service_config::path(&ws, "clangd"),
            &cfg_dir.to_string_lossy().into_owned(),
        )
        .expect("写配置文件");
        assert!(layer.submit_cpp_watch(Some(ws.clone())), "watch 命令受理");
        assert!(
            wait_until(
                || layer
                    .cpp_view(None)
                    .is_some_and(|s| s.status.configured_dir.as_deref() == Some(cfg_dir.as_path())),
                Duration::from_secs(3)
            ),
            "绑定后快照携带配置目录: {:?}",
            layer.cpp_view(None)
        );
        let snap = layer.cpp_view(None).expect("镜像在场");
        assert_eq!(snap.status.configured_dir, Some(cfg_dir.clone()), "配置目录可见");
        assert_eq!(snap.status.clangd_source, ClangdSource::Unresolved, "未注入前 = 未解析");

        // 配置命令被服务拒绝 (无 workspace) → VM 效果点名操作 + 原因。
        assert!(
            layer.submit_cpp_set_clangd_path(None, PathBuf::new(), PathBuf::from("/nowhere")),
            "命令受理（投递面）"
        );
        let deadline = Instant::now() + Duration::from_secs(5);
        let named = loop {
            let effs = layer.cpp.take_effects();
            if let Some(view_model_layer::CppEffect::Notice(text)) = effs.first() {
                break text.clone();
            }
            assert!(Instant::now() < deadline, "失败效果未在窗口内落地");
            std::thread::sleep(Duration::from_millis(5));
        };
        assert!(named.starts_with("clangd 配置失败"), "点名操作: {named}");
        assert!(named.contains("no workspace"), "带拒绝原因: {named}");

        std::fs::remove_dir_all(&ws).ok();
        std::fs::remove_dir_all(&dir).ok();
    }

    /// (unix, 需桩进程): 镜像落点 — 注入快照落 cpp_view (Idle + 解析来源
    /// + 诊断), 搜索命中 query 回显落 cpp_hits（零泵相位）。
    #[cfg(unix)]
    #[test]
    fn cpp_mirrors_land_via_actor() {
        use view_model_layer::types::cpp::ClangdSource;
        use view_model_layer::types::cpp::IndexPhase as CppPhase;

        let dir = temp_scan("cpp-mirror");
        let mut layer = ServiceLayer::bootstrap(&dir, None).expect("bootstrap");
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
        layer.take_notices(None);

        let tag = format!("w41-{}", std::process::id());
        let stub = view_model_layer::types::cpp::test_support::write_stub_clangd(
            &std::env::temp_dir().join(format!("cpp-stub-{tag}")),
        );
        let ws = temp_scan(&format!("cpp-ws-{tag}"));
        let fx = temp_scan(&format!("cpp-fx-{tag}"));
        std::fs::write(fx.join("a.cpp"), "int a;\n").expect("fixture");

        assert!(
            layer.submit_cpp_set_clangd_path(None, ws.clone(), stub.clone()),
            "配置命令受理"
        );
        assert!(
            layer.submit_cpp_set_roots(None, vec![fx.clone()], Some(ws.clone())),
            "注入命令受理"
        );
        assert!(
            wait_until(
                || layer.cpp_view(None).is_some_and(|s| s.status.phase == CppPhase::Idle),
                Duration::from_secs(30)
            ),
            "镜像推进 Idle: {:?}",
            layer.cpp_view(None)
        );
        let snap = layer.cpp_view(None).expect("镜像在场");
        assert_eq!(snap.status.clangd_source, ClangdSource::Configured, "配置命中落镜像");
        assert!(snap.status.file_count >= 1, "文件数落镜像");
        assert!(snap.status.elapsed_ms.is_some(), "耗时落镜像");
        assert!(
            wait_until(
                || layer.cpp_view(None).is_some_and(|s| !s.diagnostics.is_empty()),
                Duration::from_secs(5)
            ),
            "诊断落镜像: {:?}",
            layer.cpp_view(None)
        );
        assert!(layer.take_notices(None).is_empty(), "成功路径零噪音");

        assert!(layer.submit_cpp_search(None, "stub".into()), "search 命令受理");
        assert!(
            wait_until(|| layer.cpp_hits(None).is_some(), Duration::from_secs(5)),
            "搜索命中落镜像"
        );
        let (q, hits) = layer.cpp_hits(None).expect("镜像在场");
        assert_eq!(q, "stub", "query 回显");
        assert!(hits.iter().any(|h| h.name == "stub_connect"), "命中真实符号: {hits:?}");

        std::fs::remove_dir_all(&ws).ok();
        std::fs::remove_dir_all(&fx).ok();
        std::fs::remove_dir_all(&stub).ok();
        std::fs::remove_dir_all(&dir).ok();
    }

}
