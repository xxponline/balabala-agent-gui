//! testkit — 端口 fake 实现集合（阶段 C task 5.2）。
//!
//! 全部 fake 记录调用、可设快照/版本/效果队列，供子系统与宿主测试复用
//! （不依赖 gpui 类型）。

use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use app_core::contract::agent::CtrlOp;
use app_core::contract::agent::{
    AgentEvents, Effect as AgentEffect, SessionsVm, TemplateDraft, TemplateId, TemplatesSnapshot,
};
use app_core::contract::asset::{AssetRegistration, AssetVm, Effect as AssetEffect, TreeSnapshot};
use app_core::contract::cpp::{CppVm, Effect as CppEffect, IndexSnapshot as CppIndexSnapshot};
use app_core::contract::detail::{DetailSnapshot, DetailVm, Effect as DetailEffect};
use app_core::contract::host_ui::HostUiPort;
use app_core::contract::lua::{
    Effect as LuaEffect, IndexSnapshot as LuaIndexSnapshot, LuaVm, SymbolHit as LuaSymbolHit,
};
use app_core::contract::missive::{Effect as MissiveEffect, MissiveSnapshot, MissiveVm, OpResult};
use app_core::contract::tabs::TabsPort;
use app_core::contract::workspace::{
    ActionInvoke, Effect as WorkspaceEffect, SidebarSnapshot, WorkspaceSnapshot, WorkspaceVm,
};
use app_core::vocab::{
    OpenObject, PanelKey, PanelKind, SessionId, SessionLocation, SessionView, Slot,
};

// ---------- 宿主端口 fakes ----------

#[derive(Default)]
pub struct RecordingHostUi {
    open: Mutex<HashSet<Slot>>,
    calls: Mutex<Vec<String>>,
}

impl RecordingHostUi {
    pub fn set_open(&self, slot: Slot, open: bool) {
        let mut set = self.open.lock().unwrap();
        if open {
            set.insert(slot);
        } else {
            set.remove(&slot);
        }
    }
    pub fn calls(&self) -> Vec<String> {
        self.calls.lock().unwrap().clone()
    }
}

impl HostUiPort for RecordingHostUi {
    fn is_slot_open(&self, slot: Slot) -> bool {
        self.open.lock().unwrap().contains(&slot)
    }
    fn focus_active_center(&self) {
        self.calls.lock().unwrap().push("focus".into());
    }
    fn close_dock(&self, slot: Slot) {
        self.calls.lock().unwrap().push(format!("close:{slot:?}"));
    }
}

#[derive(Default)]
pub struct RecordingTabs {
    pub fail: AtomicBool,
    calls: Mutex<Vec<String>>,
}

impl RecordingTabs {
    pub fn calls(&self) -> Vec<String> {
        self.calls.lock().unwrap().clone()
    }
    pub fn take_calls(&self) -> Vec<String> {
        std::mem::take(&mut *self.calls.lock().unwrap())
    }
}

impl TabsPort for RecordingTabs {
    fn open_tab(&self, kind: PanelKind, key: String) -> bool {
        self.calls
            .lock()
            .unwrap()
            .push(format!("open_tab:{kind:?}:{key}"));
        !self.fail.load(Ordering::Relaxed)
    }
    fn open_object(&self, obj: OpenObject) -> bool {
        self.calls
            .lock()
            .unwrap()
            .push(format!("open_object:{}", obj.path.display()));
        !self.fail.load(Ordering::Relaxed)
    }
    fn close_tab(&self, key: &PanelKey) -> bool {
        self.calls
            .lock()
            .unwrap()
            .push(format!("close_tab:{:?}:{}", key.kind, key.key));
        !self.fail.load(Ordering::Relaxed)
    }
}

// ---------- WorkspaceVm fake ----------

pub struct FakeWorkspaceVm {
    pub snapshot: Mutex<Arc<WorkspaceSnapshot>>,
    pub sidebar: Mutex<Option<SidebarSnapshot>>,
    pub version: AtomicU64,
    pub effects: Mutex<Vec<WorkspaceEffect>>,
    pub calls: Mutex<Vec<String>>,
}

impl Default for FakeWorkspaceVm {
    fn default() -> Self {
        Self {
            snapshot: Mutex::new(Arc::new(WorkspaceSnapshot::default())),
            sidebar: Mutex::new(None),
            version: AtomicU64::new(0),
            effects: Mutex::new(Vec::new()),
            calls: Mutex::new(Vec::new()),
        }
    }
}

impl FakeWorkspaceVm {
    pub fn set_snapshot(&self, snap: WorkspaceSnapshot) {
        *self.snapshot.lock().unwrap() = Arc::new(snap);
    }
    pub fn push_effect(&self, effect: WorkspaceEffect) {
        self.effects.lock().unwrap().push(effect);
    }
    pub fn calls(&self) -> Vec<String> {
        self.calls.lock().unwrap().clone()
    }
}

impl WorkspaceVm for FakeWorkspaceVm {
    fn snapshot(&self) -> Arc<WorkspaceSnapshot> {
        self.snapshot.lock().unwrap().clone()
    }
    fn sidebar_snapshot(&self) -> Option<SidebarSnapshot> {
        self.sidebar.lock().unwrap().clone()
    }
    fn version(&self) -> u64 {
        self.version.load(Ordering::Relaxed)
    }
    fn take_effects(&self) -> Vec<WorkspaceEffect> {
        std::mem::take(&mut *self.effects.lock().unwrap())
    }
    fn open(&self, path: PathBuf) -> bool {
        self.calls
            .lock()
            .unwrap()
            .push(format!("open:{}", path.display()));
        true
    }
    fn op(&self, invoke: ActionInvoke, label: String) -> bool {
        self.calls.lock().unwrap().push(format!(
            "op:{}:{}:{label}",
            invoke.action_id,
            invoke.node.unwrap_or_default()
        ));
        true
    }
    fn sessions(&self, _view: SessionView) -> bool {
        true
    }
    fn collapse_solution(&self, id: String, on: bool) -> bool {
        self.calls
            .lock()
            .unwrap()
            .push(format!("collapse_solution:{id}:{on}"));
        true
    }
    fn collapse_project(&self, root: PathBuf, on: bool) -> bool {
        self.calls
            .lock()
            .unwrap()
            .push(format!("collapse_project:{}:{on}", root.display()));
        true
    }
    fn form_start(&self) -> bool {
        true
    }
    fn form_fail(&self, text: String) -> bool {
        self.calls.lock().unwrap().push(format!("form_fail:{text}"));
        true
    }
    fn form_ok(&self) -> bool {
        true
    }
    fn form_clear_error(&self) -> bool {
        true
    }
    fn consume_successes(&self, _ids: &[String]) -> bool {
        true
    }
    fn reject(&self, text: String) -> bool {
        self.calls.lock().unwrap().push(format!("reject:{text}"));
        true
    }
}

// ---------- SessionsVm fake ----------

#[derive(Default)]
pub struct FakeSessionsVm {
    pub version: AtomicU64,
    pub view: Mutex<Option<Arc<SessionView>>>,
    pub templates: Mutex<Option<TemplatesSnapshot>>,
    pub effects: Mutex<Vec<AgentEffect>>,
    pub calls: Mutex<Vec<String>>,
}

impl FakeSessionsVm {
    pub fn set_view(&self, view: SessionView) {
        *self.view.lock().unwrap() = Some(Arc::new(view));
    }
    pub fn set_templates(&self, snap: TemplatesSnapshot) {
        *self.templates.lock().unwrap() = Some(snap);
    }
    pub fn push_effect(&self, effect: AgentEffect) {
        self.effects.lock().unwrap().push(effect);
    }
    pub fn calls(&self) -> Vec<String> {
        self.calls.lock().unwrap().clone()
    }
}

impl SessionsVm for FakeSessionsVm {
    fn version(&self) -> u64 {
        self.version.load(Ordering::Relaxed)
    }
    fn sessions_view(&self) -> Option<Arc<SessionView>> {
        self.view.lock().unwrap().clone()
    }
    fn templates_snapshot(&self) -> Option<TemplatesSnapshot> {
        self.templates.lock().unwrap().clone()
    }
    fn watch(&self, _subscriber: Arc<dyn AgentEvents>) -> bool {
        true
    }
    fn take_effects(&self) -> Vec<AgentEffect> {
        std::mem::take(&mut *self.effects.lock().unwrap())
    }
    fn select(&self, id: SessionId) -> bool {
        self.calls.lock().unwrap().push(format!("select:{id:?}"));
        true
    }
    fn begin_create(&self, location: SessionLocation) -> bool {
        self.calls
            .lock()
            .unwrap()
            .push(format!("create:{location:?}"));
        true
    }
    fn bind_workspace(&self, dir: PathBuf) -> bool {
        self.calls
            .lock()
            .unwrap()
            .push(format!("bind_workspace:{}", dir.display()));
        true
    }
    fn save_template(&self, draft: TemplateDraft) -> bool {
        self.calls
            .lock()
            .unwrap()
            .push(format!("save_template:{}", draft.name));
        true
    }
    fn delete_template(&self, id: TemplateId) -> bool {
        self.calls
            .lock()
            .unwrap()
            .push(format!("delete_template:{}", id.0));
        true
    }
    fn close(&self, id: SessionId) -> bool {
        self.calls.lock().unwrap().push(format!("close:{id:?}"));
        true
    }
    fn close_silent(&self, id: SessionId) -> bool {
        self.close(id)
    }
    fn quit(&self, id: SessionId) -> bool {
        self.calls.lock().unwrap().push(format!("quit:{id:?}"));
        true
    }
    fn rename_prompt(&self, id: SessionId) -> bool {
        self.calls.lock().unwrap().push(format!("rename:{id:?}"));
        true
    }
    fn ask_idle(&self, id: SessionId) -> bool {
        self.calls.lock().unwrap().push(format!("ask_idle:{id:?}"));
        true
    }
    fn finish_mount(&self, _id: SessionId) -> bool {
        true
    }
    fn wants_submit(&self) -> Vec<SessionId> {
        Vec::new()
    }
    fn take_successes(&self) -> Vec<CtrlOp> {
        Vec::new()
    }
    fn take_idle_for_close(&self) -> Option<(SessionId, Option<bool>)> {
        None
    }
    fn take_pending_select(&self) -> Option<SessionId> {
        None
    }
}

// ---------- AssetVm fake ----------

#[derive(Default)]
pub struct FakeAssetVm {
    pub snapshot: Mutex<Option<TreeSnapshot>>,
    pub version: AtomicU64,
    pub effects: Mutex<Vec<AssetEffect>>,
    pub calls: Mutex<Vec<String>>,
}

impl FakeAssetVm {
    pub fn calls(&self) -> Vec<String> {
        self.calls.lock().unwrap().clone()
    }
}

impl AssetVm for FakeAssetVm {
    fn version(&self) -> u64 {
        self.version.load(Ordering::Relaxed)
    }
    fn view(&self) -> Option<TreeSnapshot> {
        self.snapshot.lock().unwrap().clone()
    }
    fn take_effects(&self) -> Vec<AssetEffect> {
        std::mem::take(&mut *self.effects.lock().unwrap())
    }
    fn register(&self, reg: AssetRegistration) -> bool {
        self.calls
            .lock()
            .unwrap()
            .push(format!("register:{}", reg.workspace_dir.display()));
        true
    }
    fn refresh(&self) -> bool {
        self.calls.lock().unwrap().push("refresh".into());
        true
    }
    fn action(&self, node: Option<String>, action_id: String) -> bool {
        self.calls
            .lock()
            .unwrap()
            .push(format!("action:{}:{action_id}", node.unwrap_or_default()));
        true
    }
}

// ---------- MissiveVm fake ----------

#[derive(Default)]
pub struct FakeMissiveVm {
    pub snapshot: Mutex<Option<MissiveSnapshot>>,
    pub version: AtomicU64,
    pub effects: Mutex<Vec<MissiveEffect>>,
    pub result: Mutex<Option<(u64, OpResult)>>,
    pub calls: Mutex<Vec<String>>,
}

impl MissiveVm for FakeMissiveVm {
    fn version(&self) -> u64 {
        self.version.load(Ordering::Relaxed)
    }
    fn view(&self) -> Option<MissiveSnapshot> {
        self.snapshot.lock().unwrap().clone()
    }
    fn debug_result(&self) -> Option<(u64, OpResult)> {
        self.result.lock().unwrap().clone()
    }
    fn bind_workspace(&self, dir: PathBuf) -> bool {
        self.calls
            .lock()
            .unwrap()
            .push(format!("bind_workspace:{}", dir.display()));
        true
    }
    fn debug_op(&self, op: app_core::contract::missive::ParsedRequest) -> bool {
        self.calls.lock().unwrap().push(format!("debug_op:{op:?}"));
        true
    }
    fn begin_forward(&self, id: i64) -> bool {
        self.calls.lock().unwrap().push(format!("forward:{id}"));
        true
    }
    fn complete(&self, id: i64) -> bool {
        self.calls.lock().unwrap().push(format!("complete:{id}"));
        true
    }
}

// ---------- DetailVm fake ----------

#[derive(Default)]
pub struct FakeDetailVm {
    pub snapshot: Mutex<Option<Arc<DetailSnapshot>>>,
    pub version: AtomicU64,
    pub effects: Mutex<Vec<DetailEffect>>,
    pub calls: Mutex<Vec<String>>,
}

impl FakeDetailVm {
    pub fn calls(&self) -> Vec<String> {
        self.calls.lock().unwrap().clone()
    }
}

impl DetailVm for FakeDetailVm {
    fn snapshot(&self) -> Option<Arc<DetailSnapshot>> {
        self.snapshot.lock().unwrap().clone()
    }
    fn version(&self) -> u64 {
        self.version.load(Ordering::Relaxed)
    }
    fn open(&self, path: PathBuf) {
        self.calls
            .lock()
            .unwrap()
            .push(format!("open:{}", path.display()));
    }
    fn open_missive(&self, anchor: i64) {
        self.calls
            .lock()
            .unwrap()
            .push(format!("open_missive:{anchor}"));
    }
    fn close_missive(&self, anchor: i64) {
        self.calls
            .lock()
            .unwrap()
            .push(format!("close_missive:{anchor}"));
    }
    fn answer(&self, id: i64, text: String) {
        self.calls
            .lock()
            .unwrap()
            .push(format!("answer:{id}:{text}"));
    }
    fn reload(&self, path: PathBuf) {
        self.calls
            .lock()
            .unwrap()
            .push(format!("reload:{}", path.display()));
    }
    fn close(&self, path: PathBuf) {
        self.calls
            .lock()
            .unwrap()
            .push(format!("close:{}", path.display()));
    }
    fn take_effects(&self) -> Vec<DetailEffect> {
        std::mem::take(&mut *self.effects.lock().unwrap())
    }
}

// ---------- LuaVm / CppVm fakes ----------

#[derive(Default)]
pub struct FakeLuaVm {
    pub snapshot: Mutex<Option<LuaIndexSnapshot>>,
    pub hits: Mutex<Option<(String, Vec<LuaSymbolHit>)>>,
    pub version: AtomicU64,
    pub effects: Mutex<Vec<LuaEffect>>,
    pub calls: Mutex<Vec<String>>,
}

impl FakeLuaVm {
    pub fn calls(&self) -> Vec<String> {
        self.calls.lock().unwrap().clone()
    }
}

impl LuaVm for FakeLuaVm {
    fn version(&self) -> u64 {
        self.version.load(Ordering::Relaxed)
    }
    fn view(&self) -> Option<LuaIndexSnapshot> {
        self.snapshot.lock().unwrap().clone()
    }
    fn hits(&self) -> Option<(String, Vec<LuaSymbolHit>)> {
        self.hits.lock().unwrap().clone()
    }
    fn take_effects(&self) -> Vec<LuaEffect> {
        std::mem::take(&mut *self.effects.lock().unwrap())
    }
    fn set_roots(&self, roots: Vec<PathBuf>) -> bool {
        self.calls
            .lock()
            .unwrap()
            .push(format!("set_roots:{roots:?}"));
        true
    }
    fn search(&self, query: String) -> bool {
        self.calls.lock().unwrap().push(format!("search:{query}"));
        true
    }
}

#[derive(Default)]
pub struct FakeCppVm {
    pub snapshot: Mutex<Option<CppIndexSnapshot>>,
    pub hits: Mutex<Option<(String, Vec<app_core::contract::cpp::SymbolHit>)>>,
    pub version: AtomicU64,
    pub effects: Mutex<Vec<CppEffect>>,
    pub calls: Mutex<Vec<String>>,
}

impl FakeCppVm {
    pub fn calls(&self) -> Vec<String> {
        self.calls.lock().unwrap().clone()
    }
}

impl CppVm for FakeCppVm {
    fn version(&self) -> u64 {
        self.version.load(Ordering::Relaxed)
    }
    fn view(&self) -> Option<CppIndexSnapshot> {
        self.snapshot.lock().unwrap().clone()
    }
    fn hits(&self) -> Option<(String, Vec<app_core::contract::cpp::SymbolHit>)> {
        self.hits.lock().unwrap().clone()
    }
    fn take_effects(&self) -> Vec<CppEffect> {
        std::mem::take(&mut *self.effects.lock().unwrap())
    }
    fn set_roots(&self, roots: Vec<PathBuf>, workspace_dir: Option<PathBuf>) -> bool {
        self.calls
            .lock()
            .unwrap()
            .push(format!("set_roots:{roots:?}:{workspace_dir:?}"));
        true
    }
    fn search(&self, query: String) -> bool {
        self.calls.lock().unwrap().push(format!("search:{query}"));
        true
    }
    fn set_clangd_path(&self, workspace_dir: PathBuf, clangd_dir: PathBuf) -> bool {
        self.calls.lock().unwrap().push(format!(
            "set_clangd_path:{}:{}",
            workspace_dir.display(),
            clangd_dir.display()
        ));
        true
    }
    fn watch(&self, workspace_dir: Option<PathBuf>) -> bool {
        self.calls
            .lock()
            .unwrap()
            .push(format!("watch:{workspace_dir:?}"));
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fakes_record_calls_and_effects() {
        let ui = RecordingHostUi::default();
        ui.set_open(Slot::Right, true);
        assert!(ui.is_slot_open(Slot::Right));
        ui.focus_active_center();
        ui.close_dock(Slot::Right);
        assert_eq!(ui.calls(), vec!["focus", "close:Right"]);

        let tabs = RecordingTabs::default();
        assert!(tabs.open_tab(PanelKind::Console, "main".into()));
        assert!(tabs.close_tab(&PanelKey::new(PanelKind::Console, "main")));
        assert_eq!(tabs.calls().len(), 2);

        let ws = FakeWorkspaceVm::default();
        ws.push_effect(WorkspaceEffect::Fatal("x".into()));
        assert_eq!(ws.take_effects().len(), 1);
        ws.collapse_project(PathBuf::from("/p"), true);
        assert!(
            ws.calls()
                .iter()
                .any(|c| c.starts_with("collapse_project:"))
        );

        let sessions = FakeSessionsVm::default();
        sessions.select(SessionId(7));
        assert!(
            sessions
                .calls()
                .contains(&format!("select:{:?}", SessionId(7)))
        );

        let asset = FakeAssetVm::default();
        asset.refresh();
        assert_eq!(asset.calls(), vec!["refresh"]);

        let detail = FakeDetailVm::default();
        detail.open(PathBuf::from("/a.rs"));
        assert_eq!(detail.calls(), vec!["open:/a.rs"]);

        let lua = FakeLuaVm::default();
        lua.search("x".into());
        assert_eq!(lua.calls(), vec!["search:x"]);

        let cpp = FakeCppVm::default();
        cpp.watch(None);
        assert_eq!(cpp.calls(), vec!["watch:None"]);
    }
}
