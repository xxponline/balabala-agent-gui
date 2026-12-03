//! 构造期域句柄（spec R2: *Views reach data and actions only through
//! their injected view-models*）。
//!
//! **为什么是 `Option<Entity<VM>>`**：面板由 `center::registry` 的静态
//! `build` 函数构造，而那些函数跑在 `TerminalApp` 的 update 租约**内**
//! —— 此刻读 `app` 即 panic（entity_map 借用守卫）。所以句柄必须在
//! 装配期（`TerminalApp::new`）由 `ServiceLayer` 上的实体**克隆**出来，
//! 一路传到 `shell::build` / `TabSurface` / 面板构造器。
//!
//! **两态**：生产 = `Some(Entity<VM>)`；测试构建 = `None` —— 该构建下
//! `ServiceLayer` 的域字段是同名纯值（无窗口根实体），面板经 shell 纯合
//! 读它。两态的 `cfg` 收口在 `TerminalApp::new` 的**一处装配点**，
//! 面板侧一律走本结构的读口（读口内部 `cfg` 分流）。

use gpui_kit::Entity;

use crate::app::TerminalApp;
use view_model_layer::types::agent::contract::SessionView;
use view_model_layer::types::solution::RepoState;

/// 域句柄集合（构造期注入；字段可按面板需要逐个补）。
#[derive(Clone, Default)]
// 测试构建走 shell 组合分支 (句柄只写不读); 部分字段待 5.3/5.4 的面板消费。
#[allow(dead_code)]
pub struct DomainHandles {
    /// 会话投影（`SessionsVM::sessions_view`）。
    pub sessions: Option<Entity<view_model_layer::SessionsVM>>,
    /// solution 树镜像 + 仓徽标表 + 表单乐观态（`SolutionVM`）。
    pub solution: Option<Entity<view_model_layer::SolutionVM>>,
    /// 资产视图镜像（`AssetVM`）。
    pub asset: Option<Entity<view_model_layer::AssetVM>>,
    /// 书信镜像（`MissiveVM`）。
    pub missive: Option<Entity<view_model_layer::MissiveVM>>,
    /// Lua 索引镜像（`LuaVM`）。
    pub lua: Option<Entity<view_model_layer::LuaVM>>,
    /// C++ 索引镜像（`CppVM`）。
    pub cpp: Option<Entity<view_model_layer::CppVM>>,
    /// 工作区（`WorkspaceVM`）。
    pub workspace: Option<Entity<view_model_layer::WorkspaceVM>>,
    /// 主题偏好（`ThemePrefVM`）。
    pub theme_pref: Option<Entity<view_model_layer::ThemePrefVM>>,
    /// 总线健康采样（`BusHealthVM`）。
    pub bus_health: Option<Entity<view_model_layer::BusHealthVM>>,
}

impl DomainHandles {
    /// 会话投影读口（两态：生产读注入实体，测试走 shell 组合）。
    pub fn sessions_view<'a>(
        &'a self,
        app: &'a TerminalApp,
        cx: &'a gpui_kit::App,
    ) -> Option<&'a SessionView> {
        #[cfg(not(test))]
        {
            let _ = app;
            self.sessions
                .as_ref()
                .expect("生产装配须注入 SessionsVM 句柄")
                .read(cx)
                .sessions_view
                .as_ref()
        }
        #[cfg(test)]
        {
            let _ = (self, cx);
            app.service_layer.sessions_view(None)
        }
    }

    /// 仓徽标读口（同上两态）。
    pub fn repo_badge(
        &self,
        app: &TerminalApp,
        cx: &gpui_kit::App,
        path: &str,
    ) -> Option<RepoState> {
        #[cfg(not(test))]
        {
            let _ = app;
            self.solution
                .as_ref()
                .expect("生产装配须注入 SolutionVM 句柄")
                .read(cx)
                .repo_status
                .get(&view_model_layer::types::solution::contract::badge_key(path))
                .copied()
        }
        #[cfg(test)]
        {
            let _ = (self, cx);
            app.service_layer.repo_badge(None, path)
        }
    }

    /// solution 树镜像读口（表单预检用；同上两态）。
    pub fn tree_view(
        &self,
        app: &TerminalApp,
        cx: &gpui_kit::App,
    ) -> Option<view_model_layer::types::solution::TreeSnapshot> {
        #[cfg(not(test))]
        {
            let _ = app;
            self.solution
                .as_ref()
                .expect("生产装配须注入 SolutionVM 句柄")
                .read(cx)
                .tree_view
                .clone()
        }
        #[cfg(test)]
        {
            let _ = (self, cx);
            app.service_layer.tree_view(None).cloned()
        }
    }

    // ---- 5.3: 宿主窄缝用的八个读口 (同两态) ----

    /// 资产树镜像。
    pub fn asset_view(
        &self,
        app: &TerminalApp,
        cx: &gpui_kit::App,
    ) -> Option<view_model_layer::types::asset::contract::TreeSnapshot> {
        #[cfg(not(test))]
        {
            let _ = app;
            self.asset
                .as_ref()
                .expect("生产装配须注入 AssetVM 句柄")
                .read(cx)
                .asset_view
                .clone()
        }
        #[cfg(test)]
        {
            let _ = (self, cx);
            app.service_layer.asset_view(None).cloned()
        }
    }

    /// 书信镜像。
    pub fn missive_view(
        &self,
        app: &TerminalApp,
        cx: &gpui_kit::App,
    ) -> Option<view_model_layer::types::missive::contract::MissiveSnapshot> {
        #[cfg(not(test))]
        {
            let _ = app;
            self.missive
                .as_ref()
                .expect("生产装配须注入 MissiveVM 句柄")
                .read(cx)
                .missive_view
                .clone()
        }
        #[cfg(test)]
        {
            let _ = (self, cx);
            app.service_layer.missive_view(None).cloned()
        }
    }

    /// 书信 debug 调用的最近回执。
    /// 消费方 (debug section 宿主) 是 debug-only —— release 无调用点。
    #[cfg(debug_assertions)]
    pub fn missive_debug_result(
        &self,
        app: &TerminalApp,
        cx: &gpui_kit::App,
    ) -> Option<(u64, view_model_layer::types::missive::contract::OpResult)> {
        #[cfg(not(test))]
        {
            let _ = app;
            self.missive
                .as_ref()
                .expect("生产装配须注入 MissiveVM 句柄")
                .read(cx)
                .missive_debug_result
                .clone()
        }
        #[cfg(test)]
        {
            let _ = (self, cx);
            app.service_layer.missive_debug_result(None)
        }
    }

    /// Lua 索引快照。
    /// 消费方 (debug section 宿主) 是 debug-only —— release 无调用点。
    #[cfg(debug_assertions)]
    pub fn lua_view(
        &self,
        app: &TerminalApp,
        cx: &gpui_kit::App,
    ) -> Option<view_model_layer::types::lua::contract::IndexSnapshot> {
        #[cfg(not(test))]
        {
            let _ = app;
            self.lua
                .as_ref()
                .expect("生产装配须注入 LuaVM 句柄")
                .read(cx)
                .lua_view
                .clone()
        }
        #[cfg(test)]
        {
            let _ = (self, cx);
            app.service_layer.lua_view(None).cloned()
        }
    }

    /// Lua 搜索命中。
    /// 消费方 (debug section 宿主) 是 debug-only —— release 无调用点。
    #[cfg(debug_assertions)]
    pub fn lua_hits(
        &self,
        app: &TerminalApp,
        cx: &gpui_kit::App,
    ) -> Option<(String, Vec<view_model_layer::types::lua::SymbolHit>)> {
        #[cfg(not(test))]
        {
            let _ = app;
            self.lua
                .as_ref()
                .expect("生产装配须注入 LuaVM 句柄")
                .read(cx)
                .lua_hits
                .clone()
        }
        #[cfg(test)]
        {
            let _ = (self, cx);
            app.service_layer.lua_hits(None).cloned()
        }
    }

    /// C++ 索引快照。
    pub fn cpp_view(
        &self,
        app: &TerminalApp,
        cx: &gpui_kit::App,
    ) -> Option<view_model_layer::types::cpp::contract::IndexSnapshot> {
        #[cfg(not(test))]
        {
            let _ = app;
            self.cpp
                .as_ref()
                .expect("生产装配须注入 CppVM 句柄")
                .read(cx)
                .cpp_view
                .clone()
        }
        #[cfg(test)]
        {
            let _ = (self, cx);
            app.service_layer.cpp_view(None).cloned()
        }
    }

    /// C++ 搜索命中。
    /// 消费方 (debug section 宿主) 是 debug-only —— release 无调用点。
    #[cfg(debug_assertions)]
    pub fn cpp_hits(
        &self,
        app: &TerminalApp,
        cx: &gpui_kit::App,
    ) -> Option<(String, Vec<view_model_layer::types::cpp::SymbolHit>)> {
        #[cfg(not(test))]
        {
            let _ = app;
            self.cpp
                .as_ref()
                .expect("生产装配须注入 CppVM 句柄")
                .read(cx)
                .cpp_hits
                .clone()
        }
        #[cfg(test)]
        {
            let _ = (self, cx);
            app.service_layer.cpp_hits(None).cloned()
        }
    }

    /// 当前工作区路径 (ask 携带 ws 的来源)。
    pub fn workspace_path(
        &self,
        app: &TerminalApp,
        cx: &gpui_kit::App,
    ) -> Option<std::path::PathBuf> {
        #[cfg(not(test))]
        {
            let _ = app;
            self.workspace
                .as_ref()
                .expect("生产装配须注入 WorkspaceVM 句柄")
                .read(cx)
                .workspace
                .as_ref()
                .map(|w| w.path.clone())
        }
        #[cfg(test)]
        {
            let _ = (self, cx);
            app.service_layer
                .workspace_of(None)
                .workspace
                .as_ref()
                .map(|w| w.path.clone())
        }
    }

    /// 工作区本体 (折叠集 + save_error; 借用口径 —— 视图不留副本)。
    pub fn workspace<'a>(
        &'a self,
        app: &'a TerminalApp,
        cx: &'a gpui_kit::App,
    ) -> Option<&'a view_model_layer::Workspace> {
        #[cfg(not(test))]
        {
            let _ = app;
            self.workspace
                .as_ref()
                .expect("生产装配须注入 WorkspaceVM 句柄")
                .read(cx)
                .workspace
                .as_ref()
        }
        #[cfg(test)]
        {
            let _ = (self, cx);
            app.service_layer.workspace_of(None).workspace.as_ref()
        }
    }

    /// 应用级红条文案。
    pub fn bus_health_notice(
        &self,
        app: &TerminalApp,
        cx: &gpui_kit::App,
    ) -> Option<String> {
        #[cfg(not(test))]
        {
            let _ = app;
            self.bus_health
                .as_ref()
                .expect("生产装配须注入 BusHealthVM 句柄")
                .read(cx)
                .notice
                .clone()
        }
        #[cfg(test)]
        {
            let _ = (self, cx);
            app.service_layer.bus_health_of(None).notice.clone()
        }
    }

    /// 工作区存盘失败文案 (`WorkspaceVM::save_error`, 非 `Workspace` 内)。
    pub fn workspace_save_error(
        &self,
        app: &TerminalApp,
        cx: &gpui_kit::App,
    ) -> Option<String> {
        #[cfg(not(test))]
        {
            let _ = app;
            self.workspace
                .as_ref()
                .expect("生产装配须注入 WorkspaceVM 句柄")
                .read(cx)
                .save_error
                .clone()
        }
        #[cfg(test)]
        {
            let _ = (self, cx);
            app.service_layer.workspace_of(None).save_error.clone()
        }
    }

    /// add-solution 表单的行内错误 (task 5.2 乐观态)。
    pub fn solution_form_error(
        &self,
        app: &TerminalApp,
        cx: &gpui_kit::App,
    ) -> Option<String> {
        #[cfg(not(test))]
        {
            let _ = app;
            self.solution
                .as_ref()
                .expect("生产装配须注入 SolutionVM 句柄")
                .read(cx)
                .sol_config_error
                .clone()
        }
        #[cfg(test)]
        {
            let _ = (self, cx);
            app.service_layer.solution_of(None).sol_config_error.clone()
        }
    }

    /// 清行内错误 (打开新签即清 —— 陈错不跨签存续)。
    pub fn clear_solution_form_error(&self, cx: &mut gpui_kit::App) {
        #[cfg(not(test))]
        {
            self.solution
                .as_ref()
                .expect("生产装配须注入 SolutionVM 句柄")
                .update(cx, |vm, cx| {
                    vm.sol_config_error = None;
                    cx.notify();
                });
        }
        #[cfg(test)]
        {
            let _ = (self, cx);
        }
    }
}
