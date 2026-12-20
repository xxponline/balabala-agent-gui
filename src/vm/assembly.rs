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
use app_core::skeleton::{InitCtx, InitError, SealedSkeleton, Skeleton, Subsystem};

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
use detail_content_subsystem::vm::QueueOpener;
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

/// 声明全部参与者并 wire 封表（validate 缺提供/重复/环点名失败）。
pub(super) fn wire(
    runtime: &app_core::tokio::runtime::Handle,
    registry: Arc<ServiceRegistry>,
    settings: SettingsHandle,
    outbox: AnswerOutbox,
    detail_opener: Arc<QueueOpener>,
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
    for sub in detail_content_subsystem::assembly::subsystems(detail_opener) {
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
pub(crate) fn bootstrap(cx: Option<&mut App>) -> Result<super::Domains, String> {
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
    let detail_opener = Arc::new(detail_content_subsystem::QueueOpener::new());

    let sealed = wire(
        &handle,
        registry.clone(),
        settings.clone(),
        answer_outbox.clone(),
        detail_opener.clone(),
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

    Ok(super::Domains {
        runtime,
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
        detail_opener,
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


