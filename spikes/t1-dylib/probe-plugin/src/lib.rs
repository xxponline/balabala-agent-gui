//! Probe plugin (cdylib). Builds `ProbeVm`, `ProbeService`, `PanelFactory`
//! against the shared `probe-core` / `probe-core-ui` / `gpui-kit` dylibs.

use std::ffi::{CStr, c_char};
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use probe_core_ui::gpui_kit::base::dock::{Panel as BasePanel, PanelEvent, PanelView};
use probe_core_ui::gpui_kit::base::TestTextExt as _;
use probe_core_ui::gpui_kit::{
    App, AppContext as _, Context, Entity, EventEmitter, FocusHandle, Focusable,
    InteractiveElement as _, IntoElement, ParentElement as _, Render, SharedString, Styled as _,
    Window, div,
};
use probe_core::{log, serde_json, tokio};
use probe_core::{
    DROP_EVENTS, DropProbe, Effect, HostApi, HostUi, IdentityReport, KEY_HOST_UI, KEY_OUTBOX,
    KEY_SERVICE, KEY_SETTINGS, KEY_VM, OutboxProbe, PANEL_RENDER_COUNT, PluginApi, PortFuture,
    PortKey, PROBE_ABI_VERSION, ProbeEvents, ProbeService, ProbeVm, Skeleton, Snapshot,
    SettingsProbe, core_anchor, drop_events, global_bump, global_count, kameo_anchor_type,
    once_addr, once_bump, once_count, tokio_anchor, type_id_debug,
};
use probe_core_ui::{BuiltPanel, KEY_PANEL_FACTORY, PanelFactory, PanelKey};

// ---------------------------------------------------------------------------
// Plugin implementation of ProbeVm
// ---------------------------------------------------------------------------

struct VmState {
    version: u64,
    title: String,
    values: Vec<String>,
    effects: Vec<Effect>,
    event_calls: u64,
    buffered_events: Vec<String>,
}

struct ProbeVmImpl {
    events: Arc<dyn ProbeEvents>,
    host_ui: Arc<dyn HostUi>,
    settings: Arc<SettingsProbe>,
    outbox: Arc<OutboxProbe>,
    state: Mutex<VmState>,
    held_probe: Mutex<Option<Arc<DropProbe>>>,
}

impl ProbeVmImpl {
    fn new(
        events: Arc<dyn ProbeEvents>,
        host_ui: Arc<dyn HostUi>,
        settings: Arc<SettingsProbe>,
        outbox: Arc<OutboxProbe>,
    ) -> Self {
        Self {
            events,
            host_ui,
            settings,
            outbox,
            state: Mutex::new(VmState {
                version: 0,
                title: "probe-init".to_string(),
                values: Vec::new(),
                effects: Vec::new(),
                event_calls: 0,
                buffered_events: Vec::new(),
            }),
            held_probe: Mutex::new(None),
        }
    }
}

impl ProbeVm for ProbeVmImpl {
    fn tell(&self, cmd: String) {
        let (version, effects) = {
            let mut state = self.state.lock().expect("vm state lock");
            state.version += 1;
            state.values.push(cmd.clone());
            let version = state.version;
            let effect = Effect::Completed(format!("cmd={cmd}@v{version}"));
            state.effects.push(effect.clone());
            state.event_calls += 1;
            state.buffered_events.push(format!("tell:{cmd}@v{version}"));
            (version, vec![effect])
        };
        // Host-provided shared probes.
        let hits = self.settings.hit();
        self.outbox.push(format!("outbox:{cmd}"));
        // Named push port back into the host implementation.
        self.events.on_vm_changed(version);
        self.events.on_effects(effects);
        self.events
            .on_message(format!("plugin.tell cmd={cmd} version={version} settings_hits={hits}"));
        // Reverse direction HostUi call.
        let theme = self.host_ui.theme_name();
        self.host_ui
            .notify(format!("host_ui.notify: tell={cmd} theme={theme}"));
        self.host_ui.client_scale();
        // Logging must reach the host-installed logger (S4).
        log::info!(
            target: "probe_plugin",
            "plugin log: tell cmd={cmd} version={version} settings_hits={hits}"
        );
    }

    fn snapshot(&self) -> Arc<Snapshot> {
        let state = self.state.lock().expect("vm state lock");
        let (type_name, type_id) = type_id_debug::<Snapshot>();
        Arc::new(Snapshot {
            version: state.version,
            title: state.title.clone(),
            values: state.values.clone(),
            settings_hits: self.settings.hits(),
            outbox_items: self.outbox.len(),
            event_calls: state.event_calls,
            drop_events: drop_events(),
            settings_addr: Arc::as_ptr(&self.settings) as usize,
            outbox_addr: Arc::as_ptr(&self.outbox) as usize,
            once_addr: once_addr(),
            global_counter: global_count(),
            once_counter: once_count(),
            core_anchor_addr: core_anchor(),
            snapshot_type_id: format!("{type_name}::{type_id}"),
        })
    }

    fn version(&self) -> u64 {
        self.state.lock().expect("vm state lock").version
    }

    fn take_effects(&self) -> Vec<Effect> {
        let mut state = self.state.lock().expect("vm state lock");
        std::mem::take(&mut state.effects)
    }

    fn roundtrip_json(&self, json: String) -> String {
        let decoded: Snapshot = serde_json::from_str(&json).expect("plugin decode Snapshot");
        serde_json::to_string(&decoded).expect("plugin encode Snapshot")
    }

    fn clone_settings_handle(&self) -> Arc<SettingsProbe> {
        self.settings.clone()
    }

    fn clone_outbox_handle(&self) -> Arc<OutboxProbe> {
        self.outbox.clone()
    }

    fn adopt_drop_probe(&self, probe: Arc<DropProbe>) {
        *self.held_probe.lock().expect("held probe lock") = Some(probe);
    }

    fn release_drop_probe(&self) -> bool {
        self.held_probe
            .lock()
            .expect("held probe lock")
            .take()
            .is_some()
    }

    fn trigger_panic(&self) -> u64 {
        panic!("probe-plugin deliberate panic (S5)");
    }

    fn identities(&self) -> IdentityReport {
        let (type_name, type_id) = type_id_debug::<Snapshot>();
        IdentityReport {
            snapshot_type_name: type_name,
            snapshot_type_id: type_id,
            core_anchor_addr: core_anchor(),
            once_addr: once_addr(),
            once_counter: once_count(),
            global_counter: global_count(),
            tokio_anchor_addr: tokio_anchor(),
            kameo_anchor_type: kameo_anchor_type(),
        }
    }

    fn buffered_events(&self) -> Vec<String> {
        self.state
            .lock()
            .expect("vm state lock")
            .buffered_events
            .clone()
    }
}

// ---------------------------------------------------------------------------
// ProbeService (PortFuture with tokio inside the plugin)
// ---------------------------------------------------------------------------

struct ProbeServiceImpl {
    events: Arc<dyn ProbeEvents>,
}

impl ProbeService for ProbeServiceImpl {
    fn compute(&self, n: u64) -> PortFuture<u64> {
        let events = self.events.clone();
        Box::pin(async move {
            // Requires the host's tokio runtime context AND the same tokio dylib.
            tokio::time::sleep(Duration::from_millis(5)).await;
            tokio::task::yield_now().await;
            events.on_message(format!("service.compute n={n} (tokio sleep+yield ok)"));
            n * 2 + 1
        })
    }
}

// ---------------------------------------------------------------------------
// Panel (real gpui-kit Entity implementing base dock Panel)
// ---------------------------------------------------------------------------

struct ProbePanel {
    focus_handle: FocusHandle,
    title: SharedString,
    vm: Arc<dyn ProbeVm>,
    settings: Arc<SettingsProbe>,
}

impl ProbePanel {
    fn new(
        cx: &mut Context<Self>,
        title: String,
        vm: Arc<dyn ProbeVm>,
        settings: Arc<SettingsProbe>,
    ) -> Self {
        Self {
            focus_handle: cx.focus_handle(),
            title: title.into(),
            vm,
            settings,
        }
    }
}

impl EventEmitter<PanelEvent> for ProbePanel {}

impl Focusable for ProbePanel {
    fn focus_handle(&self, _cx: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl BasePanel for ProbePanel {
    fn panel_name(&self) -> &'static str {
        "probe-panel"
    }
}

impl Render for ProbePanel {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        PANEL_RENDER_COUNT.fetch_add(1, Ordering::SeqCst);
        let version = self.vm.version();
        let label = format!(
            "PROBE_PANEL_BODY title={} version={} settings_hits={}",
            self.title,
            version,
            self.settings.hits()
        );
        div()
            .id("probe-panel-body")
            .size_full()
            .child(label.clone())
            .test_text(label)
    }
}

struct ProbePanelFactory {
    vm: Arc<dyn ProbeVm>,
    events: Arc<dyn ProbeEvents>,
    host_ui: Arc<dyn HostUi>,
    settings: Arc<SettingsProbe>,
}

impl PanelFactory for ProbePanelFactory {
    fn build(&self, key: PanelKey, _window: &mut Window, cx: &mut App) -> BuiltPanel {
        self.settings.hit();
        self.events.on_message(format!("panel_factory.build key={}", key.name));
        self.host_ui.notify(format!("host_ui.notify: panel built {}", key.name));
        log::info!(target: "probe_plugin", "plugin panel factory build key={}", key.name);
        let title = format!("Probe: {}", key.name);
        let entity: Entity<ProbePanel> = cx.new(|cx| {
            ProbePanel::new(cx, title.clone(), self.vm.clone(), self.settings.clone())
        });
        let view: Arc<dyn PanelView> = Arc::new(entity);
        BuiltPanel { title, view }
    }

    fn gpui_identity(&self) -> (usize, String, String) {
        let (type_name, type_id) = probe_core_ui::gpui_type_fingerprint();
        (probe_core_ui::gpui_anchor_addr(), type_name, type_id)
    }
}

// ---------------------------------------------------------------------------
// C entry
// ---------------------------------------------------------------------------

#[inline(never)]
fn plugin_anchor() -> usize {
    plugin_anchor as *const () as usize
}

const PLUGIN_NAME: &[u8] = b"probe-plugin\0";
const VM_KEY: &[u8] = b"probe.vm\0";
const SERVICE_KEY: &[u8] = b"probe.service\0";
const PANEL_FACTORY_KEY: &[u8] = b"probe.panel_factory\0";

fn plugin_api_ptr() -> *const PluginApi {
    Box::into_raw(Box::new(PluginApi {
        abi_version: PROBE_ABI_VERSION,
        name: PLUGIN_NAME.as_ptr() as *const c_char,
        vm_key: VM_KEY.as_ptr() as *const c_char,
        service_key: SERVICE_KEY.as_ptr() as *const c_char,
        panel_factory_key: PANEL_FACTORY_KEY.as_ptr() as *const c_char,
        plugin_anchor: plugin_anchor(),
    })) as *const PluginApi
}

struct Registered {
    _vm: Arc<dyn ProbeVm>,
}

fn build_ports(sk: &Skeleton) -> Result<Registered, String> {
    let events = sk
        .get(PortKey::<dyn ProbeEvents>::new(probe_core::KEY_EVENTS))
        .map_err(|e| format!("events: {e}"))?;
    let host_ui = sk
        .get(PortKey::<dyn HostUi>::new(KEY_HOST_UI))
        .map_err(|e| format!("host_ui: {e}"))?;
    let settings = sk
        .get(PortKey::<SettingsProbe>::new(KEY_SETTINGS))
        .map_err(|e| format!("settings: {e}"))?;
    let outbox = sk
        .get(PortKey::<OutboxProbe>::new(KEY_OUTBOX))
        .map_err(|e| format!("outbox: {e}"))?;

    let vm: Arc<dyn ProbeVm> = Arc::new(ProbeVmImpl::new(
        events.clone(),
        host_ui.clone(),
        settings.clone(),
        outbox,
    ));
    let service: Arc<dyn ProbeService> = Arc::new(ProbeServiceImpl {
        events: events.clone(),
    });
    let factory: Arc<dyn PanelFactory> = Arc::new(ProbePanelFactory {
        vm: vm.clone(),
        events,
        host_ui,
        settings,
    });

    sk.provide(PortKey::<dyn ProbeVm>::new(KEY_VM), vm.clone())
        .map_err(|e| format!("provide vm: {e}"))?;
    sk.provide(PortKey::<dyn ProbeService>::new(KEY_SERVICE), service)
        .map_err(|e| format!("provide service: {e}"))?;
    sk.provide(PortKey::<dyn PanelFactory>::new(KEY_PANEL_FACTORY), factory)
        .map_err(|e| format!("provide panel_factory: {e}"))?;

    Ok(Registered { _vm: vm })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn probe_plugin_register(host: *const HostApi) -> *const PluginApi {
    if host.is_null() {
        return std::ptr::null();
    }
    let host = unsafe { &*host };
    if host.abi_version != PROBE_ABI_VERSION || host.skeleton.is_null() {
        return std::ptr::null();
    }
    let sk = unsafe { &*host.skeleton };
    match build_ports(sk) {
        Ok(_registered) => {
            log::info!(
                target: "probe_plugin",
                "probe_plugin_register: ok name={} core_anchor=0x{:x}",
                unsafe { CStr::from_ptr(PLUGIN_NAME.as_ptr() as *const c_char) }
                    .to_string_lossy(),
                core_anchor()
            );
            // Exercise plugin-side global bump so host can compare.
            global_bump();
            once_bump();
            DROP_EVENTS.load(Ordering::SeqCst);
            plugin_api_ptr()
        }
        Err(err) => {
            if let Some(log_fn) = host.host_log {
                let msg = format!("probe_plugin_register failed: {err}");
                unsafe { log_fn(msg.as_ptr(), msg.len()) };
            }
            std::ptr::null()
        }
    }
}

/// Extra exported symbol so nm/otool can find the plugin anchor.
#[unsafe(no_mangle)]
pub extern "C" fn probe_plugin_anchor() -> usize {
    plugin_anchor()
}
