//! 六个服务域 + 三个 GUI 域的 view-model 状态（task 1.2 机械迁入）。
//!
//! 判据见 design D21：**业务边界首序、IO 归属次之、读者集合只是
//! tie-breaker**（notify 已由框架按实体同轮去重，拆实体买不到唤醒减少）。
//! 每域一组五件套：实例 id（在 `ViewModelRoot` 传输层）/ watch 握手守卫 /
//! 镜像 / corr 台账 / 回执队列——字段名与原 `ServiceLayer` 逐字一致，
//! 机械搬家零改名（改名留给 1.5 的 Entity 薄壳）。
//!
//! 字段暂为 `pub`：主 crate 的泵与转发面在过渡期直读（1.2）；1.5 起经
//! `Entity<域>` 薄壳收敛为读方法 + 命令。

pub mod bus_health;
pub mod tabs;
pub mod theme_pref;
// change workspace-kameo-migration 3.1: `domains/workspace` 与
// `domains/solution`（worktree_gate 残留）退役 —— workspace VM actor 搬回
// 域 crate（asset 同款），本处单源再导出（读口路径 `view_model_layer::
// WorkspaceVM` 等不变）。

// change asset-kameo-actor-pilot (目录模板定案): asset 域 VM actor 随域 crate
// 走 —— 三块结构 service/vm/view 同居 asset-service; 本 crate 仅再导出,
// 使主 crate 的 `view_model_layer::AssetDomain` 读口路径不变 (types 门面纪律)。
pub use asset_service::vm::{AssetCounters, AssetDomain, AssetSnapshot, AssetVM, VmEffect};
pub use bus_health::{ActorDomainCounts, BusHealthVM};
// change clean-batch-actor-migration: cpp 域 VM actor 随域 crate 走
// （asset 同款三块模板）; 本 crate 仅再导出, 读口路径不变。
pub use cpp_language_service::vm::{CppCounters, CppDomain, CppEffect, CppVM, CppVmSnapshot};
// change clean-batch-actor-migration: lua 域 VM actor 随域 crate 走
// （asset 同款三块模板）; 本 crate 仅再导出, 读口路径不变。
pub use lua_language_service::vm::{LuaCounters, LuaDomain, LuaEffect, LuaVM, LuaVmSnapshot};
// change clean-batch-actor-migration: missive 域 VM actor 随域 crate 走
// （asset 同款三块模板）; 本 crate 仅再导出, 读口路径不变。
pub use missive_service::vm::{MissiveCounters, MissiveDomain, MissiveVM, MissiveVmSnapshot};
// change agent-sessions-kameo-migration 3.1: sessions 域 VM actor 随域
// crate 走（asset/workspace 同款三块模板）—— 本 crate 仅再导出, 读口路径
// `view_model_layer::SessionsVM` 等不变。
pub use agent_service::vm::{
    SessionsCounters, SessionsDomain, SessionsSnapshot, SessionsVM, VmEffect as SessionsVmEffect,
};
// change merge-workspace-domain 3.1: `SolutionVM` 退役 —— solution 域
// 并入 workspace 域, 见 `workspace::WorkspaceVM`。
pub use tabs::{plan, apply_to_site, Slot, SlotLedger, TabEdit, TabKey, TabKind, TabsVM};
pub use theme_pref::{Appearance, ThemePreference, ThemePrefVM};
pub use workspace_service::vm::{
    AgentRow, ProjectRow, SolutionRow, Workspace, WorkspaceVM, WsView, WorktreeRow,
};
