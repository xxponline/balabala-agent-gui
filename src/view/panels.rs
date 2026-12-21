//! 宿主自建面板工厂（阶段 C 九族统一注册的宿主半边）：
//! Console / LogViewer / SolutionForm / ConfigPanel / DebugSection。
//!
//! 工厂在 Skeleton wire 期获注端口（存字段），`build` 只额外带
//! `PanelBuildCtx`（key/window/cx/ui）。

use std::sync::Arc;

use gpui::gpui_kit::{AppContext, WeakEntity};
use gpui::panel::{BuiltPanel, PanelBuildCtx, PanelFactory};
use app_core::skeleton::PanelDecl as CorePanelDecl;
use app_core::vocab::{PanelKind, Slot};

use crate::app::TerminalApp;
use crate::vm::handles::DomainHandles;

fn host_decl(kind: PanelKind, slot: Slot, pinned: bool) -> CorePanelDecl {
    CorePanelDecl::new(kind, slot, pinned)
}

pub(crate) struct ConsoleFactory {
    pub(crate) weak: Option<WeakEntity<TerminalApp>>,
}

impl PanelFactory for ConsoleFactory {
    fn decl(&self) -> CorePanelDecl {
        host_decl(PanelKind::Console, Slot::Center, true)
    }

    fn build(&self, ctx: &mut PanelBuildCtx) -> Option<BuiltPanel> {
        let weak = self.weak.clone()?;
        let entity = ctx
            .cx
            .new(|cx| crate::view::console_surface::ConsoleSurface::new(weak, cx));
        Some(BuiltPanel::of(entity))
    }
}

pub(crate) struct LogViewerFactory;

impl PanelFactory for LogViewerFactory {
    fn decl(&self) -> CorePanelDecl {
        host_decl(PanelKind::LogViewer, Slot::Center, false)
    }

    fn build(&self, ctx: &mut PanelBuildCtx) -> Option<BuiltPanel> {
        let entity = ctx
            .cx
            .new(|cx| crate::view::log_viewer::LogViewerPanel::new(ctx.window, cx));
        Some(BuiltPanel::of(entity))
    }
}

pub(crate) struct SolutionFormFactory {
    pub(crate) workspace: Arc<dyn app_core::contract::workspace::WorkspaceVm>,
}

impl PanelFactory for SolutionFormFactory {
    fn decl(&self) -> CorePanelDecl {
        host_decl(PanelKind::SolutionForm, Slot::Center, false)
    }

    fn build(&self, ctx: &mut PanelBuildCtx) -> Option<BuiltPanel> {
        let workspace = self.workspace.clone();
        let key = ctx.key.key.clone();
        let entity = ctx.cx.new(|cx| {
            if key.starts_with(workspace_subsystem::contract::SOLUTION_NODE_PREFIX) {
                workspace_subsystem::view::solution_config::SolutionConfigPanel::new_for_solution(
                    key,
                    workspace,
                    ctx.window,
                    cx,
                )
            } else {
                workspace_subsystem::view::solution_config::SolutionConfigPanel::new(
                    workspace,
                    ctx.window,
                    cx,
                )
            }
        });
        Some(BuiltPanel::of(entity))
    }
}

pub(crate) struct ConfigPanelFactory {
    pub(crate) handles: DomainHandles,
    pub(crate) weak: Option<WeakEntity<TerminalApp>>,
}

impl PanelFactory for ConfigPanelFactory {
    fn decl(&self) -> CorePanelDecl {
        host_decl(PanelKind::ConfigPanel, Slot::Center, false)
    }

    fn build(&self, ctx: &mut PanelBuildCtx) -> Option<BuiltPanel> {
        let registered = crate::view::settings::panel_by_id(&ctx.key.key)?;
        let weak = self.weak.clone()?;
        let view = (registered.factory)(
            registered.id,
            ctx.cx,
            weak.clone(),
            &self.handles,
        );
        let app = weak;
        let entity = ctx.cx.new(|cx| {
            crate::view::settings::panel::SettingsPanel::new(registered.title, view, app, cx)
        });
        Some(BuiltPanel::of(entity))
    }
}

#[cfg(debug_assertions)]
pub(crate) struct DebugSectionFactory {
    pub(crate) handles: DomainHandles,
    pub(crate) weak: Option<WeakEntity<TerminalApp>>,
}

#[cfg(debug_assertions)]
impl PanelFactory for DebugSectionFactory {
    fn decl(&self) -> CorePanelDecl {
        host_decl(PanelKind::DebugSection, Slot::Center, false)
    }

    fn build(&self, ctx: &mut PanelBuildCtx) -> Option<BuiltPanel> {
        let section = crate::view::debug::section_by_id(&ctx.key.key)?;
        let weak = self.weak.clone()?;
        let view = (section.factory)(
            section.id,
            ctx.cx,
            weak.clone(),
            &self.handles,
        );
        let app = weak;
        let entity = ctx.cx.new(|cx| {
            crate::view::debug::panel::DebugSectionPanel::new(section.title, view, app, cx)
        });
        Some(BuiltPanel::of(entity))
    }
}

