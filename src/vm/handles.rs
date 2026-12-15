//! 构造期域句柄（spec R2: *Views reach data and actions only through
//! their injected view-models*）。
//!
//! **为什么是 `Option<Entity<VM>>`**：面板由 `center::registry` 的静态
//! `build` 函数构造，而那些函数跑在 `TerminalApp` 的 update 租约**内**
//! —— 此刻读 `app` 即 panic（entity_map 借用守卫）。所以句柄必须在
//! 装配期（`TerminalApp::new`）由 `Domains` 上的实体**克隆**出来，
//! 一路传到 `shell::build` / `TabSurface` / 面板构造器。
//!
//! **两态**：生产 = `Some(Entity<VM>)`；测试构建 = `None` —— 该构建下
//! `Domains` 的域字段是同名纯值（无窗口根实体），面板经 shell 纯合
//! 读它。两态的 `cfg` 收口在 `TerminalApp::new` 的**一处装配点**，
//! 面板侧一律走本结构的读口（读口内部 `cfg` 分流）。

use gpui_kit::Entity;

use crate::app::TerminalApp;

/// 域句柄集合（构造期注入；字段可按面板需要逐个补）。
#[derive(Clone, Default)]
// 测试构建走 shell 组合分支 (句柄只写不读); 部分字段待 5.3/5.4 的面板消费。
#[allow(dead_code)]
pub struct DomainHandles {
    /// sessions 域 handle（change agent-sessions-kameo-migration D1：
    /// 状态住 `SessionsVM` actor，读口 = 版本化快照）。
    pub sessions: Option<agent_service::vm::SessionsDomain>,
    /// 资产域 handle（change asset-kameo-actor-pilot：视图态住 worker 上的
    /// VM actor，本字段是版本化快照的命令/读口）。
    pub asset: Option<asset_service::vm::AssetDomain>,
    /// 详情内容域 handle（change detail-content-file-service D9：内容数据
    /// 主权住 `DetailContentVM`，面板构造经它读快照；两态同前 —— 生产
    /// `Some`，测试装配同样注入（域 spawn 不依赖窗口））。
    pub detail: Option<detail_content::DetailDomain>,
    /// 书信域 handle（change clean-batch-actor-migration：视图态住 worker
    /// 上的 VM actor，asset 同款模板）。
    pub missive: Option<missive_service::vm::MissiveDomain>,
    /// Lua 域 handle（change clean-batch-actor-migration，asset 同款模板）。
    pub lua: Option<lua_language_service::vm::LuaDomain>,
    /// C++ 域 handle（change clean-batch-actor-migration，asset 同款模板）。
    pub cpp: Option<cpp_language_service::vm::CppDomain>,
    /// 工作区（`WorkspaceDomain` handle —— change workspace-kameo-migration
    /// D8: 状态住 actor, 读口 = 版本化快照；同时承载树镜像 / 仓徽标 /
    /// 表单乐观态）。
    pub workspace: Option<workspace_service::vm::WorkspaceDomain>,
    /// 主题偏好（`ThemePrefVM`）。
    pub theme_pref: Option<Entity<crate::vm::theme_pref::ThemePrefVM>>,
    /// 全局设置共享句柄（change add-global-settings design D4 晚绑定）：
    /// 设置面板构造期克隆一份（保存/预填读写同一 Arc, 工厂每 spawn 重读）。
    /// 两态同型 —— `Arc<RwLock>` 非 Entity, 无 cfg 分流；**装配时必须显式
    /// 传 `domains.settings.clone()`**（`..Default::default()` 会给一份脱钩的
    /// 新句柄, 面板写它工厂读不到）。
    pub settings: crate::vm::settings::SettingsHandle,
    /// notice 域句柄（红条显示位读口；change vm-view-restructure D3 拆自
    /// 原 `bus_health`—— metrics 采样不经本句柄，threads-pipeline 直读
    /// `Domains::metrics_of`）。
    pub notice: Option<Entity<crate::vm::notice::NoticeVM>>,
}

impl DomainHandles {
    /// solution 树镜像读口（表单预检用；同上两态）。
    pub fn tree_view(
        &self,
        app: &TerminalApp,
        _cx: &gpui_kit::App,
    ) -> Option<workspace_service::TreeSnapshot> {
        #[cfg(not(test))]
        {
            let _ = app;
            self.workspace
                .as_ref()
                .expect("生产装配须注入 WorkspaceVM 句柄")
                .snapshot()
                .tree_view
                .clone()
        }
        #[cfg(test)]
        {
            let _ = (self, _cx);
            app.domains.tree_view(None)
        }
    }

    // ---- 5.3: 宿主窄缝用的八个读口 (同两态) ----

    /// 资产树镜像。
    pub fn asset_view(
        &self,
        app: &TerminalApp,
        _cx: &gpui_kit::App,
    ) -> Option<asset_service::contract::TreeSnapshot> {
        #[cfg(not(test))]
        {
            let _ = (app, _cx);
            self.asset
                .as_ref()
                .expect("生产装配须注入 asset 域 handle")
                .view()
        }
        #[cfg(test)]
        {
            let _ = (self, _cx);
            app.domains.asset_view(None)
        }
    }

    /// 书信镜像。
    pub fn missive_view(
        &self,
        app: &TerminalApp,
        _cx: &gpui_kit::App,
    ) -> Option<missive_service::contract::MissiveSnapshot> {
        #[cfg(not(test))]
        {
            let _ = (app, _cx);
            self.missive
                .as_ref()
                .expect("生产装配须注入 missive 域 handle")
                .view()
        }
        #[cfg(test)]
        {
            let _ = (self, _cx);
            app.domains.missive_view(None)
        }
    }

    /// 书信 debug 调用的最近回执。
    /// 消费方 (debug section 宿主) 是 debug-only —— release 无调用点。
    #[cfg(debug_assertions)]
    pub fn missive_debug_result(
        &self,
        app: &TerminalApp,
        _cx: &gpui_kit::App,
    ) -> Option<(u64, missive_service::contract::OpResult)> {
        #[cfg(not(test))]
        {
            let _ = (app, _cx);
            self.missive
                .as_ref()
                .expect("生产装配须注入 missive 域 handle")
                .debug_result()
        }
        #[cfg(test)]
        {
            let _ = (self, _cx);
            app.domains.missive_debug_result(None)
        }
    }

    /// Lua 索引快照。
    /// 消费方 (debug section 宿主) 是 debug-only —— release 无调用点。
    #[cfg(debug_assertions)]
    pub fn lua_view(
        &self,
        app: &TerminalApp,
        _cx: &gpui_kit::App,
    ) -> Option<lua_language_service::contract::IndexSnapshot> {
        #[cfg(not(test))]
        {
            let _ = (app, _cx);
            self.lua
                .as_ref()
                .expect("生产装配须注入 lua 域 handle")
                .view()
        }
        #[cfg(test)]
        {
            let _ = (self, _cx);
            app.domains.lua_view(None)
        }
    }

    /// Lua 搜索命中。
    /// 消费方 (debug section 宿主) 是 debug-only —— release 无调用点。
    #[cfg(debug_assertions)]
    pub fn lua_hits(
        &self,
        app: &TerminalApp,
        _cx: &gpui_kit::App,
    ) -> Option<(String, Vec<lua_language_service::SymbolHit>)> {
        #[cfg(not(test))]
        {
            let _ = (app, _cx);
            self.lua
                .as_ref()
                .expect("生产装配须注入 lua 域 handle")
                .hits()
        }
        #[cfg(test)]
        {
            let _ = (self, _cx);
            app.domains.lua_hits(None)
        }
    }

    /// C++ 索引快照。
    pub fn cpp_view(
        &self,
        app: &TerminalApp,
        _cx: &gpui_kit::App,
    ) -> Option<cpp_language_service::contract::IndexSnapshot> {
        #[cfg(not(test))]
        {
            let _ = (app, _cx);
            self.cpp
                .as_ref()
                .expect("生产装配须注入 cpp 域 handle")
                .view()
        }
        #[cfg(test)]
        {
            let _ = (self, _cx);
            app.domains.cpp_view(None)
        }
    }

    /// C++ 搜索命中。
    /// 消费方 (debug section 宿主) 是 debug-only —— release 无调用点。
    #[cfg(debug_assertions)]
    pub fn cpp_hits(
        &self,
        app: &TerminalApp,
        _cx: &gpui_kit::App,
    ) -> Option<(String, Vec<cpp_language_service::SymbolHit>)> {
        #[cfg(not(test))]
        {
            let _ = (app, _cx);
            self.cpp
                .as_ref()
                .expect("生产装配须注入 cpp 域 handle")
                .hits()
        }
        #[cfg(test)]
        {
            let _ = (self, _cx);
            app.domains.cpp_hits(None)
        }
    }

    /// 当前工作区路径 (ask 携带 ws 的来源)。
    pub fn workspace_path(
        &self,
        app: &TerminalApp,
        _cx: &gpui_kit::App,
    ) -> Option<std::path::PathBuf> {
        #[cfg(not(test))]
        {
            let _ = app;
            self.workspace
                .as_ref()
                .expect("生产装配须注入 WorkspaceVM 句柄")
                .snapshot()
                .workspace
                .as_ref()
                .map(|w| w.path.clone())
        }
        #[cfg(test)]
        {
            let _ = (self, _cx);
            app.domains
                .workspace_of(None)
                .workspace
                .as_ref()
                .map(|w| w.path.clone())
        }
    }

    /// 左槽树快照 (change merge-workspace-domain 3.3): join 已在
    /// `WorkspaceVM::ws_view` 完成, 本口只读 VM 快照 (两态同前)。
    pub fn workspace_ws_view(
        &self,
        app: &TerminalApp,
        _cx: &gpui_kit::App,
    ) -> Option<workspace_service::vm::WsView> {
        #[cfg(not(test))]
        {
            let _ = app;
            self.workspace
                .as_ref()
                .expect("生产装配须注入 WorkspaceVM 句柄")
                .snapshot()
                .ws_view()
        }
        #[cfg(test)]
        {
            let _ = (self, _cx);
            app.domains.workspace_of(None).ws_view()
        }
    }

    /// 应用级红条文案（`SidebarSnapshot.notice` 每帧折算）。
    pub fn notice_text(
        &self,
        app: &TerminalApp,
        _cx: &gpui_kit::App,
    ) -> Option<String> {
        #[cfg(not(test))]
        {
            let _ = app;
            self.notice
                .as_ref()
                .expect("生产装配须注入 NoticeVM 句柄")
                .read(_cx)
                .notice
                .clone()
        }
        #[cfg(test)]
        {
            let _ = (self, _cx);
            app.domains.notice_of(None).notice.clone()
        }
    }

    /// 工作区存盘失败文案 (`WorkspaceVM::save_error`, 非 `Workspace` 内)。
    pub fn workspace_save_error(
        &self,
        app: &TerminalApp,
        _cx: &gpui_kit::App,
    ) -> Option<String> {
        #[cfg(not(test))]
        {
            let _ = app;
            self.workspace
                .as_ref()
                .expect("生产装配须注入 WorkspaceVM 句柄")
                .snapshot()
                .save_error
                .clone()
        }
        #[cfg(test)]
        {
            let _ = (self, _cx);
            app.domains.workspace_of(None).save_error.clone()
        }
    }

    /// add-solution 表单的行内错误 (task 5.2 乐观态)。
    pub fn solution_form_error(
        &self,
        app: &TerminalApp,
        _cx: &gpui_kit::App,
    ) -> Option<String> {
        #[cfg(not(test))]
        {
            let _ = app;
            self.workspace
                .as_ref()
                .expect("生产装配须注入 WorkspaceVM 句柄")
                .snapshot()
                .sol_config_error
                .clone()
        }
        #[cfg(test)]
        {
            let _ = (self, _cx);
            app.domains.workspace_of(None).sol_config_error.clone()
        }
    }

    /// 清行内错误 (打开新签即清 —— 陈错不跨签存续)。
    pub fn clear_solution_form_error(&self, _cx: &mut gpui_kit::App) {
        #[cfg(not(test))]
        {
            let _ = _cx;
            self.workspace
                .as_ref()
                .expect("生产装配须注入 WorkspaceVM 句柄")
                .form_clear_error();
        }
        #[cfg(test)]
        {
            let _ = (self, _cx);
        }
    }
}
