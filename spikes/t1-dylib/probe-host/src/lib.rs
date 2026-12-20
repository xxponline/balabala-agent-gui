//! Host implementation for the T1 dylib spike.
//!
//! Host owns the `Skeleton`, registers host ports (`ProbeEvents`, `HostUi`,
//! `SettingsProbe`, `OutboxProbe`), dlopens the plugin, calls its C entry, and
//! then drives the plugin's `ProbeVm` / `ProbeService` / `PanelFactory`.

use std::ffi::CStr;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, Once};
use std::time::Duration;

use probe_core_ui::gpui_kit;
use probe_core_ui::gpui_kit::base::dock::{DockArea, DockLayout};
use probe_core_ui::gpui_kit::{
    AnyWindowHandle, App, AppContext as _, Bounds, Context, Entity, IntoElement,
    ParentElement as _, Point, Render, Styled as _, TestAppContext, Window, WindowBounds,
    WindowOptions, div, px, size,
};
use probe_core::{log, serde_json, tokio};
use probe_core::{
    Effect, HostApi, HostUi, IdentityReport, KEY_EVENTS, KEY_HOST_UI, KEY_OUTBOX, KEY_SERVICE,
    KEY_SETTINGS, KEY_VM, OutboxProbe, PANEL_RENDER_COUNT, PANIC_HOOK_CALLS, PluginApi, PortKey,
    ProbeEvents, ProbePluginRegisterFn, ProbeService, ProbeVm, Skeleton, Snapshot, SettingsProbe,
    core_anchor, global_count, once_addr, once_count, tokio_anchor, type_id_debug,
};
use probe_core_ui::{BuiltPanel, PanelFactory, PanelKey};

// ---------------------------------------------------------------------------
// Host port implementations
// ---------------------------------------------------------------------------

#[derive(Default)]
pub struct HostProbes {
    pub vm_changed: AtomicU64,
    pub events: Mutex<Vec<String>>,
    pub effects: Mutex<Vec<Effect>>,
    pub ui_notifies: Mutex<Vec<String>>,
    pub scale_calls: AtomicU64,
}

impl HostProbes {
    pub fn events_snapshot(&self) -> Vec<String> {
        self.events.lock().expect("events lock").clone()
    }
    pub fn ui_notifies_snapshot(&self) -> Vec<String> {
        self.ui_notifies.lock().expect("ui lock").clone()
    }
}

impl ProbeEvents for HostProbes {
    fn on_vm_changed(&self, version: u64) {
        self.vm_changed.fetch_add(1, Ordering::SeqCst);
        self.events
            .lock()
            .expect("events lock")
            .push(format!("on_vm_changed({version})"));
    }

    fn on_effects(&self, effects: Vec<Effect>) {
        let mut guard = self.effects.lock().expect("effects lock");
        for e in &effects {
            guard.push(e.clone());
        }
        self.events
            .lock()
            .expect("events lock")
            .push(format!("on_effects(len={})", effects.len()));
    }

    fn on_message(&self, msg: String) {
        self.events.lock().expect("events lock").push(msg);
    }
}

impl HostUi for HostProbes {
    fn client_scale(&self) -> f64 {
        self.scale_calls.fetch_add(1, Ordering::SeqCst);
        1.0
    }

    fn theme_name(&self) -> String {
        "probe-host-theme".to_string()
    }

    fn notify(&self, msg: String) {
        self.ui_notifies.lock().expect("ui lock").push(msg);
    }
}

// ---------------------------------------------------------------------------
// Logger + panic hook (host-owned, process-global)
// ---------------------------------------------------------------------------

struct CountingLogger;

static COUNTING_LOGGER: CountingLogger = CountingLogger;
static LOGGER_RECORDS: Mutex<Vec<String>> = Mutex::new(Vec::new());
static LOGGER_ONCE: Once = Once::new();
static PANIC_HOOK_ONCE: Once = Once::new();

impl log::Log for CountingLogger {
    fn enabled(&self, _metadata: &log::Metadata<'_>) -> bool {
        true
    }

    fn log(&self, record: &log::Record<'_>) {
        LOGGER_RECORDS.lock().expect("logger lock").push(format!(
            "{}:{}: {}",
            record.level(),
            record.target(),
            record.args()
        ));
    }

    fn flush(&self) {}
}

pub fn init_logger() {
    LOGGER_ONCE.call_once(|| {
        let _ = log::set_logger(&COUNTING_LOGGER);
        log::set_max_level(log::LevelFilter::Info);
    });
}

pub fn logger_records() -> Vec<String> {
    LOGGER_RECORDS.lock().expect("logger lock").clone()
}

pub fn init_panic_hook() {
    PANIC_HOOK_ONCE.call_once(|| {
        let previous = std::panic::take_hook();
        std::panic::set_hook(Box::new(move |info| {
            PANIC_HOOK_CALLS.fetch_add(1, Ordering::SeqCst);
            previous(info);
        }));
    });
}

unsafe extern "C" fn host_log_cb(ptr: *const u8, len: usize) {
    if ptr.is_null() {
        return;
    }
    let bytes = unsafe { std::slice::from_raw_parts(ptr, len) };
    if let Ok(text) = std::str::from_utf8(bytes) {
        LOGGER_RECORDS
            .lock()
            .expect("logger lock")
            .push(format!("host_log_cb: {text}"));
    }
}

// ---------------------------------------------------------------------------
// Loading the plugin
// ---------------------------------------------------------------------------

pub struct LoadedHost {
    pub skeleton: Skeleton,
    pub hooks: Arc<HostProbes>,
    pub settings: Arc<SettingsProbe>,
    pub outbox: Arc<OutboxProbe>,
    pub plugin_name: String,
    pub plugin_anchor: usize,
}

impl LoadedHost {
    pub fn load(path: &Path) -> Result<Self, String> {
        init_logger();
        init_panic_hook();

        let hooks = Arc::new(HostProbes::default());
        let settings = Arc::new(SettingsProbe::new());
        let outbox = Arc::new(OutboxProbe::new());
        let skeleton = Skeleton::new();

        skeleton
            .provide(
                PortKey::<dyn ProbeEvents>::new(KEY_EVENTS),
                Arc::clone(&hooks) as Arc<dyn ProbeEvents>,
            )
            .map_err(|e| format!("provide events: {e}"))?;
        skeleton
            .provide(
                PortKey::<dyn HostUi>::new(KEY_HOST_UI),
                Arc::clone(&hooks) as Arc<dyn HostUi>,
            )
            .map_err(|e| format!("provide host_ui: {e}"))?;
        skeleton
            .provide(PortKey::<SettingsProbe>::new(KEY_SETTINGS), Arc::clone(&settings))
            .map_err(|e| format!("provide settings: {e}"))?;
        skeleton
            .provide(PortKey::<OutboxProbe>::new(KEY_OUTBOX), Arc::clone(&outbox))
            .map_err(|e| format!("provide outbox: {e}"))?;

        let library = unsafe { libloading::Library::new(path) }
            .map_err(|e| format!("dlopen {}: {e}", path.display()))?;

        let (api_ptr, plugin_anchor) = unsafe {
            let register = library
                .get::<ProbePluginRegisterFn>(b"probe_plugin_register\0")
                .map_err(|e| format!("dlsym probe_plugin_register: {e}"))?;
            let anchor = library
                .get::<unsafe extern "C" fn() -> usize>(b"probe_plugin_anchor\0")
                .ok()
                .map(|sym| sym());
            let host_api = HostApi {
                abi_version: probe_core::PROBE_ABI_VERSION,
                skeleton: &skeleton as *const Skeleton,
                host_log: Some(host_log_cb),
            };
            let ptr = register(&host_api);
            (ptr, anchor.unwrap_or(0))
        };

        if api_ptr.is_null() {
            return Err(format!(
                "probe_plugin_register returned null (see host_log records: {:?})",
                logger_records()
            ));
        }
        let api: &PluginApi = unsafe { &*api_ptr };
        if api.abi_version != probe_core::PROBE_ABI_VERSION {
            return Err(format!(
                "plugin ABI version {} != host {}",
                api.abi_version,
                probe_core::PROBE_ABI_VERSION
            ));
        }
        let plugin_name = unsafe { CStr::from_ptr(api.name) }
            .to_string_lossy()
            .into_owned();
        let vm_key = unsafe { CStr::from_ptr(api.vm_key) }.to_string_lossy();
        let service_key = unsafe { CStr::from_ptr(api.service_key) }.to_string_lossy();
        let factory_key = unsafe { CStr::from_ptr(api.panel_factory_key) }.to_string_lossy();
        if vm_key != KEY_VM || service_key != KEY_SERVICE || factory_key != "probe.panel_factory" {
            return Err(format!(
                "plugin key mismatch: vm={vm_key} service={service_key} factory={factory_key}"
            ));
        }

        // Spike: never dlclose the plugin. The Skeleton holds `Box<dyn PortEntry>`
        // values whose drop glue / vtables live in the plugin cdylib, and gpui
        // entities created by the plugin may outlive this struct. A production
        // host must drop every plugin-owned port/entity BEFORE unloading.
        std::mem::forget(library);

        Ok(Self {
            skeleton,
            hooks,
            settings,
            outbox,
            plugin_name,
            plugin_anchor,
        })
    }

    pub fn vm(&self) -> Result<Arc<dyn ProbeVm>, String> {
        self.skeleton
            .get(PortKey::<dyn ProbeVm>::new(KEY_VM))
            .map_err(|e| format!("get VM: {e}"))
    }

    pub fn service(&self) -> Result<Arc<dyn ProbeService>, String> {
        self.skeleton
            .get(PortKey::<dyn ProbeService>::new(KEY_SERVICE))
            .map_err(|e| format!("get Service: {e}"))
    }

    pub fn panel_factory(&self) -> Result<Arc<dyn PanelFactory>, String> {
        self.skeleton
            .get(PortKey::<dyn PanelFactory>::new(probe_core_ui::KEY_PANEL_FACTORY))
            .map_err(|e| format!("get PanelFactory: {e}"))
    }
}

pub fn default_plugin_path() -> Result<PathBuf, String> {
    if let Some(p) = std::env::var_os("PROBE_PLUGIN_PATH") {
        return Ok(PathBuf::from(p));
    }
    let exe = std::env::current_exe().map_err(|e| format!("current_exe: {e}"))?;
    let exe_dir = exe.parent().unwrap_or_else(|| Path::new("."));
    let candidates = [
        exe_dir.join("libprobe_plugin.dylib"),
        exe_dir.join("../libprobe_plugin.dylib"),
        exe_dir.join("../Frameworks/libprobe_plugin.dylib"),
        PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../target/aarch64-apple-darwin/debug/libprobe_plugin.dylib"),
        PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../target/debug/libprobe_plugin.dylib"),
        PathBuf::from("target/aarch64-apple-darwin/debug/libprobe_plugin.dylib"),
        PathBuf::from("target/debug/libprobe_plugin.dylib"),
    ];
    for c in candidates {
        if c.exists() {
            return Ok(c);
        }
    }
    Err(format!(
        "plugin dylib not found (set PROBE_PLUGIN_PATH); tried exe={}",
        exe.display()
    ))
}

pub fn host_identity() -> IdentityReport {
    let (snapshot_type_name, snapshot_type_id) = type_id_debug::<Snapshot>();
    IdentityReport {
        snapshot_type_name,
        snapshot_type_id,
        core_anchor_addr: core_anchor(),
        once_addr: once_addr(),
        once_counter: once_count(),
        global_counter: global_count(),
        tokio_anchor_addr: tokio_anchor(),
        kameo_anchor_type: probe_core::kameo_anchor_type(),
    }
}

// ---------------------------------------------------------------------------
// S2-S5 end-to-end run
// ---------------------------------------------------------------------------

pub struct RunSummary {
    pub lines: Vec<String>,
}

impl RunSummary {
    pub fn render(&self) -> String {
        self.lines.join("\n")
    }
}

fn require(cond: bool, msg: impl Into<String>) -> Result<(), String> {
    if cond {
        Ok(())
    } else {
        Err(msg.into())
    }
}

pub fn run_all(plugin_path: &Path) -> Result<RunSummary, String> {
    let host = LoadedHost::load(plugin_path)?;
    let mut lines = Vec::new();
    lines.push(format!(
        "plugin loaded: name={} anchor=0x{:x} path={}",
        host.plugin_name,
        host.plugin_anchor,
        plugin_path.display()
    ));

    // ---- S2: typed port get + reverse port get + error messages ----
    let vm = host.vm()?;
    let service = host.service()?;
    let factory = host.panel_factory()?;
    lines.push(format!(
        "S2 get: VM={} Service={} PanelFactory={} (downcast via PortKey/Erased ok)",
        vm.version(),
        std::any::type_name::<dyn ProbeService>(),
        std::any::type_name::<dyn PanelFactory>()
    ));

    let missing = host
        .skeleton
        .get(PortKey::<String>::new("probe.missing"))
        .expect_err("missing port must error");
    require(
        missing.to_string().contains("probe.missing"),
        format!("missing error text: {missing}"),
    )?;
    lines.push(format!("S2 error(missing): {missing}"));

    let wrong_id = match host.skeleton.get(PortKey::<dyn ProbeVm>::new("probe.vm.wrong")) {
        Ok(_) => return Err("wrong key id must error, but get returned Ok".to_string()),
        Err(err) => err,
    };
    require(
        wrong_id.to_string().contains("probe.vm.wrong")
            && wrong_id.to_string().contains("probe.vm"),
        format!("wrong-id error text: {wrong_id}"),
    )?;
    lines.push(format!("S2 error(wrong-id): {wrong_id}"));

    let wrong_type = host
        .skeleton
        .get(PortKey::<String>::new(KEY_VM))
        .expect_err("wrong type must error");
    lines.push(format!("S2 error(wrong-type): {wrong_type}"));
    lines.push(format!(
        "S2 registered_type_name_for::<dyn ProbeVm>() = {:?}",
        host.skeleton.registered_type_name_for::<dyn ProbeVm>()
    ));

    // ---- S2/S4: TypeId / anchors across the boundary ----
    let host_ids = host_identity();
    let plugin_ids = vm.identities();
    require(
        host_ids.snapshot_type_name == plugin_ids.snapshot_type_name
            && host_ids.snapshot_type_id == plugin_ids.snapshot_type_id,
        format!("Snapshot TypeId mismatch: host={host_ids:?} plugin={plugin_ids:?}"),
    )?;
    require(
        host_ids.core_anchor_addr == plugin_ids.core_anchor_addr,
        format!(
            "probe-core anchor mismatch: host=0x{:x} plugin=0x{:x}",
            host_ids.core_anchor_addr, plugin_ids.core_anchor_addr
        ),
    )?;
    require(
        host_ids.once_addr == plugin_ids.once_addr,
        format!(
            "OnceLock address mismatch: host=0x{:x} plugin=0x{:x}",
            host_ids.once_addr, plugin_ids.once_addr
        ),
    )?;
    require(
        host_ids.tokio_anchor_addr == plugin_ids.tokio_anchor_addr,
        format!(
            "tokio anchor mismatch: host=0x{:x} plugin=0x{:x}",
            host_ids.tokio_anchor_addr, plugin_ids.tokio_anchor_addr
        ),
    )?;
    require(
        host_ids.kameo_anchor_type == plugin_ids.kameo_anchor_type,
        format!("kameo type name mismatch: {host_ids:?} vs {plugin_ids:?}"),
    )?;
    lines.push(format!(
        "S2/S4 TypeId: snapshot={} core_anchor=0x{:x} once=0x{:x} tokio_anchor=0x{:x}",
        plugin_ids.snapshot_type_id,
        plugin_ids.core_anchor_addr,
        plugin_ids.once_addr,
        plugin_ids.tokio_anchor_addr
    ));
    lines.push(format!(
        "S2/S4 identities: host_global={} plugin_global={} host_once={} plugin_once={} once_addr_match=true kameo={}",
        host_ids.global_counter,
        plugin_ids.global_counter,
        host_ids.once_counter,
        plugin_ids.once_counter,
        plugin_ids.kameo_anchor_type
    ));

    // ---- S3: trait object vtable both ways + PortFuture + serde JSON ----
    let snap0 = vm.snapshot();
    let json = serde_json::to_string(&snap0).map_err(|e| format!("serialize snapshot: {e}"))?;
    let returned = vm.roundtrip_json(json.clone());
    let decoded: Snapshot =
        serde_json::from_str(&returned).map_err(|e| format!("deserialize snapshot: {e}"))?;
    require(
        decoded == *snap0,
        format!("serde roundtrip mismatch: before={snap0:?} after={decoded:?}"),
    )?;
    lines.push(format!(
        "S3 serde JSON roundtrip ok: {} bytes -> {} bytes",
        json.len(),
        returned.len()
    ));

    let log_before_tell = logger_records().len();
    let v0 = vm.version();
    vm.tell("alpha".to_string());
    let v1 = vm.version();
    require(v1 == v0 + 1, format!("version {v0} -> {v1}"))?;
    let effects = vm.take_effects();
    require(
        effects == vec![Effect::Completed(format!("cmd=alpha@v{v1}"))],
        format!("effects unexpected: {effects:?}"),
    )?;
    let snap1 = vm.snapshot();
    require(
        snap1.values.last().map(String::as_str) == Some("alpha"),
        format!("snapshot missing alpha: {snap1:?}"),
    )?;
    lines.push(format!(
        "S3 host->plugin vm.tell ok: version={} effects={:?} snapshot.values={:?}",
        vm.version(),
        effects,
        snap1.values
    ));

    let events_now = host.hooks.events_snapshot();
    require(
        events_now.iter().any(|m| m.contains("on_vm_changed")),
        format!("host ProbeEvents not called: {events_now:?}"),
    )?;
    require(
        host.hooks.vm_changed.load(Ordering::SeqCst) >= 1,
        "on_vm_changed count",
    )?;
    let ui_now = host.hooks.ui_notifies_snapshot();
    require(
        ui_now.iter().any(|m| m.contains("host_ui.notify: tell=alpha")),
        format!("host HostUi not called: {ui_now:?}"),
    )?;
    lines.push(format!(
        "S3 plugin->host push traits ok: ProbeEvents calls={} vm_changed={} HostUi notifies={}",
        events_now.len(),
        host.hooks.vm_changed.load(Ordering::SeqCst),
        ui_now.len()
    ));

    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_time()
        .enable_all()
        .build()
        .map_err(|e| format!("tokio runtime: {e}"))?;
    let answer = runtime.block_on(service.compute(20));
    require(answer == 41, format!("PortFuture compute(20) = {answer}"))?;
    require(
        host.hooks
            .events_snapshot()
            .iter()
            .any(|m| m.contains("service.compute n=20")),
        "service future did not reach host ProbeEvents",
    )?;
    lines.push(format!(
        "S3 PortFuture ok: service.compute(20)={} (plugin future: tokio sleep+yield on host runtime)",
        answer
    ));

    // ---- S4: one log logger, shared Arc probes, OnceLock/global unique ----
    let logs = logger_records();
    require(
        logs.len() > log_before_tell,
        format!("plugin log did not reach host logger: {logs:?}"),
    )?;
    require(
        logs.iter().any(|l| l.contains("plugin log: tell cmd=alpha")),
        format!("missing plugin log record in host logger: {logs:?}"),
    )?;
    lines.push(format!(
        "S4 log ok: host logger records={} sample={:?}",
        logs.len(),
        logs.iter().rev().take(2).collect::<Vec<_>>()
    ));

    let settings_from_plugin = vm.clone_settings_handle();
    require(
        Arc::ptr_eq(&host.settings, &settings_from_plugin),
        "SettingsProbe Arc::ptr_eq failed",
    )?;
    let outbox_from_plugin = vm.clone_outbox_handle();
    require(
        Arc::ptr_eq(&host.outbox, &outbox_from_plugin),
        "OutboxProbe Arc::ptr_eq failed",
    )?;
    require(
        host.settings.hits() == vm.snapshot().settings_hits
            && host.outbox.len() == vm.snapshot().outbox_items,
        format!(
            "shared probe counts differ: host hits={} outbox={} plugin snap={:?}",
            host.settings.hits(),
            host.outbox.len(),
            vm.snapshot()
        ),
    )?;
    lines.push(format!(
        "S4 Arc::ptr_eq ok: settings hits={} outbox len={}",
        host.settings.hits(),
        host.outbox.len()
    ));

    // Host bumps now (plugin bumped once during register).
    let g = probe_core::global_bump();
    let oc = probe_core::once_bump();
    let snap2 = vm.snapshot();
    require(
        snap2.global_counter == g
            && g == probe_core::global_count()
            && snap2.once_counter == oc
            && oc == probe_core::once_count()
            && snap2.once_addr == probe_core::once_addr(),
        format!(
            "global/once mismatch: snap global={} once={} once_addr=0x{:x}; host global={} once={} once_addr=0x{:x}",
            snap2.global_counter,
            snap2.once_counter,
            snap2.once_addr,
            probe_core::global_count(),
            probe_core::once_count(),
            probe_core::once_addr()
        ),
    )?;
    lines.push(format!(
        "S4 OnceLock/global ok: global={} once={} once_addr=0x{:x}",
        snap2.global_counter, snap2.once_counter, snap2.once_addr
    ));

    // ---- S4/S6: gpui anchor/type identity across host/plugin ----
    let host_gpui_anchor = probe_core_ui::gpui_anchor_addr();
    let (host_gpui_ty, host_gpui_tid) = probe_core_ui::gpui_type_fingerprint();
    let (plugin_gpui_anchor, plugin_gpui_ty, plugin_gpui_tid) = factory.gpui_identity();
    require(
        host_gpui_anchor == plugin_gpui_anchor
            && host_gpui_ty == plugin_gpui_ty
            && host_gpui_tid == plugin_gpui_tid,
        format!(
            "gpui identity mismatch: host=(0x{host_gpui_anchor:x}, {host_gpui_ty}, {host_gpui_tid}) plugin=(0x{plugin_gpui_anchor:x}, {plugin_gpui_ty}, {plugin_gpui_tid})"
        ),
    )?;
    lines.push(format!(
        "S4/S6 gpui identity ok: anchor=0x{:x} type={} type_id={}",
        plugin_gpui_anchor, plugin_gpui_ty, plugin_gpui_tid
    ));

    // ---- S5: panic across boundary + cross-boundary Arc drop ----
    let hook_before = PANIC_HOOK_CALLS.load(Ordering::SeqCst);
    let caught = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| vm.trigger_panic()));
    let hook_after = PANIC_HOOK_CALLS.load(Ordering::SeqCst);
    require(caught.is_err(), "plugin panic was not caught by host")?;
    require(
        hook_after == hook_before + 1,
        format!("panic hook calls {hook_before} -> {hook_after}"),
    )?;
    lines.push(format!(
        "S5 panic ok: host catch_unwind caught plugin panic, hook calls={} (host-installed hook)",
        hook_after
    ));

    let drop_before = probe_core::drop_events();
    let weak = {
        let probe = Arc::new(probe_core::DropProbe::new(99));
        let weak = Arc::downgrade(&probe);
        vm.adopt_drop_probe(Arc::clone(&probe));
        drop(probe);
        require(
            weak.upgrade().is_some(),
            "DropProbe should still be held by plugin",
        )?;
        require(
            probe_core::drop_events() == drop_before,
            "DropProbe dropped too early",
        )?;
        let upgraded = weak.upgrade().expect("upgrade");
        // plugin holds one strong ref + this temporary upgrade = 2
        require(
            Arc::strong_count(&upgraded) == 2,
            format!("strong count expected 2, got {}", Arc::strong_count(&upgraded)),
        )?;
        drop(upgraded);
        require(
            Arc::strong_count(&weak.upgrade().expect("still held")) == 2,
            "strong count after dropping temp upgrade should be 2 again (plugin + fresh upgrade)",
        )?;
        weak
    };
    require(vm.release_drop_probe(), "plugin held drop probe")?;
    require(
        weak.upgrade().is_none(),
        "DropProbe Weak should be dead after plugin drop",
    )?;
    require(
        probe_core::drop_events() == drop_before + 1,
        format!(
            "DropProbe drop events {} -> {}",
            drop_before,
            probe_core::drop_events()
        ),
    )?;
    lines.push(format!(
        "S5 Arc drop ok: host alloc -> plugin holds -> plugin drop -> weak None, drop_events={} (was {})",
        probe_core::drop_events(),
        drop_before
    ));

    lines.push("ALL S2-S5 CHECKS PASSED".to_string());
    Ok(RunSummary { lines })
}

// ---------------------------------------------------------------------------
// S6: gpui helpers (headless + real window)
// ---------------------------------------------------------------------------

pub struct ProbeShell {
    pub area: Entity<DockArea>,
}

impl Render for ProbeShell {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        div().size_full().child(self.area.clone())
    }
}

pub fn install_panel(
    window: &mut Window,
    cx: &mut App,
    factory: &Arc<dyn PanelFactory>,
    key: &str,
) -> (Entity<DockArea>, BuiltPanel) {
    let built = factory.build(PanelKey::new(key), window, cx);
    let view = built.view.clone();
    let area = cx.new(|cx| {
        let mut area = DockArea::new("probe-shell", Some(1), window, cx);
        area.set_center(DockLayout::tabs().panel_view(view, cx), window, cx);
        area
    });
    (area, built)
}

pub fn open_headless_probe(
    cx: &mut TestAppContext,
    factory: &Arc<dyn PanelFactory>,
    key: &str,
) -> (
    AnyWindowHandle,
    Entity<ProbeShell>,
    BuiltPanel,
) {
    cx.update(gpui_kit::init);
    let factory = factory.clone();
    let key = key.to_string();
    let built_slot: std::rc::Rc<std::cell::RefCell<Option<BuiltPanel>>> =
        std::rc::Rc::new(std::cell::RefCell::new(None));
    let built_slot_in = std::rc::Rc::clone(&built_slot);
    let (handle, root) = cx.update(|cx| {
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(Bounds {
                origin: Point::default(),
                size: size(px(800.), px(600.)),
            })),
            ..Default::default()
        };
        gpui_kit::open_window(options, cx, move |window, cx| {
            let (area, built) = install_panel(window, cx, &factory, &key);
            *built_slot_in.borrow_mut() = Some(built);
            cx.new(|_| ProbeShell { area })
        })
        .expect("open headless probe window")
    });
    let built = built_slot.borrow_mut().take().expect("built panel");
    (handle, root, built)
}

#[derive(Debug, Clone)]
pub struct RealWindowEvidence {
    pub plugin_name: String,
    pub panel_title: String,
    pub panel_renders: u64,
    pub focus_ok: bool,
    pub events: usize,
    pub ui_notifies: usize,
    pub settings_hits: u64,
}

pub fn ui_report_path() -> PathBuf {
    std::env::var_os("PROBE_UI_REPORT")
        .map(PathBuf::from)
        .unwrap_or_else(|| std::env::temp_dir().join("probe-host-ui-report.txt"))
}

fn evidence_line(evidence: &RealWindowEvidence) -> String {
    format!(
        "plugin={} panel_title={:?} panel_renders={} focus_ok={} events={} ui_notifies={} settings_hits={}",
        evidence.plugin_name,
        evidence.panel_title,
        evidence.panel_renders,
        evidence.focus_ok,
        evidence.events,
        evidence.ui_notifies,
        evidence.settings_hits
    )
}

fn check_evidence(evidence: &RealWindowEvidence) -> Result<(), String> {
    if !evidence.focus_ok {
        return Err(format!("focus not acquired: {evidence:?}"));
    }
    if evidence.panel_renders == 0 {
        return Err(format!("plugin panel never rendered: {evidence:?}"));
    }
    if evidence.events == 0 || evidence.ui_notifies == 0 {
        return Err(format!("events not delivered in real window: {evidence:?}"));
    }
    Ok(())
}

pub fn run_real_window(plugin_path: &Path) -> Result<RealWindowEvidence, String> {
    let host = LoadedHost::load(plugin_path)?;
    let factory = host.panel_factory()?;
    let vm = host.vm()?;
    let hooks = host.hooks.clone();
    let settings = host.settings.clone();
    let plugin_name = host.plugin_name.clone();
    let render_before = PANEL_RENDER_COUNT.load(Ordering::SeqCst);
    let shared: Arc<Mutex<Option<RealWindowEvidence>>> = Arc::new(Mutex::new(None));
    let shared_in = Arc::clone(&shared);
    let report_path = ui_report_path();
    let _ = std::fs::remove_file(&report_path);
    let report_open = report_path.clone();

    gpui_kit::application()
        .with_assets(gpui_kit::assets::Assets)
        .run(move |cx| {
            gpui_kit::init(cx);
            cx.set_quit_mode(gpui_kit::QuitMode::LastWindowClosed);
            let factory = factory.clone();
            let vm = vm.clone();
            let hooks = hooks.clone();
            let settings = settings.clone();
            let plugin_name = plugin_name.clone();
            let shared = Arc::clone(&shared_in);
            let opened = gpui_kit::open_window(WindowOptions::default(), cx, move |window, cx| {
                let (area, built) = install_panel(window, cx, &factory, "real-window");
                let focus = built.view.focus_handle(cx);
                window.focus(&focus, cx);
                let focus_ok = focus.is_focused(window);
                vm.tell("real-window".to_string());
                *shared.lock().expect("evidence lock") = Some(RealWindowEvidence {
                    plugin_name,
                    panel_title: built.title.clone(),
                    panel_renders: 0,
                    focus_ok,
                    events: hooks.events_snapshot().len(),
                    ui_notifies: hooks.ui_notifies_snapshot().len(),
                    settings_hits: settings.hits(),
                });
                cx.new(|_| ProbeShell { area })
            });
            match opened {
                Ok((_handle, _root)) => {
                    let report_path = report_open.clone();
                    let shared_ev = Arc::clone(&shared_in);
                    cx.spawn(async move |cx| {
                        cx.background_executor()
                            .timer(Duration::from_millis(900))
                            .await;
                        let line = {
                            let mut guard = shared_ev.lock().expect("evidence lock");
                            match guard.as_mut() {
                                Some(ev) => {
                                    ev.panel_renders = PANEL_RENDER_COUNT
                                        .load(Ordering::SeqCst)
                                        .saturating_sub(render_before);
                                    match check_evidence(ev) {
                                        Ok(()) => format!("REAL_WINDOW_OK {}", evidence_line(ev)),
                                        Err(err) => {
                                            format!("REAL_WINDOW_FAILED {err} {}", evidence_line(ev))
                                        }
                                    }
                                }
                                None => "REAL_WINDOW_FAILED no evidence recorded".to_string(),
                            }
                        };
                        let _ = std::fs::write(&report_path, format!("{line}\n"));
                        println!("{line}");
                        use std::io::Write as _;
                        let _ = std::io::stdout().flush();
                        cx.update(|cx| cx.quit());
                    })
                    .detach();
                }
                Err(err) => {
                    let line = format!("REAL_WINDOW_FAILED open_window: {err}");
                    let _ = std::fs::write(&report_open, format!("{line}\n"));
                    println!("{line}");
                    LOGGER_RECORDS
                        .lock()
                        .expect("logger lock")
                        .push(format!("open_window failed: {err}"));
                    cx.quit();
                }
            }
        });

    // On macOS `cx.quit()` terminates NSApplication/process; this return path
    // only runs on platforms where `run` returns.
    let mut evidence = shared
        .lock()
        .expect("evidence lock")
        .take()
        .ok_or_else(|| format!("real window did not build panel; logs={:?}", logger_records()))?;
    evidence.panel_renders = PANEL_RENDER_COUNT
        .load(Ordering::SeqCst)
        .saturating_sub(render_before);
    check_evidence(&evidence)?;
    Ok(evidence)
}

/// Helper for tests to locate the plugin dylib.
pub fn test_plugin_path() -> PathBuf {
    default_plugin_path().expect("plugin path")
}
