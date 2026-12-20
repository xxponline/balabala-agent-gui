//! `core-ui`: the gpui-facing half of the contracts (`core` has no gpui).
//!
//! Defines the minimal half-erased `PanelFactory`: it takes `&mut Window` and
//! `&mut App` (so it must live in a dylib shared with gpui-kit's dylibs) and
//! returns `BuiltPanel` holding a `PanelView` created inside the plugin.

use std::sync::Arc;

use gpui_kit::base::dock::PanelView;
use gpui_kit::{App, Window};

// Single-copy façade for gpui-kit and its gpui layer.
pub use gpui_kit;
pub use probe_core;

pub use probe_core::KEY_PANEL_FACTORY;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PanelKey {
    pub name: String,
}

impl PanelKey {
    pub fn new(name: impl Into<String>) -> Self {
        Self { name: name.into() }
    }
}

pub struct BuiltPanel {
    pub title: String,
    /// `Arc<dyn gpui_base::dock::PanelView>` built in the plugin from an
    /// `Entity<ProbePanel>` (which implements `Panel + Render + Focusable`).
    pub view: Arc<dyn PanelView>,
}

/// Address of a non-generic gpui function; comparing it between host and
/// plugin proves both map the same gpui copy (inside libprobe_core_ui.dylib).
#[inline(never)]
pub fn gpui_anchor_addr() -> usize {
    gpui_kit::App::quit as *const () as usize
}

/// Type name + TypeId of a gpui type as seen from the shared core-ui dylib.
pub fn gpui_type_fingerprint() -> (String, String) {
    probe_core::type_id_debug::<gpui_kit::App>()
}

pub trait PanelFactory: Send + Sync + 'static {
    fn build(&self, key: PanelKey, window: &mut Window, cx: &mut App) -> BuiltPanel;
    /// `(gpui_anchor_addr, type_name::<App>(), TypeId::<App>)` computed on the
    /// plugin side.
    fn gpui_identity(&self) -> (usize, String, String);
}
