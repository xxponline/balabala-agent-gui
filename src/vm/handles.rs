//! 构造期端口袋（阶段 C 5.1：`DomainHandles` 由 `Option<...>` 两态收敛为
//! 端口袋 —— `Arc<dyn XxxVm>` + `HostUiPort` + `TabsPort` + `SettingsHandle`；
//! 删除 `cfg(test)` 分支）。
//!
//! 面板与宿主视图只经本袋取注入端口；具体域类型不再穿过视图边界。

use std::sync::Arc;

use app_core::contract::agent::SessionsVm;
use app_core::contract::asset::AssetVm;
use app_core::contract::cpp::CppVm;
use app_core::contract::detail::DetailVm;
use app_core::contract::host_ui::HostUiPort;
use app_core::contract::lua::LuaVm;
use app_core::contract::mcp::McpVm;
use app_core::contract::missive::MissiveVm;
use app_core::contract::tabs::TabsPort;
use app_core::contract::workspace::WorkspaceVm;

use crate::vm::settings::SettingsHandle;

/// 构造期端口袋（端口注入统一入口；`Clone` 廉价）。
#[derive(Clone)]
pub struct DomainHandles {
    pub sessions: Arc<dyn SessionsVm>,
    pub asset: Arc<dyn AssetVm>,
    pub detail: Arc<dyn DetailVm>,
    pub missive: Arc<dyn MissiveVm>,
    pub mcp: Arc<dyn McpVm>,
    pub lua: Arc<dyn LuaVm>,
    pub cpp: Arc<dyn CppVm>,
    pub workspace: Arc<dyn WorkspaceVm>,
    pub ui: Arc<dyn HostUiPort>,
    pub tabs: Arc<dyn TabsPort>,
    pub settings: SettingsHandle,
}
