//! Shared contracts for the T1 dylib spike.
//!
//! Everything crossing the host/plugin boundary is either:
//! - an owned serde value (`Snapshot`, `Effect`, `IdentityReport`)
//! - a trait object behind `Arc<dyn Trait>` stored in `Skeleton` via `PortKey<T>` / `Erased<T>`
//! - a `PortFuture<T>` (std Future, no tokio types in the signature)
//! - a named push-port trait (`ProbeEvents`, `HostUi`)

use std::any::{Any, TypeId, type_name};
use std::collections::HashMap;
use std::ffi::c_void;
use std::fmt;
use std::future::Future;
use std::marker::PhantomData;
use std::pin::Pin;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};

use serde::{Deserialize, Serialize};

// Single-copy façade: host and plugin must NEVER declare these crates as direct
// dependencies; they reach them only through these re-exports so that the
// shared probe-core/probe-core-ui dylibs are the sole copy in the process.
pub use kameo;
pub use log;
pub use serde;
pub use serde_json;
pub use tokio;

// ---------------------------------------------------------------------------
// Stable key names (shared so both sides agree on diagnostics and keys).
// ---------------------------------------------------------------------------

pub const KEY_VM: &str = "probe.vm";
pub const KEY_SERVICE: &str = "probe.service";
pub const KEY_PANEL_FACTORY: &str = "probe.panel_factory";
pub const KEY_EVENTS: &str = "probe.events";
pub const KEY_HOST_UI: &str = "probe.host_ui";
pub const KEY_SETTINGS: &str = "probe.settings";
pub const KEY_OUTBOX: &str = "probe.outbox";

pub const PROBE_ABI_VERSION: u32 = 1;

// ---------------------------------------------------------------------------
// PortKey<T> / Erased<T> / Skeleton
// ---------------------------------------------------------------------------

pub type PortFuture<T> = Pin<Box<dyn Future<Output = T> + Send + 'static>>;

/// Typed port key. `T` may be `dyn Trait` (`?Sized`).
pub struct PortKey<T: ?Sized + 'static> {
    name: &'static str,
    _marker: PhantomData<fn() -> T>,
}

impl<T: ?Sized + 'static> PortKey<T> {
    pub const fn new(name: &'static str) -> Self {
        Self {
            name,
            _marker: PhantomData,
        }
    }

    pub fn name(&self) -> &'static str {
        self.name
    }

    pub fn type_id(&self) -> TypeId {
        TypeId::of::<T>()
    }

    pub fn type_name(&self) -> &'static str {
        type_name::<T>()
    }
}

impl<T: ?Sized + 'static> Copy for PortKey<T> {}
impl<T: ?Sized + 'static> Clone for PortKey<T> {
    fn clone(&self) -> Self {
        *self
    }
}
impl<T: ?Sized + 'static> fmt::Debug for PortKey<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "PortKey({}, {})", self.name, type_name::<T>())
    }
}

/// Carrier for a type-erased `Arc<T>` (including `Arc<dyn Trait>`).
///
/// Why not store `Arc<dyn Any>` directly? `Arc<dyn Trait>` is a fat pointer and
/// cannot be coerced to `Arc<dyn Any>`; wrapping the *whole* `Arc<T>` inside an
/// `Arc<dyn Any + Send + Sync>` keeps it as a sized concrete value so
/// `downcast::<Erased<T>>()` works for unsized `T` too.
pub struct Erased<T: ?Sized + Send + Sync + 'static> {
    key_name: &'static str,
    type_id: TypeId,
    type_name: &'static str,
    value: Arc<T>,
}

impl<T: ?Sized + Send + Sync + 'static> Erased<T> {
    pub fn new(key_name: &'static str, value: Arc<T>) -> Self {
        Self {
            key_name,
            type_id: TypeId::of::<T>(),
            type_name: type_name::<T>(),
            value,
        }
    }

    pub fn key_name(&self) -> &'static str {
        self.key_name
    }

    pub fn type_id(&self) -> TypeId {
        self.type_id
    }

    pub fn type_name(&self) -> &'static str {
        self.type_name
    }

    pub fn get(&self) -> Arc<T> {
        self.value.clone()
    }
}

trait PortEntry: Send + Sync {
    fn key_name(&self) -> &'static str;
    fn type_name(&self) -> &'static str;
    fn as_any(&self) -> &(dyn Any + Send + Sync);
}

impl<T: ?Sized + Send + Sync + 'static> PortEntry for Erased<T> {
    fn key_name(&self) -> &'static str {
        self.key_name
    }
    fn type_name(&self) -> &'static str {
        self.type_name
    }
    fn as_any(&self) -> &(dyn Any + Send + Sync) {
        self
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PortError {
    Missing {
        key: &'static str,
        expected_type: &'static str,
    },
    KeyIdMismatch {
        requested_key: &'static str,
        registered_key: &'static str,
        type_name: &'static str,
    },
    TypeMismatch {
        key: &'static str,
        requested_type: &'static str,
        registered_type: &'static str,
    },
    AlreadyRegistered {
        key: &'static str,
        type_name: &'static str,
    },
}

impl fmt::Display for PortError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            PortError::Missing {
                key,
                expected_type,
            } => write!(
                f,
                "missing port: key='{key}' expected_type='{expected_type}' not registered"
            ),
            PortError::KeyIdMismatch {
                requested_key,
                registered_key,
                type_name,
            } => write!(
                f,
                "key id mismatch: requested_key='{requested_key}' registered_key='{registered_key}' type='{type_name}'"
            ),
            PortError::TypeMismatch {
                key,
                requested_type,
                registered_type,
            } => write!(
                f,
                "type mismatch: key='{key}' requested_type='{requested_type}' registered_type='{registered_type}'"
            ),
            PortError::AlreadyRegistered { key, type_name } => {
                write!(f, "port already registered: key='{key}' type='{type_name}'")
            }
        }
    }
}

impl std::error::Error for PortError {}

/// Minimal registration-only port registry. Host and plugin both mutate the
/// same host-owned `Skeleton`; it is `Send + Sync` through an internal mutex.
pub struct Skeleton {
    ports: Mutex<HashMap<TypeId, Box<dyn PortEntry>>>,
}

impl Default for Skeleton {
    fn default() -> Self {
        Self::new()
    }
}

impl Skeleton {
    pub fn new() -> Self {
        Self {
            ports: Mutex::new(HashMap::new()),
        }
    }

    pub fn provide<T: ?Sized + Send + Sync + 'static>(
        &self,
        key: PortKey<T>,
        value: Arc<T>,
    ) -> Result<(), PortError> {
        let mut ports = self.ports.lock().expect("skeleton lock poisoned");
        if ports.contains_key(&TypeId::of::<T>()) {
            return Err(PortError::AlreadyRegistered {
                key: key.name(),
                type_name: type_name::<T>(),
            });
        }
        ports.insert(TypeId::of::<T>(), Box::new(Erased::new(key.name(), value)));
        Ok(())
    }

    pub fn get<T: ?Sized + Send + Sync + 'static>(
        &self,
        key: PortKey<T>,
    ) -> Result<Arc<T>, PortError> {
        let ports = self.ports.lock().expect("skeleton lock poisoned");
        let Some(entry) = ports.get(&TypeId::of::<T>()) else {
            return Err(PortError::Missing {
                key: key.name(),
                expected_type: type_name::<T>(),
            });
        };
        if entry.key_name() != key.name() {
            return Err(PortError::KeyIdMismatch {
                requested_key: key.name(),
                registered_key: entry.key_name(),
                type_name: type_name::<T>(),
            });
        }
        let Some(erased) = entry.as_any().downcast_ref::<Erased<T>>() else {
            return Err(PortError::TypeMismatch {
                key: key.name(),
                requested_type: type_name::<T>(),
                registered_type: entry.type_name(),
            });
        };
        Ok(erased.get())
    }

    /// Diagnostics for the wrong-type probe: inspect the entry registered under
    /// a concrete TypeId without knowing T.
    pub fn registered_type_name_for<T: ?Sized + 'static>(&self) -> Option<&'static str> {
        let ports = self.ports.lock().expect("skeleton lock poisoned");
        ports.get(&TypeId::of::<T>()).map(|e| e.type_name())
    }

    pub fn len(&self) -> usize {
        self.ports.lock().expect("skeleton lock poisoned").len()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

// ---------------------------------------------------------------------------
// Domain data (serde owned) + Effect
// ---------------------------------------------------------------------------

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Snapshot {
    pub version: u64,
    pub title: String,
    pub values: Vec<String>,
    pub settings_hits: u64,
    pub outbox_items: usize,
    pub event_calls: u64,
    pub drop_events: u64,
    pub settings_addr: usize,
    pub outbox_addr: usize,
    pub once_addr: usize,
    pub global_counter: u64,
    pub once_counter: u64,
    pub core_anchor_addr: usize,
    pub snapshot_type_id: String,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub enum Effect {
    Notice(String),
    Completed(String),
    OpenLanded(String),
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct IdentityReport {
    pub snapshot_type_name: String,
    pub snapshot_type_id: String,
    pub core_anchor_addr: usize,
    pub once_addr: usize,
    pub once_counter: u64,
    pub global_counter: u64,
    pub tokio_anchor_addr: usize,
    pub kameo_anchor_type: String,
}

// ---------------------------------------------------------------------------
// Shared probes / handles
// ---------------------------------------------------------------------------

#[derive(Debug, Default)]
pub struct SettingsProbe {
    pub counter: AtomicU64,
}

impl SettingsProbe {
    pub fn new() -> Self {
        Self::default()
    }
    pub fn hit(&self) -> u64 {
        self.counter.fetch_add(1, Ordering::SeqCst) + 1
    }
    pub fn hits(&self) -> u64 {
        self.counter.load(Ordering::SeqCst)
    }
}

#[derive(Debug, Default)]
pub struct OutboxProbe {
    pub items: Mutex<Vec<String>>,
}

impl OutboxProbe {
    pub fn new() -> Self {
        Self::default()
    }
    pub fn push(&self, item: impl Into<String>) {
        self.items.lock().expect("outbox lock").push(item.into());
    }
    pub fn len(&self) -> usize {
        self.items.lock().expect("outbox lock").len()
    }
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

/// Allocation/drop order probe for S5.
#[derive(Debug)]
pub struct DropProbe {
    pub id: u64,
}

impl DropProbe {
    pub fn new(id: u64) -> Self {
        Self { id }
    }
}

pub static DROP_EVENTS: AtomicU64 = AtomicU64::new(0);

impl Drop for DropProbe {
    fn drop(&mut self) {
        DROP_EVENTS.fetch_add(1, Ordering::SeqCst);
    }
}

pub fn drop_events() -> u64 {
    DROP_EVENTS.load(Ordering::SeqCst)
}

// ---------------------------------------------------------------------------
// Process-global singletons living in this dylib (S4)
// ---------------------------------------------------------------------------

pub static GLOBAL_COUNTER: AtomicU64 = AtomicU64::new(0);
pub static ONCE_COUNTER: OnceLock<Arc<AtomicU64>> = OnceLock::new();
pub static PANIC_HOOK_CALLS: AtomicU64 = AtomicU64::new(0);
/// Incremented from the plugin's `Render::render` so the host can prove the
/// plugin-created entity actually rendered (shared dylib global).
pub static PANEL_RENDER_COUNT: AtomicU64 = AtomicU64::new(0);

pub fn global_bump() -> u64 {
    GLOBAL_COUNTER.fetch_add(1, Ordering::SeqCst) + 1
}

pub fn global_count() -> u64 {
    GLOBAL_COUNTER.load(Ordering::SeqCst)
}

pub fn once_bump() -> u64 {
    let cell = ONCE_COUNTER.get_or_init(|| Arc::new(AtomicU64::new(0)));
    cell.fetch_add(1, Ordering::SeqCst) + 1
}

pub fn once_count() -> u64 {
    ONCE_COUNTER.get_or_init(|| Arc::new(AtomicU64::new(0))).load(Ordering::SeqCst)
}

pub fn once_addr() -> usize {
    Arc::as_ptr(ONCE_COUNTER.get_or_init(|| Arc::new(AtomicU64::new(0)))) as usize
}

/// Address of a non-inlined function in probe-core. Comparing this across the
/// boundary proves host and plugin call the same dylib mapping.
#[inline(never)]
pub fn core_anchor() -> usize {
    core_anchor as *const () as usize
}

/// Same idea for tokio (non-generic function pointer in the tokio dylib).
pub fn tokio_anchor() -> usize {
    // `tokio::runtime::Handle::current` is generic-free.
    tokio::runtime::Handle::current as *const () as usize
}

pub fn type_id_debug<T: ?Sized + 'static>() -> (String, String) {
    (
        type_name::<T>().to_string(),
        format!("{:?}", TypeId::of::<T>()),
    )
}

// --- kameo anchor (compile-time type reference; used for S8/otool checks) ---

pub struct ProbeAnchorActor;

impl kameo::Actor for ProbeAnchorActor {
    type Args = ();
    type Error = kameo::error::Infallible;

    fn on_start(
        _args: Self::Args,
        _actor_ref: kameo::prelude::ActorRef<Self>,
    ) -> impl std::future::Future<Output = Result<Self, Self::Error>> + Send {
        async { Ok(ProbeAnchorActor) }
    }
}

pub fn kameo_anchor_type() -> String {
    type_name::<kameo::prelude::ActorRef<ProbeAnchorActor>>().to_string()
}

// ---------------------------------------------------------------------------
// Ports (push traits + futures)
// ---------------------------------------------------------------------------

pub trait ProbeEvents: Send + Sync + 'static {
    fn on_vm_changed(&self, version: u64);
    fn on_effects(&self, effects: Vec<Effect>);
    fn on_message(&self, msg: String);
}

pub trait HostUi: Send + Sync + 'static {
    fn client_scale(&self) -> f64;
    fn theme_name(&self) -> String;
    fn notify(&self, msg: String);
}

pub trait ProbeVm: Send + Sync + 'static {
    fn tell(&self, cmd: String);
    fn snapshot(&self) -> Arc<Snapshot>;
    fn version(&self) -> u64;
    fn take_effects(&self) -> Vec<Effect>;
    fn roundtrip_json(&self, json: String) -> String;
    fn clone_settings_handle(&self) -> Arc<SettingsProbe>;
    fn clone_outbox_handle(&self) -> Arc<OutboxProbe>;
    fn adopt_drop_probe(&self, probe: Arc<DropProbe>);
    fn release_drop_probe(&self) -> bool;
    fn trigger_panic(&self) -> u64;
    fn identities(&self) -> IdentityReport;
    fn buffered_events(&self) -> Vec<String>;
}

pub trait ProbeService: Send + Sync + 'static {
    fn compute(&self, n: u64) -> PortFuture<u64>;
}

// ---------------------------------------------------------------------------
// C entry ABI (host -> plugin register)
// ---------------------------------------------------------------------------

/// Minimal host-provided table. `skeleton` points at the host-owned
/// `probe_core::Skeleton` (shared through the same probe-core dylib); the
/// plugin registers/fetches typed ports through its Rust API.
#[repr(C)]
pub struct HostApi {
    pub abi_version: u32,
    pub skeleton: *const Skeleton,
    /// Optional host log sink callback (used for entry diagnostics).
    pub host_log: Option<unsafe extern "C" fn(ptr: *const u8, len: usize)>,
}

/// Minimal plugin-provided table returned by `probe_plugin_register`.
#[repr(C)]
pub struct PluginApi {
    pub abi_version: u32,
    pub name: *const std::os::raw::c_char,
    pub vm_key: *const std::os::raw::c_char,
    pub service_key: *const std::os::raw::c_char,
    pub panel_factory_key: *const std::os::raw::c_char,
    pub plugin_anchor: usize,
}

pub type ProbePluginRegisterFn =
    unsafe extern "C" fn(host: *const HostApi) -> *const PluginApi;

#[inline(never)]
pub fn plugin_anchor_stub() -> usize {
    plugin_anchor_stub as *const () as usize
}

// Keep `c_void` referenced for the HostApi documentation/ABI shape.
pub type RawCtx = *mut c_void;
