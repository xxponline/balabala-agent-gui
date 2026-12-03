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
    AttachOk, CloseReq, KIND_CLOSE, SessionId, SessionView,
};
use view_model_layer::types::{
    Corr, Envelope, Payload, Route, Service, ServiceCtx,
};
// test-only: 状态快照/路由错误断言。
#[cfg(test)]
use view_model_layer::types::KIND_STATE_CHANGE;
use view_model_layer::types::{InstanceId, ServiceState};
use view_model_layer::types::KIND_ROUTE_ERROR;
// test-only: 契约 marker 断言 / 测试服务 stub (mod tests 经 use super::* 取)。
#[cfg(test)]
use view_model_layer::types::agent::contract::AgentContract;
#[cfg(test)]
use view_model_layer::types::{ContractId, ServiceFuture};
// change solution-service task 2.2: Solution/Project 域服务接入（design D1）。
use view_model_layer::types::solution::contract::{
    ActionInvoke, KIND_ACTION as KIND_SOL_ACTION, KIND_LOAD, OpResult as SolOpResult, TreeSnapshot,
};
// test-only: repo_badge (task 5.1 起生产渲染走注入句柄)。
#[cfg(test)]
use view_model_layer::types::solution::contract::RepoState;
// test-only: 回执错误配对断言 (git 完成用例在函数内自带 use)。
#[cfg(test)]
use view_model_layer::types::solution::contract::OpError as SolOpError;
// change asset-service task 3.4: 右槽资产域服务 (design D1)。
use view_model_layer::types::asset::contract::{
    AssetRegistration, KIND_ACTION as KIND_ASSET_ACTION,
    KIND_REFRESH as KIND_ASSET_REFRESH, KIND_REGISTER as KIND_ASSET_REGISTER,
    RefreshReq as AssetRefreshReq, TreeSnapshot as AstTreeSnapshot,
};
// change lua-language-service-bus task 2.1–2.4: Lua 索引域服务 (design D1/D6/D7)。
// test-only: lua_hits 读口 (task 5.3 起生产走 DomainHandles)。
#[cfg(test)]
use view_model_layer::types::lua::SymbolHit;
// 消费方 (submit_lua_*) 已随 debug-only 宿主一起 cfg(debug_assertions)。
#[cfg(debug_assertions)]
use view_model_layer::types::lua::contract::{
    KIND_LUA_SEARCH, KIND_LUA_SET_ROOTS, SearchReq, SetRootsReq,
};
// test-only: lua_view 读口 (同上)。
#[cfg(test)]
use view_model_layer::types::lua::contract::IndexSnapshot;
// test-only: 搜索陈旧丢弃/watch 握手断言。
#[cfg(test)]
use view_model_layer::types::lua::contract::{KIND_LUA_SEARCH_REPLY, KIND_LUA_WATCH, SearchHits};
// change cpp-language-service task 4.1: C++ 索引域服务接入 (design D7 —
// GUI 侧字段对齐 lua 模板: cpp_id / 镜像 / pending 台账 / watch 握手)。
use view_model_layer::types::cpp::SymbolHit as CppSymbolHit;
use view_model_layer::types::cpp::contract::{
    IndexSnapshot as CppIndexSnapshot, KIND_CPP_SEARCH, KIND_CPP_SET_CLANGD_PATH,
    KIND_CPP_SET_ROOTS, KIND_CPP_WATCH, SearchReq as CppSearchReq, SetClangdPathReq,
    SetRootsReq as CppSetRootsReq, WatchReq as CppWatchReq,
};
// test-only: cpp 搜索陈旧丢弃断言。
#[cfg(test)]
use view_model_layer::types::cpp::contract::{KIND_CPP_SEARCH_REPLY, SearchHits as CppSearchHits};
// change add-missive-service task 4.1/4.2: 书信域服务 (design D1/D2/D5).
use view_model_layer::types::missive::contract::{
    KIND_SET_WORKSPACE as KIND_MISSIVE_SET_WORKSPACE, SetWorkspaceReq as MissiveSetWorkspaceReq,
};
// test-only: missive_view / missive_debug_result 读口 (同上)。
#[cfg(test)]
use view_model_layer::types::missive::contract::{MissiveSnapshot, OpResult as MissiveOpResult};
// change introduce-view-model-layer task 1.1/1.2: transport 骨架、core.fake
// 契约类型与 CtrlOp (控制台账值类型) 迁 view-model-layer (模型区, 零 gpui)。
use view_model_layer::{
    AssetVM, BusHealthVM, CorePing, CorePong, CppVM, InboundBatch, LuaVM, MissiveVM, RouteErr,
    SessionsVM,
    SinkRef, SolutionVM, ThemePrefVM, ViewModelRoot, WorkspaceVM, push_notice,
};
use gpui_kit::App;
#[cfg(not(test))]
use gpui_kit::{AppContext, Entity};
// test-only: 测试配置服务的回执类型 (mod tests 经 use super::* 取)。
#[cfg(test)]
use view_model_layer::ConfigOpResult;
// 旧 API 面保留: `crate::service_layer::CtrlOp` 路径不变 (app.rs 等现读点)。
pub use view_model_layer::CtrlOp;
use std::future::Future;
use std::path::{Path, PathBuf};

// task 1.2/1.3 已迁 `view_model_layer` 的项：`CtrlOp`（上方 pub use）、
// `ConfigOpResult` / `push_notice`（顶部 use 引入，本文件 submit_* 与
// 测试仍用）；`failed_of` 随控制回执臂迁走，本文件不再需要。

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
/// 含 task 1.0 的 `close_all_sessions`）。
///
/// **壳内一律用 `self.root.…` 直路径**：Deref 是整体借用，pump 的
/// drain 循环（借 `listener`）与循环体（借 `notices`/台账）若都走
/// Deref 会互相冲突——借用必须走不相交的字段投影。
pub struct ServiceLayer {
    /// 模型区根（transport + 六服务域 + GUI 域）。
    pub root: ViewModelRoot,
    /// 测试观测面：`asset.register` 发送次数 —— 用于钉死
    /// 「交树投影未变 ⇒ 零注册」的 O(1) 守卫（spec: Data-change
    /// notification is O(1) … no per-node traversal）。
    /// （cfg(test) 观测面留壳：域方法迁新 crate 后再随 1.3/4.x 归位，
    /// 下游 crate 的 cfg(test) 看不见主 crate 的测试构建。）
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
    /// 测试注入覆盖 (优先于真实镜像 — 无头测试不经真实 load 时的视图
    /// 数据源; 服务首推空快照不得踩掉注入值)。
    #[cfg(test)]
    tree_view_override: Option<TreeSnapshot>,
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
    #[cfg(not(test))]
    pub solution: Entity<SolutionVM>,
    #[cfg(test)]
    pub solution: SolutionVM,
    #[cfg(not(test))]
    pub asset: Entity<AssetVM>,
    #[cfg(test)]
    pub asset: AssetVM,
    #[cfg(not(test))]
    pub lua: Entity<LuaVM>,
    #[cfg(test)]
    pub lua: LuaVM,
    #[cfg(not(test))]
    pub cpp: Entity<CppVM>,
    #[cfg(test)]
    pub cpp: CppVM,
    #[cfg(not(test))]
    pub missive: Entity<MissiveVM>,
    #[cfg(test)]
    pub missive: MissiveVM,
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
    // ---- 域访问助手（design D29）：**两态同签名** ----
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

    /// `solution` 域读口（共享借用）。
    pub fn solution_of<'a>(&'a self, cx: Option<&'a App>) -> &'a SolutionVM {
        #[cfg(not(test))]
        {
            self.solution.read(cx.expect("生产侧读 solution 域必须带 cx"))
        }
        #[cfg(test)]
        {
            let _ = cx;
            &self.solution
        }
    }

    /// `solution` 域写口（独占借用；生产走 `Entity::update` = 落地 + 本域
    /// notify，测试直接给 `&mut` 纯值）。
    pub fn with_solution_mut<R>(
        &mut self,
        cx: Option<&mut App>,
        f: impl FnOnce(&mut SolutionVM) -> R,
    ) -> R {
        #[cfg(not(test))]
        {
            // R4「域状态翻转 SHALL 唤醒本域全部订阅者」—— 显式 notify
            // (gpui 合并同实体同拍的重复 notify: 一拍一域只醒一次)。
            self.solution
                .update(cx.expect("生产侧写 solution 域必须带 cx"), |vm, cx| {
                    let out = f(vm);
                    cx.notify();
                    out
                })
        }
        #[cfg(test)]
        {
            let _ = cx;
            f(&mut self.solution)
        }
    }

    /// `asset` 域读口（共享借用）。
    pub fn asset_of<'a>(&'a self, cx: Option<&'a App>) -> &'a AssetVM {
        #[cfg(not(test))]
        {
            self.asset.read(cx.expect("生产侧读 asset 域必须带 cx"))
        }
        #[cfg(test)]
        {
            let _ = cx;
            &self.asset
        }
    }

    /// `asset` 域写口（独占借用；生产走 `Entity::update` = 落地 + 本域
    /// notify，测试直接给 `&mut` 纯值）。
    pub fn with_asset_mut<R>(
        &mut self,
        cx: Option<&mut App>,
        f: impl FnOnce(&mut AssetVM) -> R,
    ) -> R {
        #[cfg(not(test))]
        {
            // R4「域状态翻转 SHALL 唤醒本域全部订阅者」—— 显式 notify
            // (gpui 合并同实体同拍的重复 notify: 一拍一域只醒一次)。
            self.asset
                .update(cx.expect("生产侧写 asset 域必须带 cx"), |vm, cx| {
                    let out = f(vm);
                    cx.notify();
                    out
                })
        }
        #[cfg(test)]
        {
            let _ = cx;
            f(&mut self.asset)
        }
    }

    /// `lua` 域读口（共享借用）。
    /// task 5.3 起**仅测试构建**: 生产读口已改走 `DomainHandles`。
    #[cfg(test)]
    pub fn lua_of<'a>(&'a self, cx: Option<&'a App>) -> &'a LuaVM {
        #[cfg(not(test))]
        {
            self.lua.read(cx.expect("生产侧读 lua 域必须带 cx"))
        }
        #[cfg(test)]
        {
            let _ = cx;
            &self.lua
        }
    }

    /// `lua` 域写口（独占借用；生产走 `Entity::update` = 落地 + 本域
    /// notify，测试直接给 `&mut` 纯值）。
    pub fn with_lua_mut<R>(
        &mut self,
        cx: Option<&mut App>,
        f: impl FnOnce(&mut LuaVM) -> R,
    ) -> R {
        #[cfg(not(test))]
        {
            // R4「域状态翻转 SHALL 唤醒本域全部订阅者」—— 显式 notify
            // (gpui 合并同实体同拍的重复 notify: 一拍一域只醒一次)。
            self.lua
                .update(cx.expect("生产侧写 lua 域必须带 cx"), |vm, cx| {
                    let out = f(vm);
                    cx.notify();
                    out
                })
        }
        #[cfg(test)]
        {
            let _ = cx;
            f(&mut self.lua)
        }
    }

    /// `cpp` 域读口（共享借用）。
    pub fn cpp_of<'a>(&'a self, cx: Option<&'a App>) -> &'a CppVM {
        #[cfg(not(test))]
        {
            self.cpp.read(cx.expect("生产侧读 cpp 域必须带 cx"))
        }
        #[cfg(test)]
        {
            let _ = cx;
            &self.cpp
        }
    }

    /// `cpp` 域写口（独占借用；生产走 `Entity::update` = 落地 + 本域
    /// notify，测试直接给 `&mut` 纯值）。
    pub fn with_cpp_mut<R>(
        &mut self,
        cx: Option<&mut App>,
        f: impl FnOnce(&mut CppVM) -> R,
    ) -> R {
        #[cfg(not(test))]
        {
            // R4「域状态翻转 SHALL 唤醒本域全部订阅者」—— 显式 notify
            // (gpui 合并同实体同拍的重复 notify: 一拍一域只醒一次)。
            self.cpp
                .update(cx.expect("生产侧写 cpp 域必须带 cx"), |vm, cx| {
                    let out = f(vm);
                    cx.notify();
                    out
                })
        }
        #[cfg(test)]
        {
            let _ = cx;
            f(&mut self.cpp)
        }
    }

    /// `missive` 域读口（共享借用）。
    pub fn missive_of<'a>(&'a self, cx: Option<&'a App>) -> &'a MissiveVM {
        #[cfg(not(test))]
        {
            self.missive.read(cx.expect("生产侧读 missive 域必须带 cx"))
        }
        #[cfg(test)]
        {
            let _ = cx;
            &self.missive
        }
    }

    /// `missive` 域写口（独占借用；生产走 `Entity::update` = 落地 + 本域
    /// notify，测试直接给 `&mut` 纯值）。
    pub fn with_missive_mut<R>(
        &mut self,
        cx: Option<&mut App>,
        f: impl FnOnce(&mut MissiveVM) -> R,
    ) -> R {
        #[cfg(not(test))]
        {
            // R4「域状态翻转 SHALL 唤醒本域全部订阅者」—— 显式 notify
            // (gpui 合并同实体同拍的重复 notify: 一拍一域只醒一次)。
            self.missive
                .update(cx.expect("生产侧写 missive 域必须带 cx"), |vm, cx| {
                    let out = f(vm);
                    cx.notify();
                    out
                })
        }
        #[cfg(test)]
        {
            let _ = cx;
            f(&mut self.missive)
        }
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
        Ok(ServiceLayer {
            root: ViewModelRoot::bootstrap(scan_dir, factory)?,
            #[cfg(not(test))]
            sessions: cx.new(|_| SessionsVM::default()),
            #[cfg(test)]
            sessions: SessionsVM::default(),
            #[cfg(not(test))]
            solution: cx.new(|_| SolutionVM::default()),
            #[cfg(test)]
            solution: SolutionVM::default(),
            #[cfg(not(test))]
            asset: cx.new(|_| AssetVM::default()),
            #[cfg(test)]
            asset: AssetVM::default(),
            #[cfg(not(test))]
            lua: cx.new(|_| LuaVM::default()),
            #[cfg(test)]
            lua: LuaVM::default(),
            #[cfg(not(test))]
            cpp: cx.new(|_| CppVM::default()),
            #[cfg(test)]
            cpp: CppVM::default(),
            #[cfg(not(test))]
            missive: cx.new(|_| MissiveVM::default()),
            #[cfg(not(test))]
            theme_pref: cx.new(|_| ThemePrefVM::default()),
            #[cfg(test)]
            theme_pref: ThemePrefVM::default(),
            #[cfg(not(test))]
            workspace: cx.new(|_| WorkspaceVM::default()),
            #[cfg(test)]
            workspace: WorkspaceVM::default(),
            #[cfg(not(test))]
            bus_health: cx.new(|_| BusHealthVM::default()),
            #[cfg(test)]
            bus_health: BusHealthVM::default(),
            #[cfg(test)]
            missive: MissiveVM::default(),
            #[cfg(test)]
            asset_register_sends: 0,
            #[cfg(test)]
            asset_refresh_sends: 0,
            #[cfg(test)]
            asset_action_sends: 0,
            #[cfg(test)]
            sol_action_sends: 0,
            #[cfg(test)]
            tree_view_override: None,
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
        let mut notices: Vec<(Option<String>, String)> = batch.notices.clone();
        for env in &batch.sessions {
            self.with_sessions_mut(cx.as_deref_mut(), |vm| vm.on_event(env, &mut notices));
        }
        for env in &batch.solution {
            self.with_solution_mut(cx.as_deref_mut(), |vm| vm.on_event(env, &mut notices));
        }
        for env in &batch.asset {
            self.with_asset_mut(cx.as_deref_mut(), |vm| vm.on_event(env, &mut notices));
        }
        for env in &batch.lua {
            self.with_lua_mut(cx.as_deref_mut(), |vm| vm.on_event(env, &mut notices));
        }
        for env in &batch.cpp {
            self.with_cpp_mut(cx.as_deref_mut(), |vm| vm.on_event(env, &mut notices));
        }
        for env in &batch.missive {
            self.with_missive_mut(cx.as_deref_mut(), |vm| vm.on_event(env, &mut notices));
        }
        for env in batch.transport.iter().filter(|e| e.kind == KIND_ROUTE_ERROR) {
            let msg = env
                .downcast::<view_model_layer::types::RouteError>()
                .map(|e| e.to_string())
                .unwrap_or_else(|_| "route error".to_string());
            let corr = env.corr;
            let mut claim = RouteErr::Unclaimed;
            if let RouteErr::Unclaimed = claim {
                claim = self.with_missive_mut(cx.as_deref_mut(), |vm| vm.note_route_error(corr, &msg));
            }
            if let RouteErr::Unclaimed = claim {
                claim = self.with_sessions_mut(cx.as_deref_mut(), |vm| vm.note_route_error(corr, &msg));
            }
            if let RouteErr::Unclaimed = claim {
                claim = self.with_solution_mut(cx.as_deref_mut(), |vm| vm.note_route_error(corr, &msg));
            }
            if let RouteErr::Unclaimed = claim {
                claim = self.root.config.note_route_error(corr, &msg);
            }
            if let RouteErr::Unclaimed = claim {
                claim = self.with_lua_mut(cx.as_deref_mut(), |vm| vm.note_route_error(corr, &msg));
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
        cx: Option<&mut App>,
        route: Route,
        kind: &'static str,
        payload: Payload,
        label: &'static str,
    ) -> Result<Corr, view_model_layer::types::RouteError> {
        match self.root.listener.submit(route, kind, payload) {
            Ok(corr) => {
                self.root.config.pending_config.insert(corr, label);
                Ok(corr)
            }
            Err(e) => {
                self.with_bus_health_mut(cx, |vm| {
                    push_notice(&mut vm.queue, None, format!("{label}失败: {e}"));
                });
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
        self.with_solution_mut(cx, |vm| {
            vm.pending_sol_ops
                .insert(corr, (action_id.to_string(), label.to_string()));
        });
        Ok(corr)
    }

    /// 当前项目树镜像（视图/交树渲染源；`tree_changed` 快照 + 操作回执）。
    #[allow(dead_code)] // 视图读取在 5.x 接线
    pub fn tree_view<'a>(&'a self, cx: Option<&'a App>) -> Option<&'a TreeSnapshot> {
        #[cfg(test)]
        if let Some(snap) = self.tree_view_override.as_ref() {
            return Some(snap);
        }
        self.solution_of(cx).tree_view.as_ref()
    }

    /// 某仓的行徽标状态（None = 未观测 → 视图渲染未知灰）。
    /// task 5.1 起**仅测试构建**：生产渲染走注入的 `SolutionVM` 句柄
    /// （`OverviewHandles::repo_badge`），不再经本门面现读。
    #[cfg(test)]
    pub fn repo_badge(&self, cx: Option<&App>, path: &str) -> Option<RepoState> {
        self.solution_of(cx)
            .repo_status
            .get(&view_model_layer::types::solution::contract::badge_key(path))
            .copied()
    }

    /// **资产视图镜像**（change asset-service task 4.2）——
    /// `AssetOverview` 的唯一渲染源（服务发布, 本层只收不造）。
    #[allow(dead_code)] // 任务 4.4 面板改读镜像后消费
    pub fn asset_view<'a>(&'a self, cx: Option<&'a App>) -> Option<&'a AstTreeSnapshot> {
        self.asset_of(cx).asset_view.as_ref()
    }

    /// 全量注册 ask（change asset-service 4.3）—— 取代对 `AssetManager`
    /// 的直调。**提交失败（服务尚未 Available）返回 Err 且不记状态**，
    /// 调用方下次 pump 重试（`sync_asset_registration` 的 `last_handoff`
    /// 守卫按"成功才记"实现 ⇒ 天然自愈）。
    pub fn submit_asset_register(
        &mut self,
        reg: AssetRegistration,
    ) -> Result<Corr, view_model_layer::types::RouteError> {
        #[cfg(test)]
        {
            self.asset_register_sends += 1;
        }
        self.root.listener.submit(
            Route::Service("asset".into()),
            KIND_ASSET_REGISTER,
            Payload::new(reg),
        )
    }

    /// 显式刷新 ask（⟳；supersede 在途、重读 filter 源）。
    pub fn submit_asset_refresh(&mut self) -> Result<Corr, view_model_layer::types::RouteError> {
        #[cfg(test)]
        {
            self.asset_refresh_sends += 1;
        }
        self.root.listener.submit(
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
    ) -> Result<Corr, view_model_layer::types::RouteError> {
        #[cfg(test)]
        {
            self.asset_action_sends += 1;
        }
        self.root.listener.submit(
            Route::Service("asset".into()),
            KIND_ASSET_ACTION,
            Payload::new(view_model_layer::types::asset::contract::ActionInvoke { node, action_id }),
        )
    }

    /// lua 符号搜索 ask（实时搜索 = 每次输入变化一发；task 2.4）。**新
    /// submit 覆盖清理旧 corr** — 旧回执/旧失败按陈旧处理（静默）。
    /// 消费方在 `#![cfg(debug_assertions)]` 的 debug 模块 —— release 无调用点。
    #[cfg(debug_assertions)]
    pub fn submit_lua_search(
        &mut self,
        cx: Option<&mut App>,
        query: String,
    ) -> Result<Corr, view_model_layer::types::RouteError> {
        let mut cx = cx;
        self.with_lua_mut(cx.as_deref_mut(), |vm| vm.pending_search.clear());
        let corr = self.root.listener.submit(
            Route::Service("lua".into()),
            KIND_LUA_SEARCH,
            Payload::new(SearchReq {
                query: query.clone(),
            }),
        )?;
        self.with_lua_mut(cx.as_deref_mut(), |vm| {
            vm.pending_search.insert(corr, query);
        });
        Ok(corr)
    }

    /// lua root 注入 ask（task 2.4；design D7）：用户操作一律 ask
    /// （spec: GUI user operations report failures）——同步 fail-fast 与
    /// 回执失败都点名进 notice；受理后索引经推送推进。
    /// 消费方在 `#![cfg(debug_assertions)]` 的 debug 模块 —— release 无调用点。
    #[cfg(debug_assertions)]
    pub fn submit_lua_set_roots(
        &mut self,
        cx: Option<&mut App>,
        roots: Vec<PathBuf>,
    ) -> Result<Corr, view_model_layer::types::RouteError> {
        let mut cx = cx;
        match self.root.listener.submit(
            Route::Service("lua".into()),
            KIND_LUA_SET_ROOTS,
            Payload::new(SetRootsReq { roots }),
        ) {
            Ok(corr) => {
                self.with_sessions_mut(cx.as_deref_mut(), |vm| {
                    vm.pending_ops.insert(corr, (CtrlOp::LuaSetRoots, "注入"));
                });
                Ok(corr)
            }
            Err(e) => {
                // 同步失败 (loading/未装载/离线): 立即点名 — spec scenario
                // "Injection while the service is unavailable"。
                self.with_bus_health_mut(cx.as_deref_mut(), |vm| {
                    push_notice(&mut vm.queue, None, format!("注入失败: {e}"));
                });
                Err(e)
            }
        }
    }

    /// 书信视图镜像（`missive.changed` 落点；`MissivesPanel` 渲染源）。
    /// task 5.3 起**仅测试构建**: 生产读口已改走 `DomainHandles`。
    #[cfg(test)]
    pub fn missive_view<'a>(&'a self, cx: Option<&'a App>) -> Option<&'a MissiveSnapshot> {
        self.missive_of(cx).missive_view.as_ref()
    }

    /// 绑定/切换书信服务的工作区（tell）。
    ///
    /// **成功才记** —— 服务尚未 Available 时 tell 会被 fail-fast 拒，
    /// 调用方（pump 周期）下次自愈重试（asset 注册同款纪律）。
    pub fn submit_missive_set_workspace(
        &mut self,
        cx: Option<&mut App>,
        workspace_dir: PathBuf,
    ) -> Result<(), view_model_layer::types::RouteError> {
        if self.missive_of(cx.as_deref()).missive_workspace.as_deref()
            == Some(workspace_dir.as_path())
        {
            return Ok(());
        }
        let env = Envelope::new(
            Route::Service("missive".into()),
            self.root.listener.address().clone(),
            KIND_MISSIVE_SET_WORKSPACE,
            Payload::new(MissiveSetWorkspaceReq {
                workspace_dir: workspace_dir.clone(),
            }),
        );
        self.root.manager.tell(env)?;
        self.with_missive_mut(cx, |vm| vm.missive_workspace = Some(workspace_dir));
        Ok(())
    }

    /// debug 结构化调用的 ask 通道（唯一书信写入口；本期只有 debug 消费）。
    ///
    /// 在途 corr 入账 `pending_missive_debug` —— 回执 / 路由失败都落
    /// `missive_debug_result` 供视图按序号消费（spec: 服务拒绝可见）。
    /// 消费方在 `#![cfg(debug_assertions)]` 的 debug 模块 —— release 无调用点。
    #[cfg(debug_assertions)]
    pub fn submit_missive_op(
        &mut self,
        cx: Option<&mut App>,
        kind: &'static str,
        payload: Payload,
    ) -> Result<Corr, view_model_layer::types::RouteError> {
        let corr = self
            .root.listener
            .submit(Route::Service("missive".into()), kind, payload)?;
        self.with_missive_mut(cx, |vm| vm.pending_missive_debug = Some(corr));
        Ok(corr)
    }

    /// debug 视图消费的最近回执 `(序号, 结果)`。
    /// task 5.3 起**仅测试构建**: 生产读口已改走 `DomainHandles`。
    #[cfg(test)]
    pub fn missive_debug_result<'a>(&'a self, cx: Option<&'a App>) -> Option<(u64, MissiveOpResult)> {
        self.missive_of(cx).missive_debug_result.clone()
    }

    /// lua 索引快照镜像（`lua.index_changed` 落点；`AppLuaHost` 读取源）。
    /// task 5.3 起**仅测试构建**: 生产读口已改走 `DomainHandles`。
    #[cfg(test)]
    pub fn lua_view<'a>(&'a self, cx: Option<&'a App>) -> Option<&'a IndexSnapshot> {
        self.lua_of(cx).lua_view.as_ref()
    }

    /// cpp root 注入 ask（change cpp-language-service 4.1；design D7/D10）：
    /// workspace 随 ask 携带（服务据此读 `.balabala.clangd.json`）。同步
    /// fail-fast 与回执失败都点名进 notice（lua 同款纪律）。
    #[allow(dead_code)] // 生产首个消费方: 4.2 AppCppHost (release 构建 4.2 前仅测试用)
    pub fn submit_cpp_set_roots(
        &mut self,
        cx: Option<&mut App>,
        roots: Vec<PathBuf>,
        workspace_dir: Option<PathBuf>,
    ) -> Result<Corr, view_model_layer::types::RouteError> {
        let mut cx = cx;
        match self.root.listener.submit(
            Route::Service("cpp".into()),
            KIND_CPP_SET_ROOTS,
            Payload::new(CppSetRootsReq {
                roots,
                workspace_dir,
            }),
        ) {
            Ok(corr) => {
                self.with_sessions_mut(cx.as_deref_mut(), |vm| {
                    vm.pending_ops
                        .insert(corr, (CtrlOp::CppSetRoots, "C++ 注入"));
                });
                Ok(corr)
            }
            Err(e) => {
                self.with_bus_health_mut(cx.as_deref_mut(), |vm| {
                    push_notice(&mut vm.queue, None, format!("C++ 注入失败: {e}"));
                });
                Err(e)
            }
        }
    }

    /// cpp 符号搜索 ask（4.1；实时搜索 = 每次输入变化一发）。**新 submit
    /// 只清本域台账** — cpp 与 lua 分账, 两会话互不清除对方在途 corr。
    #[allow(dead_code)] // 生产首个消费方: 4.2 AppCppHost
    pub fn submit_cpp_search(
        &mut self,
        cx: Option<&mut App>,
        query: String,
    ) -> Result<Corr, view_model_layer::types::RouteError> {
        let mut cx = cx;
        self.with_cpp_mut(cx.as_deref_mut(), |vm| vm.pending_cpp_search.clear());
        let corr = self.root.listener.submit(
            Route::Service("cpp".into()),
            KIND_CPP_SEARCH,
            Payload::new(CppSearchReq {
                query: query.clone(),
            }),
        )?;
        self.with_cpp_mut(cx.as_deref_mut(), |vm| {
            vm.pending_cpp_search.insert(corr, query);
        });
        Ok(corr)
    }

    /// clangd 安装目录配置 ask（4.1；design D6/D10）：面板无写路径 —
    /// 校验/落盘全在服务，`Err` → notice 点名操作。
    #[allow(dead_code)] // 生产首个消费方: 5.1 AppClangdHost
    pub fn submit_cpp_set_clangd_path(
        &mut self,
        cx: Option<&mut App>,
        workspace_dir: PathBuf,
        clangd_dir: PathBuf,
    ) -> Result<Corr, view_model_layer::types::RouteError> {
        let mut cx = cx;
        match self.root.listener.submit(
            Route::Service("cpp".into()),
            KIND_CPP_SET_CLANGD_PATH,
            Payload::new(SetClangdPathReq {
                workspace_dir,
                clangd_dir,
            }),
        ) {
            Ok(corr) => {
                self.with_sessions_mut(cx.as_deref_mut(), |vm| {
                    vm.pending_ops
                        .insert(corr, (CtrlOp::CppSetClangdPath, "clangd 配置"));
                });
                Ok(corr)
            }
            Err(e) => {
                self.with_bus_health_mut(cx.as_deref_mut(), |vm| {
                    push_notice(&mut vm.queue, None, format!("clangd 配置失败: {e}"));
                });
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
    ) -> Result<(), view_model_layer::types::RouteError> {
        let env = Envelope::new(
            Route::Instance(self.root.cpp_id),
            self.root.listener.address().clone(),
            KIND_CPP_WATCH,
            Payload::new(CppWatchReq { workspace_dir }),
        );
        self.root.manager.tell(env)
    }

    /// cpp 索引快照镜像（`cpp.index_changed` 落点；CppIndexView 与
    /// clangd 配置面板读取源）。
    #[allow(dead_code)] // 生产首个消费方: 4.2/5.1 宿主实现
    pub fn cpp_view<'a>(&'a self, cx: Option<&'a App>) -> Option<&'a CppIndexSnapshot> {
        self.cpp_of(cx).cpp_view.as_ref()
    }

    /// cpp 搜索结果镜像: (回显 query, 命中)——视图按当前输入比对新鲜度。
    #[allow(dead_code)] // 生产首个消费方: 4.2 AppCppHost
    pub fn cpp_hits<'a>(&'a self, cx: Option<&'a App>) -> Option<&'a (String, Vec<CppSymbolHit>)> {
        self.cpp_of(cx).cpp_hits.as_ref()
    }

    /// lua 搜索结果镜像: (回显 query, 命中)——视图按当前输入比对新鲜度。
    /// task 5.3 起**仅测试构建**: 生产读口已改走 `DomainHandles`。
    #[cfg(test)]
    pub fn lua_hits<'a>(&'a self, cx: Option<&'a App>) -> Option<&'a (String, Vec<SymbolHit>)> {
        self.lua_of(cx).lua_hits.as_ref()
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
        cx: Option<&mut App>,
        payload: Payload,
    ) -> Result<Corr, view_model_layer::types::RouteError> {
        let corr = self
            .root.listener
            .submit(Route::Service("solution".into()), KIND_LOAD, payload)?;
        self.with_solution_mut(cx, |vm| vm.pending_loads.insert(corr));
        Ok(corr)
    }

    /// 按 corr 取走一条 load 回执（打开链路轮询）。
    pub fn take_load_result(
        &mut self,
        cx: Option<&mut App>,
        corr: Corr,
    ) -> Option<SolOpResult> {
        self.with_solution_mut(cx, |vm| {
            let ix = vm.load_results.iter().position(|(c, _)| *c == corr)?;
            Some(vm.load_results.remove(ix).1)
        })
    }

    /// 放弃一条 load（超时收尾：摘台账，迟到回执将被无主丢弃）。
    pub fn abandon_load(&mut self, cx: Option<&mut App>, corr: Corr) {
        self.with_solution_mut(cx, |vm| {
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
        self.with_solution_mut(cx, |vm| std::mem::take(&mut vm.sol_successes))
    }

    /// 当前会话投影镜像（solution-overview/active 渲染源）。
    #[allow(dead_code)] // task 3.2 solution-overview/active 接线
    pub fn sessions_view<'a>(&'a self, cx: Option<&'a App>) -> Option<&'a SessionView> {
        self.sessions_of(cx).sessions_view.as_ref()
    }

    /// 切换清场: 关停投影内全部会话（change task 1.0, design D24）。
    ///
    /// fire-and-forget（D6 静默）: 不入 pending 台账、失败不红条 —
    /// spec `confirmation … discarded`。id 清单读投影而非本地拷贝
    /// （solution-overview 2.1: 投影为活数据）。原为 `app.rs` 内联的
    /// 裸 `manager.tell` — 按 spec "Bus access is exclusive to the
    /// view-model layer"（裸取 transport 成员与 submit_* 同罪）收敛
    /// 为门面单点。
    pub fn close_all_sessions(&mut self, cx: Option<&mut App>) {
        let stale: Vec<SessionId> = self
            .sessions_of(cx.as_deref())
            .sessions_view
            .as_ref()
            .map(|v| v.sessions.iter().map(|s| s.id).collect())
            .unwrap_or_default();
        for sid in stale {
            let _ = self.root.manager.tell(Envelope::new(
                Route::Service("agent".into()),
                self.root.listener.address().clone(),
                KIND_CLOSE,
                Payload::new(CloseReq(sid)),
            ));
        }
    }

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

    /// change add-missive-service task 4.2: `missive.changed` 收包 → 镜像可读
    /// （**端到端**：真实服务真落 SQLite、经 watch 推达）。
    #[test]
    fn missive_changed_fills_the_mirror() {
        use view_model_layer::types::missive::contract::{Actor, ActorType, CreateReq, KIND_CREATE};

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
        // 绑定工作区（tell）→ 服务在阻塞池内开库（给足落地时间）。
        layer
            .submit_missive_set_workspace(None, dir.clone())
            .expect("bind workspace");
        let _ = wait_until(
            || {
                layer.pump();
                false
            },
            Duration::from_millis(300),
        );
        layer
            .root.listener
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
                        .missive_view(None, )
                        .is_some_and(|v| v.missives.iter().any(|t| t.title == "mirror missive"))
                },
                Duration::from_secs(5)
            ),
            "创建落地后镜像应可读, 当前 = {:?}",
            layer.missive_view(None, )
        );
        std::fs::remove_dir_all(&dir).ok();
    }

    /// change lua-language-service-bus task 2.2: lua watch 握手时序——
    /// Available 前不发、Available 后恰好一次（`lua_watch_sent` 守卫）。
    #[test]
    fn lua_watch_handshake_sent_once_on_available() {
        let dir = temp_scan("lua-watch");
        let mut layer = ServiceLayer::bootstrap(&dir, None).expect("bootstrap");
        let count = |layer: &ServiceLayer| {
            layer
                .root.manager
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
    ) -> Result<(), view_model_layer::types::RouteError> {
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

        // 带语法错误 + 可搜符号的 fixture。
        let ws = std::env::temp_dir().join(format!("lua-svc-flow-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&ws);
        std::fs::create_dir_all(&ws).expect("mkdir ws");
        std::fs::write(ws.join("broken.lua"), "local x = (\n").expect("write broken");
        std::fs::write(ws.join("good.lua"), "function mirror_hit_fn()\nend\n").expect("write good");

        layer
            .submit_lua_set_roots(None, vec![ws.clone()])
            .expect("注入 ask 已受理");
        assert!(
            wait_until(
                || {
                    layer.pump();
                    layer
                        .lua.lua_view
                        .as_ref()
                        .is_some_and(|s| s.status.phase == IndexPhase::Idle)
                },
                Duration::from_secs(30)
            ),
            "镜像推进到 Idle: {:?}",
            layer.lua.lua_view
        );
        let snap = layer.lua.lua_view.as_ref().expect("镜像在场");
        assert!(snap.status.file_count >= 1, "完成态含文件数");
        assert!(snap.status.elapsed_ms.is_some(), "完成态含耗时");
        assert!(!snap.diagnostics.is_empty(), "镜像携带诊断");
        assert!(
            snap.diagnostics[0].file.ends_with("broken.lua"),
            "诊断定位到坏文件: {:?}",
            snap.diagnostics[0]
        );
        assert!(layer.take_notices(None).is_empty(), "成功路径零噪音");

        // 搜索回执落镜像 (query 回显 + 命中)。
        layer
            .submit_lua_search(None, "mirror_hit".into())
            .expect("search ask");
        assert!(
            wait_until(
                || {
                    layer.pump();
                    layer.lua.lua_hits.is_some()
                },
                Duration::from_secs(5)
            ),
            "搜索回执落镜像"
        );
        let (q, hits) = layer.lua.lua_hits.as_ref().expect("镜像在场");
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

        let c1 = layer
            .root.listener
            .submit(
                Route::Instance(layer.core_id),
                "mystery.one",
                Payload::new(1u8),
            )
            .expect("哑 ask c1");
        layer.lua.pending_search.clear();
        layer.lua.pending_search.insert(c1, "q1".into());
        let c2 = layer
            .root.listener
            .submit(
                Route::Instance(layer.core_id),
                "mystery.two",
                Payload::new(1u8),
            )
            .expect("哑 ask c2");
        layer.lua.pending_search.clear(); // 新 submit 覆盖清理旧 corr
        layer.lua.pending_search.insert(c2, "q2".into());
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
        assert!(layer.lua.lua_hits.is_none(), "陈旧回执不得落镜像");
        assert!(layer.take_notices(None).is_empty(), "陈旧回执零噪音");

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
            layer.lua.lua_hits.as_ref().map(|(q, _)| q.as_str()),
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
            layer.lua.lua_hits.as_ref().map(|(q, _)| q.as_str()),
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

        let corr = layer
            .root.listener
            .submit(
                Route::Instance(layer.core_id),
                "mystery.search",
                Payload::new(1u8),
            )
            .expect("哑 ask");
        layer.lua.pending_search.clear();
        layer.lua.pending_search.insert(corr, "q".into());
        craft_and_pump(
            &mut layer,
            KIND_ROUTE_ERROR,
            Payload::new(view_model_layer::types::RouteError::Timeout),
            corr,
        )
        .expect("route error 经 pending 销账可达 GUI");
        assert!(
            layer.take_notices(None).is_empty(),
            "search 失败零 notice (spec: no error is shown)"
        );
        assert!(layer.lua.lua_hits.is_none(), "失败不落镜像");

        std::fs::remove_dir_all(&dir).ok();
    }

    /// 注入失败点名: 服务离线时同步 fail-fast → "注入失败: …" notice
    /// (spec: failure ... surfaced as a failure notice naming the
    /// operation)。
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
        layer
            .submit_lua_set_roots(None, vec![PathBuf::from("/tmp")])
            .expect_err("离线目标应同步失败");
        let notices = layer.take_notices(None);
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
        use view_model_layer::types::asset::contract::{
            AssetRegistration, AssetState, KIND_WATCH, ModuleRegistration, ProjectRegistration,
            WatchReq,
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
            .root.listener
            .submit(
                Route::Service("asset".into()),
                view_model_layer::types::asset::contract::KIND_REGISTER,
                Payload::new(reg),
            )
            .expect("register submit");

        // 枚举落地 → tell → pump → 镜像
        assert!(
            wait_until(
                || {
                    layer.pump();
                    matches!(
                        layer.asset_view(None, ).map(|v| &v.state),
                        Some(AssetState::Forest { .. })
                    )
                },
                Duration::from_secs(5)
            ),
            "枚举落地后镜像应可读, 当前 = {:?}",
            layer.asset_view(None, ).map(|v| &v.state)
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
                    layer.solution.tree_view.is_some()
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
                    matches!(layer.solution.tree_view, Some(ref t) if t.tree().projects.len() == 1)
                },
                Duration::from_secs(3)
            ),
            "create 后树变更通知到达且镜像更新"
        );
        assert_eq!(
            layer.solution.tree_view.as_ref().unwrap().handoff().projects.len(),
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
                        layer.solution.tree_view,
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
            .solution.pending_sol_ops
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
            layer.solution.pending_sol_ops.is_empty(),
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
                    layer.solution.load_results.iter().any(|(c, _)| *c == load_corr)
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
    ) -> Result<Corr, view_model_layer::types::RouteError> {
        layer.submit_config(None,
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
        let mut layer = ServiceLayer::bootstrap(&dir, None).expect("bootstrap");

        // 注册/装载测试配置服务 (与 bootstrap 各服务同流程)
        layer
            .root.manager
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
        layer.take_notices(None); // 排干启动期噪音, 下述断言只看本链路

        let file = cfgtest_file();
        let _ = std::fs::remove_file(&file);

        // ---- 合法值: 受理 → 服务落盘, 回执配对销账, 零噪音 ----
        let corr = panel_set_value(&mut layer, "on").expect("ask 已发出");
        assert!(layer.config.pending_config.contains_key(&corr), "发出即记台账");
        assert!(
            wait_until(
                || {
                    layer.pump();
                    !layer.config.pending_config.contains_key(&corr)
                },
                Duration::from_secs(3)
            ),
            "回执按 corr 配对销账"
        );
        assert!(
            layer.take_notices(None).is_empty(),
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
                    !layer.config.pending_config.contains_key(&corr)
                },
                Duration::from_secs(3)
            ),
            "拒绝回执同样配对销账"
        );
        let notices = layer.take_notices(None);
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
        // watch 握手恰好一次 (lua 同款一次性守卫)。
        let watch_count = |layer: &ServiceLayer| {
            layer
                .root.manager
                .trace_entries()
                .iter()
                .filter(|t| t.kind == KIND_CPP_WATCH && t.to == Route::Instance(layer.cpp_id))
                .count()
        };
        for _ in 0..5 {
            layer.pump();
        }
        assert_eq!(watch_count(&layer), 1, "Available 后握手恰好一次");
        layer.take_notices(None);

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
                    layer.cpp.cpp_view.as_ref().is_some_and(|s| {
                        s.status.configured_dir.as_deref() == Some(cfg_dir.as_path())
                    })
                },
                Duration::from_secs(3)
            ),
            "绑定后快照携带配置目录: {:?}",
            layer.cpp.cpp_view
        );
        assert_eq!(
            layer
                .cpp.cpp_view
                .as_ref()
                .and_then(|s| s.status.configured_dir.clone()),
            Some(cfg_dir.clone()),
            "快照携带配置目录 (spec: configured visible in status)"
        );
        assert_eq!(
            layer.cpp.cpp_view.as_ref().map(|s| s.status.clangd_source),
            Some(ClangdSource::Unresolved),
            "未注入前 = 未解析"
        );

        // 配置 ask 被服务拒绝 (无 workspace) → notice 点名操作 + 原因。
        let corr = layer
            .submit_cpp_set_clangd_path(None, PathBuf::new(), PathBuf::from("/nowhere"))
            .expect("ask 已发出");
        assert!(
            wait_until(
                || {
                    layer.pump();
                    !layer.sessions.pending_ops.contains_key(&corr)
                },
                Duration::from_secs(3)
            ),
            "回执按 corr 配对销账"
        );
        let notices = layer.take_notices(None);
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
    ) -> Result<(), view_model_layer::types::RouteError> {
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

        // 桩 (test-support feature — 单一桩写入器) + fixture + workspace。
        let tag = format!("w41-{}", std::process::id());
        let stub = view_model_layer::types::cpp::test_support::write_stub_clangd(
            &std::env::temp_dir().join(format!("cpp-stub-{tag}")),
        );
        let ws = temp_scan(&format!("cpp-ws-{tag}"));
        let fx = temp_scan(&format!("cpp-fx-{tag}"));
        std::fs::write(fx.join("a.cpp"), "int a;\n").expect("fixture");

        // 配置 ask → 受理 (服务校验 + 落盘)。
        let corr = layer
            .submit_cpp_set_clangd_path(None, ws.clone(), stub.clone())
            .expect("ask 已发出");
        assert!(
            wait_until(
                || {
                    layer.pump();
                    !layer.sessions.pending_ops.contains_key(&corr)
                },
                Duration::from_secs(3)
            ),
            "配置回执配对"
        );
        assert!(layer.take_notices(None).is_empty(), "受理零噪音");

        // 注入 → cpp_view 镜像落点 (Idle + Configured 来源)。
        layer
            .submit_cpp_set_roots(None, vec![fx.clone()], Some(ws.clone()))
            .expect("注入 ask");
        assert!(
            wait_until(
                || {
                    layer.pump();
                    layer
                        .cpp.cpp_view
                        .as_ref()
                        .is_some_and(|s| s.status.phase == CppPhase::Idle)
                },
                Duration::from_secs(30)
            ),
            "镜像推进 Idle: {:?}",
            layer.cpp.cpp_view
        );
        let snap = layer.cpp.cpp_view.as_ref().expect("镜像在场");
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
                        .cpp.cpp_view
                        .as_ref()
                        .is_some_and(|s| !s.diagnostics.is_empty())
                },
                Duration::from_secs(5)
            ),
            "诊断落镜像: {:?}",
            layer.cpp.cpp_view
        );
        assert!(layer.take_notices(None).is_empty(), "成功路径零噪音");

        // 搜索 → cpp_hits 落镜像 (query 回显)。
        layer.submit_cpp_search(None, "stub".into()).expect("search ask");
        assert!(
            wait_until(
                || {
                    layer.pump();
                    layer.cpp.cpp_hits.is_some()
                },
                Duration::from_secs(5)
            ),
            "搜索回执落镜像"
        );
        let (q, hits) = layer.cpp.cpp_hits.as_ref().expect("镜像在场");
        assert_eq!(q, "stub", "query 回显");
        assert!(
            hits.iter().any(|h| h.name == "stub_connect"),
            "命中真实符号: {hits:?}"
        );

        // 陈旧回执不覆盖 (lua 同款确定性编排): 哑 ask c1/c2 打到 core.fake
        // (未知 kind → reject, 不回信封, corr 留 Router pending), 台账手工
        // 等价 submit 的 clear+insert — 回执全由 craft 提供。
        let before = layer.cpp.cpp_hits.clone();
        let c1 = layer
            .root.listener
            .submit(
                Route::Instance(layer.core_id),
                "mystery.one",
                Payload::new(1u8),
            )
            .expect("哑 ask c1");
        layer.cpp.pending_cpp_search.clear();
        layer.cpp.pending_cpp_search.insert(c1, "q1".into());
        let c2 = layer
            .root.listener
            .submit(
                Route::Instance(layer.core_id),
                "mystery.two",
                Payload::new(1u8),
            )
            .expect("哑 ask c2");
        layer.cpp.pending_cpp_search.clear(); // 新 submit 只清本域台账
        layer.cpp.pending_cpp_search.insert(c2, "q2".into());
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
        assert_eq!(layer.cpp.cpp_hits, before, "陈旧回执不得落镜像");
        assert!(layer.take_notices(None).is_empty(), "陈旧回执零噪音");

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
            layer.cpp.cpp_hits.as_ref().map(|(q, _)| q.as_str()),
            Some("q2"),
            "当前回执落镜像"
        );

        std::fs::remove_dir_all(&ws).ok();
        std::fs::remove_dir_all(&fx).ok();
        std::fs::remove_dir_all(&stub).ok();
        std::fs::remove_dir_all(&dir).ok();
    }
}
