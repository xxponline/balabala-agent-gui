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

pub mod asset;
pub mod bus_health;
pub mod config;
pub mod cpp;
pub mod lua;
pub mod missive;
pub mod sessions;
pub mod solution;
pub mod tabs;
pub mod theme_pref;
pub mod workspace;

pub use asset::AssetVM;
pub use bus_health::BusHealthVM;
pub use config::ConfigVM;
pub use cpp::CppVM;
pub use lua::LuaVM;
pub use missive::MissiveVM;
pub use sessions::SessionsVM;
pub use solution::SolutionVM;
pub use tabs::{plan, apply_to_site, Slot, SlotLedger, TabEdit, TabKey, TabKind, TabsVM};
pub use theme_pref::{Appearance, ThemePreference, ThemePrefVM};
pub use workspace::{LoadResolved, LoadState, Workspace, WorkspaceVM};
