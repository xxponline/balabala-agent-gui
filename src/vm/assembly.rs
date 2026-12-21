//! 宿主装配模块（change `skeleton-registration-assembly` 阶段 B）：
//! 取代 `Domains::bootstrap` 的硬编码直起行序，统一走
//! `Skeleton::{declare, validate, wire}`。
//!
//! 宿主作为装配参与者注册自身提供的端口：
//! - `host.shared`：`SettingsHandle` / `AnswerOutbox` / `CrashReporter`；
//! - `host.session-factory`：`SessionFactoryPort` 薄适配（`spawn_pi_session`）；
//! - `host.answer-delivery`：`AnswerDeliveryPort` 薄适配（`HostAnswerPort`）。

use std::any::Any;
use std::sync::{Arc, RwLock};

use app_core::contract::agent::{SessionFactoryPort, SESSIONS_VM_KEY, SESSION_FACTORY_KEY};
use app_core::contract::answers::{
    AnswerDeliveryPort, AnswerOutbox, ANSWER_DELIVERY_KEY, ANSWER_OUTBOX_KEY,
};
use app_core::contract::lifecycle::{CrashReporter, CRASH_REPORTER_KEY};
use app_core::contract::missive::MISSIVE_SERVICE_KEY;
use app_core::contract::notice::{NoticeVm, NOTICE_VM_KEY};
use app_core::contract::settings::SETTINGS_HANDLE_KEY;
use app_core::skeleton::{InitCtx, InitError, PanelDecl, SealedSkeleton, Skeleton, Subsystem};
use app_core::contract::host_ui::{HostUiPort, HOST_UI_KEY, ViewCall};
use app_core::contract::tabs::{TabsPort, TABS_KEY};
use app_core::vocab::{PanelKind, Slot};
use gpui::gpui_kit::{Window, WeakEntity};
use crate::app::TerminalApp;
use crate::vm::handles::DomainHandles;

use super::answer::HostAnswerPort;
use super::registry::ServiceRegistry;
use super::settings;
use super::runtime::ActorRuntime;
use super::WatchLedger;
use crate::vm::theme_pref::ThemePrefVM;
#[cfg(debug_assertions)]
use crate::vm::metrics::MetricsVM;
use gpui::gpui_kit::App;
#[cfg(not(test))]
use gpui::gpui_kit::{AppContext, Entity};
use super::settings::{SettingsHandle, AppSettings};
use agent_subsystem::service::AgentServiceAdapter;
use agent_subsystem::vm::SessionsDomain;
use asset_subsystem::vm::AssetDomain;
use cpp_language_subsystem::vm::CppDomain;
use lua_language_subsystem::vm::LuaDomain;
use missive_subsystem::vm::MissiveDomain;
use workspace_subsystem::vm::WorkspaceDomain;
use asset_subsystem::service::AssetServiceAdapter;
use missive_subsystem::service::MissiveServiceAdapter;
use notice_subsystem::NoticeDomain;

/// 端口取回后的具体类型 downcast（阶段 B 桥：宿主句柄壳保留具体域类型，
/// 阶段 C 收敛为端口袋时移除）。
pub(super) fn cast_port<T: Any + Send + Sync + 'static>(
    any: Arc<dyn Any + Send + Sync>,
    what: &str,
) -> Result<Arc<T>, InitError> {
    any.downcast::<T>()
        .map_err(|_| InitError::new(format!("端口 `{what}` 持有者类型不符")))
}

/// 崩溃上报口宿主实现：只上报（debug 登记件落 `error`）+ error 日志；
/// **不自动拉起**。
struct HostCrashReporter {
    #[cfg(debug_assertions)]
    registry: Arc<ServiceRegistry>,
}

impl HostCrashReporter {
    fn new(registry: Arc<ServiceRegistry>) -> Self {
        #[cfg(not(debug_assertions))]
        let _ = registry;
        Self {
            #[cfg(debug_assertions)]
            registry,
        }
    }
}

impl CrashReporter for HostCrashReporter {
    fn service_crashed(&self, service: &'static str) {
        app_core::log::error!("服务 `{service}` 崩溃（只上报不拉起）");
        #[cfg(debug_assertions)]
        self.registry.mark_error(service);
    }
}

struct HostSharedSubsystem {
    settings: SettingsHandle,
    outbox: AnswerOutbox,
    registry: Arc<ServiceRegistry>,
}

impl Subsystem for HostSharedSubsystem {
    fn id(&self) -> &'static str {
        "host.shared"
    }

    fn declare(&self, ctx: &InitCtx<'_>) -> Result<(), InitError> {
        ctx.provide(SETTINGS_HANDLE_KEY, Arc::new(self.settings.clone()));
        ctx.provide(ANSWER_OUTBOX_KEY, Arc::new(self.outbox.clone()));
        ctx.provide(
            CRASH_REPORTER_KEY,
            Arc::new(HostCrashReporter::new(self.registry.clone())) as Arc<dyn CrashReporter>,
        );
        Ok(())
    }
}

struct HostSessionFactorySubsystem {
    runtime: app_core::tokio::runtime::Handle,
}

impl Subsystem for HostSessionFactorySubsystem {
    fn id(&self) -> &'static str {
        "host.session-factory"
    }

    fn declare(&self, ctx: &InitCtx<'_>) -> Result<(), InitError> {
        ctx.require(MISSIVE_SERVICE_KEY);
        ctx.require(SETTINGS_HANDLE_KEY);
        ctx.require(ANSWER_OUTBOX_KEY);
        let rt = self.runtime.clone();
        ctx.provide_with(
            SESSION_FACTORY_KEY,
            move |deps| -> Result<Arc<SessionFactoryPort>, InitError> {
                let any: Arc<dyn Any + Send + Sync> = deps.get(MISSIVE_SERVICE_KEY)?;
                let adapter = cast_port::<MissiveServiceAdapter>(any, "missive.service")?;
                let settings: SettingsHandle = (*deps.get(SETTINGS_HANDLE_KEY)?).clone();
                let outbox: AnswerOutbox = (*deps.get(ANSWER_OUTBOX_KEY)?).clone();
                let factory = super::agent_session_factory(
                    adapter.0.clone(),
                    rt.clone(),
                    outbox,
                    settings,
                );
                Ok(Arc::new(factory))
            },
        );
        Ok(())
    }
}

struct HostAnswerDeliverySubsystem {
    runtime: app_core::tokio::runtime::Handle,
}

impl Subsystem for HostAnswerDeliverySubsystem {
    fn id(&self) -> &'static str {
        "host.answer-delivery"
    }

    fn declare(&self, ctx: &InitCtx<'_>) -> Result<(), InitError> {
        ctx.require(MISSIVE_SERVICE_KEY);
        ctx.require(SESSIONS_VM_KEY);
        ctx.require(NOTICE_VM_KEY);
        ctx.require(ANSWER_OUTBOX_KEY);
        let rt = self.runtime.clone();
        ctx.provide_with(
            ANSWER_DELIVERY_KEY,
            move |deps| -> Result<Arc<dyn AnswerDeliveryPort>, InitError> {
                let any: Arc<dyn Any + Send + Sync> = deps.get(MISSIVE_SERVICE_KEY)?;
                let missive = cast_port::<MissiveServiceAdapter>(any, "missive.service")?;
                let any: Arc<dyn Any + Send + Sync> = deps.get(SESSIONS_VM_KEY)?;
                let sessions = cast_port::<SessionsDomain>(any, "agent.sessions")?;
                let any: Arc<dyn Any + Send + Sync> = deps.get(NOTICE_VM_KEY)?;
                let notice = cast_port::<NoticeDomain>(any, "notice.vm")?;
                let outbox: AnswerOutbox = (*deps.get(ANSWER_OUTBOX_KEY)?).clone();
                let port = HostAnswerPort::new(
                    outbox,
                    (*sessions).clone(),
                    missive.0.clone(),
                    (*notice).clone(),
                    rt,
                );
                Ok(Arc::new(port) as Arc<dyn AnswerDeliveryPort>)
            },
        );
        Ok(())
    }
}

/// 宿主界面端口适配器（持弱引用 TerminalApp，调用期 upgrade；失败 no-op/false）。
struct AppHostUi {
    app: Option<WeakEntity<TerminalApp>>,
}

impl HostUiPort for AppHostUi {
    fn is_slot_open(&self, slot: Slot) -> bool {
        let Some(app) = self.app.as_ref().and_then(|w| w.upgrade()) else {
            return false;
        };
        // App 由调用期同步读（read 需 App 上下文）；此处无 cx，按实体存在性
        // 不可读，故仅 is_slot_open 走调用期附加上下文版本。
        let _ = app;
        false
    }

    fn is_slot_open_in(&self, slot: Slot, call: &mut ViewCall<'_>) -> bool {
        let Some(weak) = self.app.clone() else {
            return false;
        };
        let Some(entity) = weak.upgrade() else {
            return false;
        };
        let app = unsafe { call.app_part::<App>() };
        let a = entity.read(app);
        let area = a.dock_area.read(app);
        match slot {
            Slot::Center => area
                .layout(gpui::gpui_kit::component::dock::DockPlacement::Center)
                .is_some(),
            other => {
                let placement = crate::view::center::surface::placement_of(other);
                area.is_dock_open(placement)
            }
        }
    }

    fn focus_active_center(&self) {}

    fn close_dock(&self, _slot: Slot) {}

    fn focus_active_center_in(&self, call: &mut ViewCall<'_>) {
        let Some(weak) = self.app.clone() else {
            return;
        };
        let (window, app) = unsafe { call.parts::<Window, App>() };
        let _ = weak.update(app, |app, cx| {
            app.focus_active_center_panel(window, cx);
        });
    }

    fn close_dock_in(&self, slot: Slot, call: &mut ViewCall<'_>) {
        if !matches!(slot, Slot::Right) {
            return;
        }
        let Some(weak) = self.app.clone() else {
            return;
        };
        let (window, app) = unsafe { call.parts::<Window, App>() };
        let _ = weak.update(app, |app, cx| {
            app.close_right_dock(window, cx);
        });
    }
}

/// 签账本端口适配器（持弱引用 TerminalApp，调用期 upgrade；失败 false/no-op）。
struct AppTabs {
    app: Option<WeakEntity<TerminalApp>>,
}

impl TabsPort for AppTabs {
    fn open_tab(&self, _kind: PanelKind, _key: String) -> bool {
        false
    }

    fn open_object(&self, _obj: app_core::vocab::OpenObject) -> bool {
        false
    }

    fn close_tab(&self, _key: &app_core::vocab::PanelKey) -> bool {
        false
    }

    fn open_tab_in(&self, kind: PanelKind, key: String, call: &mut ViewCall<'_>) -> bool {
        let Some(weak) = self.app.clone() else {
            return false;
        };
        let (window, app) = unsafe { call.parts::<Window, App>() };
        weak.update(app, |app, cx| app.open_tab(kind, key, window, cx))
            .unwrap_or(false)
    }

    fn open_object_in(&self, obj: app_core::vocab::OpenObject, call: &mut ViewCall<'_>) -> bool {
        let Some(weak) = self.app.clone() else {
            return false;
        };
        let (window, app) = unsafe { call.parts::<Window, App>() };
        let _ = weak.update(app, |app, cx| app.open_object(obj, window, cx));
        true
    }

    fn close_tab_in(&self, key: &app_core::vocab::PanelKey, call: &mut ViewCall<'_>) -> bool {
        let Some(weak) = self.app.clone() else {
            return false;
        };
        let (_window, app) = unsafe { call.parts::<Window, App>() };
        weak.update(app, |app, cx| app.close_tab(key.kind, &key.key, cx))
            .unwrap_or(false)
    }
}

struct HostPortsSubsystem {
    weak: Option<WeakEntity<TerminalApp>>,
}

impl Subsystem for HostPortsSubsystem {
    fn id(&self) -> &'static str {
        "host.ports"
    }

    fn declare(&self, ctx: &InitCtx<'_>) -> Result<(), InitError> {
        ctx.provide(
            HOST_UI_KEY,
            Arc::new(AppHostUi { app: self.weak.clone() }) as Arc<dyn HostUiPort>,
        );
        ctx.provide(
            TABS_KEY,
            Arc::new(AppTabs { app: self.weak.clone() }) as Arc<dyn TabsPort>,
        );
        Ok(())
    }
}

/// 宿主自建五族面板（Console / LogViewer / SolutionForm / ConfigPanel /
/// DebugSection）注册参与者。
struct HostPanelsSubsystem {
    weak: Option<WeakEntity<TerminalApp>>,
}

fn handles_from_ports(deps: &app_core::skeleton::Ports<'_>) -> Result<DomainHandles, InitError> {
    use app_core::contract::agent::SESSIONS_VM_KEY;
    use app_core::contract::asset::ASSET_VM_KEY;
    use app_core::contract::cpp::CPP_VM_KEY;
    use app_core::contract::detail::DETAIL_VM_KEY;
    use app_core::contract::lua::LUA_VM_KEY;
    use app_core::contract::missive::MISSIVE_VM_KEY;
    use app_core::contract::workspace::WORKSPACE_VM_KEY;
    Ok(DomainHandles {
        sessions: deps.get(SESSIONS_VM_KEY)?,
        asset: deps.get(ASSET_VM_KEY)?,
        detail: deps.get(DETAIL_VM_KEY)?,
        missive: deps.get(MISSIVE_VM_KEY)?,
        lua: deps.get(LUA_VM_KEY)?,
        cpp: deps.get(CPP_VM_KEY)?,
        workspace: deps.get(WORKSPACE_VM_KEY)?,
        ui: deps.get(HOST_UI_KEY)?,
        tabs: deps.get(TABS_KEY)?,
        settings: (*deps.get(SETTINGS_HANDLE_KEY)?).clone(),
    })
}

impl Subsystem for HostPanelsSubsystem {
    fn id(&self) -> &'static str {
        "host.panels"
    }

    fn declare(&self, ctx: &InitCtx<'_>) -> Result<(), InitError> {
        use app_core::contract::agent::SESSIONS_VM_KEY;
        use app_core::contract::asset::ASSET_VM_KEY;
        use app_core::contract::cpp::CPP_VM_KEY;
        use app_core::contract::detail::DETAIL_VM_KEY;
        use app_core::contract::lua::LUA_VM_KEY;
        use app_core::contract::missive::MISSIVE_VM_KEY;
        use app_core::contract::workspace::WORKSPACE_VM_KEY;
        ctx.require(SESSIONS_VM_KEY);
        ctx.require(ASSET_VM_KEY);
        ctx.require(DETAIL_VM_KEY);
        ctx.require(MISSIVE_VM_KEY);
        ctx.require(LUA_VM_KEY);
        ctx.require(CPP_VM_KEY);
        ctx.require(WORKSPACE_VM_KEY);
        ctx.require(SETTINGS_HANDLE_KEY);
        ctx.require(HOST_UI_KEY);
        ctx.require(TABS_KEY);

        let weak_console = self.weak.clone();
        ctx.declare_panel::<dyn gpui::panel::PanelFactory>(
            PanelDecl::new(PanelKind::Console, Slot::Center, true),
            move |_deps| {
                let factory: Arc<dyn gpui::panel::PanelFactory> = Arc::new(
                    crate::view::panels::ConsoleFactory { weak: weak_console },
                );
                Ok(factory)
            },
        );
        ctx.declare_panel::<dyn gpui::panel::PanelFactory>(
            PanelDecl::new(PanelKind::LogViewer, Slot::Center, false),
            |_deps| {
                let factory: Arc<dyn gpui::panel::PanelFactory> =
                    Arc::new(crate::view::panels::LogViewerFactory);
                Ok(factory)
            },
        );
        let weak_cfg = self.weak.clone();
        ctx.declare_panel::<dyn gpui::panel::PanelFactory>(
            PanelDecl::new(PanelKind::SolutionForm, Slot::Center, false),
            |deps| {
                let handles = handles_from_ports(deps)?;
                let factory: Arc<dyn gpui::panel::PanelFactory> = Arc::new(
                    crate::view::panels::SolutionFormFactory { workspace: handles.workspace },
                );
                Ok(factory)
            },
        );
        ctx.declare_panel::<dyn gpui::panel::PanelFactory>(
            PanelDecl::new(PanelKind::ConfigPanel, Slot::Center, false),
            move |deps| {
                let handles = handles_from_ports(deps)?;
                let factory: Arc<dyn gpui::panel::PanelFactory> = Arc::new(
                    crate::view::panels::ConfigPanelFactory { handles, weak: weak_cfg },
                );
                Ok(factory)
            },
        );
        #[cfg(debug_assertions)]
        {
            let weak_debug = self.weak.clone();
            ctx.declare_panel::<dyn gpui::panel::PanelFactory>(
                PanelDecl::new(PanelKind::DebugSection, Slot::Center, false),
                move |deps| {
                    let handles = handles_from_ports(deps)?;
                    let factory: Arc<dyn gpui::panel::PanelFactory> = Arc::new(
                        crate::view::panels::DebugSectionFactory { handles, weak: weak_debug },
                    );
                    Ok(factory)
                },
            );
        }
        Ok(())
    }
}

/// 声明全部参与者并 wire 封表（validate 缺提供/重复/环点名失败）。
pub(super) fn wire(
    runtime: &app_core::tokio::runtime::Handle,
    registry: Arc<ServiceRegistry>,
    settings: SettingsHandle,
    outbox: AnswerOutbox,
    weak: Option<WeakEntity<TerminalApp>>,
) -> Result<Arc<SealedSkeleton>, String> {
    let sk = Skeleton::new(runtime.clone());
    let mut declare = |sub: &dyn Subsystem| -> Result<(), String> {
        sk.declare_subsystem(sub)
            .map_err(|e| format!("装配声明失败 ({}): {e}", sub.id()))
    };
    declare(&HostSharedSubsystem {
        settings,
        outbox,
        registry,
    })?;
    declare(&HostSessionFactorySubsystem {
        runtime: runtime.clone(),
    })?;
    declare(&HostAnswerDeliverySubsystem {
        runtime: runtime.clone(),
    })?;
    declare(&HostPortsSubsystem { weak: weak.clone() })?;
    declare(&HostPanelsSubsystem { weak })?;

    for sub in dialog_subsystem::assembly::subsystems() {
        declare(sub.as_ref())?;
    }
    for sub in notice_subsystem::assembly::subsystems() {
        declare(sub.as_ref())?;
    }
    for sub in file_subsystem::assembly::subsystems() {
        declare(sub.as_ref())?;
    }
    for sub in asset_subsystem::assembly::subsystems() {
        declare(sub.as_ref())?;
    }
    for sub in lua_language_subsystem::assembly::subsystems() {
        declare(sub.as_ref())?;
    }
    for sub in cpp_language_subsystem::assembly::subsystems() {
        declare(sub.as_ref())?;
    }
    for sub in workspace_subsystem::assembly::subsystems() {
        declare(sub.as_ref())?;
    }
    for sub in agent_subsystem::assembly::subsystems() {
        declare(sub.as_ref())?;
    }
    for sub in missive_subsystem::assembly::subsystems() {
        declare(sub.as_ref())?;
    }
    for sub in detail_content_subsystem::assembly::subsystems() {
        declare(sub.as_ref())?;
    }

    sk.wire().map_err(|gaps| {
        let lines: Vec<String> = gaps.iter().map(|g| format!("  - {g}")).collect();
        format!("装配对账失败:\n{}", lines.join("\n"))
    })
}

/// 宿主启动期可用服务名单（ServiceRegistry 登记键历史口径）。
pub(super) const SERVICES: [&str; 7] = [
    "agent", "solution", "asset", "lua", "cpp", "missive", "file",
];

/// 宿主启动入口（Skeleton 注册式装配；原 `Domains::bootstrap` 已删除）。
pub(crate) fn bootstrap(
    cx: Option<&mut App>,
    weak: Option<WeakEntity<TerminalApp>>,
) -> Result<super::Domains, String> {
    #[cfg(not(test))]
    let cx = cx.expect("生产 bootstrap 必须传 Some(cx)");
    #[cfg(test)]
    let _ = cx;
    let runtime = ActorRuntime::new();
    let registry = Arc::new(ServiceRegistry::new());
    let handle = runtime.handle().clone();
    let answer_outbox = agent_subsystem::inject::AnswerOutbox::new();
    let settings: settings::SettingsHandle =
        Arc::new(RwLock::new(settings::AppSettings::default()));
    let sealed = wire(
        &handle,
        registry.clone(),
        settings.clone(),
        answer_outbox.clone(),
        weak,
    )?;
    // 直起成功 → 登记 available（wire 成功即七服务全部构造完成）。
    for name in SERVICES {
        registry.mark_available(name);
    }

    macro_rules! take_domain {
        ($ty:ty, $key:expr, $what:expr) => {{
            let port = sealed.get($key);
            let any: Arc<dyn std::any::Any + Send + Sync> = port;
            cast_port::<$ty>(any, $what)
                .map_err(|e| format!("装配取口失败: {e}"))?
        }};
    }
    use app_core::contract::agent::{AGENT_SERVICE_KEY, SESSIONS_VM_KEY};
    use app_core::contract::asset::{ASSET_SERVICE_KEY, ASSET_VM_KEY};
    use app_core::contract::cpp::CPP_VM_KEY;
    use app_core::contract::detail::DETAIL_VM_KEY;
    use app_core::contract::dialog::DIALOG_VM_KEY;
    use app_core::contract::lua::LUA_VM_KEY;
    use app_core::contract::missive::{MISSIVE_SERVICE_KEY, MISSIVE_VM_KEY};
    use app_core::contract::notice::NOTICE_VM_KEY;
    use app_core::contract::workspace::WORKSPACE_VM_KEY;

    let sessions_arc = take_domain!(SessionsDomain, SESSIONS_VM_KEY, "agent.sessions");
    let workspace_arc = take_domain!(WorkspaceDomain, WORKSPACE_VM_KEY, "workspace.vm");
    let asset_arc = take_domain!(AssetDomain, ASSET_VM_KEY, "asset.vm");
    let lua_arc = take_domain!(LuaDomain, LUA_VM_KEY, "lua.vm");
    let cpp_arc = take_domain!(CppDomain, CPP_VM_KEY, "cpp.vm");
    let missive_arc = take_domain!(MissiveDomain, MISSIVE_VM_KEY, "missive.vm");
    let detail_arc = take_domain!(
        detail_content_subsystem::vm::DetailDomain,
        DETAIL_VM_KEY,
        "detail.vm"
    );
    let dialog_arc = take_domain!(dialog_subsystem::DialogDomain, DIALOG_VM_KEY, "dialog.vm");
    let notice_arc = take_domain!(notice_subsystem::NoticeDomain, NOTICE_VM_KEY, "notice.vm");

    let agent_svc = take_domain!(
        agent_subsystem::service::AgentServiceAdapter,
        AGENT_SERVICE_KEY,
        "agent.service"
    );
    let agent_actor = agent_svc.0.id();
    #[cfg(test)]
    let asset_ref = {
        let adapter = take_domain!(
            asset_subsystem::service::AssetServiceAdapter,
            ASSET_SERVICE_KEY,
            "asset.service"
        );
        Some(adapter.0.clone())
    };
    #[cfg(test)]
    let missive_ref = {
        let adapter = take_domain!(
            missive_subsystem::service::MissiveServiceAdapter,
            MISSIVE_SERVICE_KEY,
            "missive.service"
        );
        Some(adapter.0.clone())
    };

    let handles = DomainHandles {
        sessions: sealed.get(SESSIONS_VM_KEY),
        asset: sealed.get(ASSET_VM_KEY),
        detail: sealed.get(DETAIL_VM_KEY),
        missive: sealed.get(MISSIVE_VM_KEY),
        lua: sealed.get(LUA_VM_KEY),
        cpp: sealed.get(CPP_VM_KEY),
        workspace: sealed.get(WORKSPACE_VM_KEY),
        ui: sealed.get(HOST_UI_KEY),
        tabs: sealed.get(TABS_KEY),
        settings: settings.clone(),
    };
    Ok(super::Domains {
        runtime,
        sealed: sealed.clone(),
        handles,
        #[cfg(debug_assertions)]
        registry,
        watch: WatchLedger {
            agent_watch_sent: true,
            agent_ready: true,
            agent_actor: Some(agent_actor),
        },
        sessions: (*sessions_arc).clone(),
        asset: (*asset_arc).clone(),
        dialog: (*dialog_arc).clone(),
        notice: (*notice_arc).clone(),
        #[cfg(test)]
        asset_ref,
        #[cfg(test)]
        missive_ref,
        lua: (*lua_arc).clone(),
        cpp: (*cpp_arc).clone(),
        missive: (*missive_arc).clone(),
        detail: (*detail_arc).clone(),
        workspace: (*workspace_arc).clone(),
        #[cfg(not(test))]
        theme_pref: cx.new(|_| ThemePrefVM::default()),
        #[cfg(test)]
        theme_pref: ThemePrefVM::default(),
        settings,
        #[cfg(all(not(test), debug_assertions))]
        metrics: cx.new(|_| MetricsVM::default()),
        #[cfg(test)]
        metrics: MetricsVM::default(),
        last_sessions_version: 0,
    })
}
#[cfg(test)]
mod tests {
    use super::*;
    use app_core::contract::host_ui::{HostUiPort, HOST_UI_KEY};
    use app_core::contract::tabs::{TabsPort, TABS_KEY};
    use app_core::vocab::{OpenObject, PanelKey};

    #[test]
    fn host_adapters_fail_closed_without_weak_entity() {
        let ui = AppHostUi { app: None };
        assert!(!ui.is_slot_open(Slot::Right));
        ui.focus_active_center();
        ui.close_dock(Slot::Right);
        let tabs = AppTabs { app: None };
        assert!(!tabs.open_tab(PanelKind::Console, "main".into()));
        assert!(!tabs.open_object(OpenObject {
            path: "/a.rs".into(),
            kind: app_core::vocab::AssetKind::File,
        }));
        assert!(!tabs.close_tab(&PanelKey::new(PanelKind::Console, "main")));
        // 弱引用缺失时带上下文版本同样 fail-closed（不触碰 raw 指针）。
        let mut unit_w = ();
        let mut unit_a = ();
        let mut call = ViewCall::new(&mut unit_w, &mut unit_a);
        assert!(!ui.is_slot_open_in(Slot::Right, &mut call));
        ui.focus_active_center_in(&mut call);
        ui.close_dock_in(Slot::Right, &mut call);
        assert!(!tabs.open_tab_in(PanelKind::Console, "main".into(), &mut call));
        assert!(!tabs.open_object_in(
            OpenObject { path: "/a.rs".into(), kind: app_core::vocab::AssetKind::File },
            &mut call,
        ));
        assert!(!tabs.close_tab_in(&PanelKey::new(PanelKind::Console, "main"), &mut call));

        // wire 后宿主端口键可解析（装配完整性）。
        let sk = Skeleton::new(
            app_core::tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .expect("rt")
                .handle()
                .clone(),
        );
        sk.declare_subsystem(&HostPortsSubsystem { weak: None }).unwrap();
        let sealed = sk.wire().expect("wire host ports");
        assert!(sealed.contains(HOST_UI_KEY));
        assert!(sealed.contains(TABS_KEY));
        let ui = sealed.get(HOST_UI_KEY);
        assert!(!ui.is_slot_open(Slot::Right));
    }
}
