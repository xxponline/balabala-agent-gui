//! `TabSurface` —— 每槽一个对齐面 (task 3.4/3.5, design D8/D19/D20/D22)。
//!
//! 分工 (D8/D20 的壳侧兑现):
//! - **账本唯一在 VM**: 开合签先写 `TabsVM` 成员, 本面只把"该有哪些"
//!   与 PaneTree 现场对差, dumb apply 执行库公开操作 (`add_panel_view` /
//!   摘除闭包 / `select_panel`; `move_panel` 不经对齐 —— 位次归树);
//! - **回边只有一条** (D20): `DockEvent::LayoutChanged` → 重读本槽树 →
//!   `TabsVM::reconcile` 对差回写 (幂等; 正向增删触发的二次对差零变化
//!   —— 历史递归坑的解, D20 后回边唯一仍保留);
//! - **位置不在 VM**: 新签走库默认 (当前组尾插 + activate), 用户拖拽
//!   换位后对齐只看成员集, 不会把签搬回去;
//! - **焦点边沿触发** (D22): `applied_active` 是本 surface 的位 (非 VM
//!   状态), 仅当树 active **翻转**时交焦一次 —— 无关对齐不抢焦。
//!
//! 野签纪律: 树上经 site 映射不出 `TabKey` 的面板 (左槽固定
//! workspace-overview、布局恢复带入的外部签) 对 plan/reconcile 都**不可
//! 见** —— 既不被摘, 也不会被重复插。
//!
//! `remove_panel` 的 typed 墙: 库签名只吃 `Entity<P: Panel>` (具体
//! 类型; 擦除后不可恢复 —— gpui-component panel.rs 的 `of` 注释自陈)。
//! 建面器在类型还在场时捕获**摘除闭包**, site 存 `Rc<dyn Fn>`, apply
//! 的 remove 臂绕开类型系统。

use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;

/// 摘除闭包（typed 摘除动作；`BuiltPanel.remove` / `SiteEntry.remove` 同型）。
pub type RemoveFn = Rc<dyn Fn(&mut DockArea, &mut Window, &mut Context<DockArea>)>;
/// 交焦闭包（`BuiltPanel.focus` / `SiteEntry.focus` 同型）。
pub type FocusFn = Rc<dyn Fn(&mut Window, &mut App)>;

use gpui::gpui_kit::base::dock::layout::PaneRef;
use gpui::gpui_kit::base::dock::{DockArea, DockEvent, PanelId, PanelView};
use gpui::gpui_kit::component::dock::DockPlacement;
use gpui::gpui_kit::{App, Context, Entity, Subscription, WeakEntity, Window};

use crate::vm::tabs::{plan, Slot, TabEdit, TabKey, TabsVM};

use crate::app::TerminalApp;
use crate::view::center::registry::TabRegistry;

/// 槽位映射: VM 的 `Slot` 与库的 `DockPlacement` 一对一 (D19)。
/// `From` impl 受孤儿规则压制 (两边类型都不归主 crate), 留壳侧函数。
pub fn placement_of(slot: Slot) -> DockPlacement {
    match slot {
        Slot::Center => DockPlacement::Center,
        Slot::Left => DockPlacement::Left,
        Slot::Bottom => DockPlacement::Bottom,
        Slot::Right => DockPlacement::Right,
    }
}

/// 启动期常驻实体 (pinned/boot 族的建面源)。换底后的 console 面板经
/// [`TabSurface::rebind`] 重绑, 不经此。
#[derive(Clone)]
pub struct BootViews {
    pub console: Entity<crate::view::console_surface::ConsoleSurface>,
    pub asset: Entity<asset_subsystem::view::AssetOverview>,
    pub missives: Entity<missive_subsystem::panel::MissivesPanel>,
}

/// 建面器产物: 视图 + typed 摘除闭包 + 交焦闭包。
pub struct BuiltPanel {
    pub view: Arc<dyn PanelView>,
    pub remove: RemoveFn,
    pub focus: Option<FocusFn>,
    /// 数据变更重绘通道 (替代今天 `notify_panels` 里逐 Entity 手写:
    /// 签在 site 在场即被 notify, 关签自动消失, 无陈句柄)。
    pub notify: Rc<dyn Fn(&mut App)>,
}

impl BuiltPanel {
    /// 常规实体面板 (P: 组件层 Panel —— `remove_panel`/`focus_handle`
    /// 都从具体 `Entity<P>` 现搭)。
    pub fn of<P>(panel: Entity<P>) -> Self
    where
        P: gpui::gpui_kit::component::dock::Panel + 'static,
    {
        let view = gpui::gpui_kit::component::dock::panel_handle(panel.clone());
        let for_remove = panel.clone();
        let remove: RemoveFn =
            Rc::new(move |area: &mut DockArea, window: &mut Window, cx| {
                area.remove_panel(for_remove.clone(), window, cx);
            });
        // 交焦走**视图面** handle (`Arc<dyn PanelView>::focus_handle`) —
        // 与旧 `area.panel(id).map(|p| p.focus_handle(cx))` 逐字同路径。
        // 实体默认 Focusable handle 不等价: 面板可覆写为内层视图 handle
        // (DebugSectionPanel/SettingsPanel 皆然 —— 测试钉的就是它)。
        let for_focus = view.clone();
        let focus: Option<FocusFn> = Some(Rc::new(
            move |window: &mut Window, cx: &mut App| {
                let handle = for_focus.focus_handle(cx);
                handle.focus(window, cx);
            },
        ));
        let for_notify = panel.clone();
        let notify: Rc<dyn Fn(&mut App)> = Rc::new(move |cx: &mut App| {
            for_notify.update(cx, |_, cx| cx.notify());
        });
        Self {
            view,
            remove,
            focus,
            notify,
        }
    }
}

/// site 表条目: 账本键 → 现场句柄。
pub(crate) struct SiteEntry {
    panel_id: PanelId,
    remove: RemoveFn,
    focus: Option<FocusFn>,
    notify: Rc<dyn Fn(&mut App)>,
}

/// 每槽对齐面 (Center/Left/Right 各一; Bottom 无族不建, D19)。
pub struct TabSurface {
    pub(crate) slot: Slot,
    pub(crate) dock: Entity<DockArea>,
    pub(crate) tabs: Entity<TabsVM>,
    pub(crate) app: WeakEntity<TerminalApp>,
    pub(crate) registry: Arc<TabRegistry>,
    pub(crate) boot: BootViews,
    /// 构造期域句柄 (spec R2) —— registry 的静态 `build` 跑在 TerminalApp
    /// 的 update 租约内、读不到 app, 面板句柄由此下发。
    pub(crate) handles: crate::vm::handles::DomainHandles,
    /// 键 → 现场 (判重在账本, 这里只是句柄位 —— 3.5 摘掉五张 dedup 表
    /// 后, "已有签"的全部信息 = 账本成员 + 本表)。
    pub(crate) site: HashMap<TabKey, SiteEntry>,
    /// 反查: 树 PanelId → 账本键 (映射不出 = 野签, 对齐不可见)。
    by_panel: HashMap<PanelId, TabKey>,
    /// D22 已应用位。
    applied_active: Option<TabKey>,
    _subs: Vec<Subscription>,
}

impl TabSurface {
    #[allow(clippy::too_many_arguments)] // 九件装配事实一次性下发 (D8: 构造期域句柄面)
    pub fn new(
        slot: Slot,
        dock: Entity<DockArea>,
        tabs: Entity<TabsVM>,
        app: WeakEntity<TerminalApp>,
        registry: Arc<TabRegistry>,
        boot: BootViews,
        handles: crate::vm::handles::DomainHandles,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let mut this = Self {
            slot,
            dock: dock.clone(),
            tabs: tabs.clone(),
            app,
            registry,
            boot,
            handles,
            site: HashMap::new(),
            by_panel: HashMap::new(),
            applied_active: None,
            _subs: Vec::new(),
        };
        // D22 基线在**构造点**采 (boot 树已就位): 首见不交焦。挪到首次
        // align 才采会吞掉"boot 后第一次真开签"的翻转 (接线当天实测)。
        this.applied_active = this.active_key(cx);
        // 账本变动 → 对齐 (D19: 三格共订阅一实体; 无关槽差集空零动作)
        this._subs.push(cx.observe_in(&tabs, window, |this, _, window, cx| {
            this.align(window, cx);
        }));
        // D20 唯一回边
        this._subs.push(cx.subscribe_in(&dock, window, |this, _, ev, window, cx| {
            if matches!(ev, DockEvent::LayoutChanged) {
                this.note_layout(window, cx);
            }
        }));
        this
    }

    /// 装配期钉位: 启动已入树的面板登记 site 双表 + 补写账本成员。
    pub fn seed(&mut self, key: TabKey, built: BuiltPanel, cx: &mut Context<Self>) {
        let panel_id = self.install_site(&key, &built, cx);
        let slot = self.slot;
        self.tabs.update(cx, |vm, _| {
            vm.open(slot, key);
        });
        let _ = panel_id;
    }

    /// 换底重绑 (console swap, task 2.4 现场): 同一成员键背后的面板
    /// 实体被整体置换 (`set_center` 换代) —— site 双表跟换句柄, 账本
    /// 不动; 否则 plan 视该键缺席会把旧底插回去 (与换底打架)。
    /// 旧面板已被 `set_center` 连树端掉, **不再执行旧摘除闭包**。
    pub fn rebind(&mut self, key: TabKey, built: BuiltPanel, cx: &mut Context<Self>) {
        if let Some(old) = self.site.get(&key) {
            self.by_panel.remove(&old.panel_id);
        }
        self.install_site(&key, &built, cx);
    }

    fn install_site(&mut self, key: &TabKey, built: &BuiltPanel, cx: &mut Context<Self>) -> PanelId {
        let panel_id = built.view.panel_id(cx);
        self.site.insert(
            key.clone(),
            SiteEntry {
                panel_id,
                remove: built.remove.clone(),
                focus: built.focus.clone(),
                notify: built.notify.clone(),
            },
        );
        self.by_panel.insert(panel_id, key.clone());
        panel_id
    }

    /// 本槽现场成员集 (树内 PanelId ∩ site 认知)。
    pub fn present_keys(&self, cx: &App) -> Vec<TabKey> {
        let area = self.dock.read(cx);
        let Some(tree) = area.layout(placement_of(self.slot)) else {
            return Vec::new();
        };
        let mut ids = Vec::new();
        // PaneRef 只有 Split/Tabs 两形 (gpui-base layout/node.rs:57) —
        // 单面板亦为 Tabs 组 (panels=[x]), 无独立 Panel 变体。
        tree.root().walk(&mut |node| {
            if let PaneRef::Tabs { panels, .. } = node.kind() {
                ids.extend(panels.iter().copied());
            }
        });
        let mut out: Vec<TabKey> = ids
            .iter()
            .filter_map(|id| self.by_panel.get(id).cloned())
            .collect();
        out.sort_by(|a, b| a.key.cmp(&b.key));
        out.dedup();
        out
    }

    /// 正对齐: plan → dumb apply → 焦点边沿。
    pub fn align(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let members = self.tabs.read(cx).members(self.slot);
        let present = self.present_keys(cx);
        let edits = plan(&members, &present);
        if !edits.is_empty() {
            let dock = self.dock.clone();
            for edit in edits {
                match edit {
                    TabEdit::Remove(key) => {
                        if let Some(entry) = self.site.remove(&key) {
                            self.by_panel.remove(&entry.panel_id);
                            dock.update(cx, |area, cx| {
                                (entry.remove)(area, window, cx);
                            });
                        }
                    }
                    TabEdit::Add(key) => {
                        let Some(meta) = self.registry.meta(key.kind).map(|m| m.build) else {
                            continue;
                        };
                        let Some(built) = meta(self, &key, window, cx) else {
                            continue;
                        };
                        let view = built.view.clone();
                        self.install_site(&key, &built, cx);
                        dock.update(cx, |area, cx| {
                            area.add_panel_view(view, placement_of(self.slot), None, window, cx);
                        });
                    }
                }
            }
        }
        self.focus_edge(window, cx);
    }

    /// 回边 (D20): 树 → 账本对差回写 + site 清残 + 焦点边沿。
    fn note_layout(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // 槽整体收起 (toggle_dock) / 窗口拆除中: 树缺席 ≠ 成员清零 ——
        // 跳过回写, 否则误摘全槽 (center-tabs: 拖拽换位不被改回的同族坑)。
        let area = self.dock.read(cx);
        // 中槽是根区 (不在 `docks` 折叠表里, is_dock_open(Center) 恒
        // false —— gpui-base dock_area.rs:293 只查 docks map), 判"缺席"
        // 只能以树为准; 左/右/底才有折叠门。
        let open =
            matches!(self.slot, Slot::Center) || area.is_dock_open(placement_of(self.slot));
        let has_tree = area.layout(placement_of(self.slot)).is_some();
        if !(open && has_tree) {
            return;
        }
        let keys = self.present_keys(cx);
        self.tabs.update(cx, |vm, _| {
            vm.reconcile(self.slot, &keys);
        });
        // 决议 #3（账本单一回边的落点, task 4.4）: File 族键离场 → Tell
        // detail-content 撤内容/停听/取消在途读; MissiveChain 族键离场 →
        // 撤链 entry（关签即丢, add-missive-chain-detail）。拖拽换位不改
        // 成员集 ⇒ 不触发; 只有真关签/整体置换缺席才走此臂（D20 语义原样）。
        let removed: Vec<TabKey> = self
            .site
            .keys()
            .filter(|k| {
                matches!(
                    k.kind,
                    crate::vm::tabs::TabKind::File | crate::vm::tabs::TabKind::MissiveChain
                ) && !keys.contains(k)
            })
            .cloned()
            .collect();
        if !removed.is_empty()
            && let Some(detail) = self.handles.detail.clone()
        {
            for key in removed {
                match key.kind {
                    crate::vm::tabs::TabKind::File => {
                        detail.close(std::path::PathBuf::from(&key.key));
                    }
                    crate::vm::tabs::TabKind::MissiveChain => {
                        if let Ok(anchor) = key.key.parse::<i64>() {
                            detail.close_missive(anchor);
                        }
                    }
                    _ => {}
                }
            }
        }
        self.site.retain(|k, _| keys.iter().any(|p| p == k));
        self.by_panel
            .retain(|_, k| keys.iter().any(|p| p == k));
        // 回边**只对账不交焦** (3.7 接线实测修正): 用户点签/点 X 的
        // 键盘交接库自己做 (TabGroup::select_tab→focus_active_panel;
        // remove_panel 的 candidates 兜底)。surface 再交一次会跨槽抢焦
        // (右槽菜单选签把焦点从中间表单输入抢走 —— D22 反例)。
        // 程序化翻转的交焦在 align (本面增删臂) 与开签入口 refocus。
        let _ = window;
    }

    /// D22: active **翻转**才交焦 (跟随翻转, 不跟随差异)。
    ///
    /// 首次观察只采基线不交焦 —— 否则 boot/无关槽的首次对齐会把键盘从
    /// 当前焦点抢走 (spec: 无关对齐不得抢焦; 本坑在接线当天现场踩实:
    /// 右槽基线"asset"首见即 focus, 中槽刚开的 section 被反抢)。
    fn focus_edge(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let now = self.active_key(cx);
        if self.applied_active.is_none() {
            self.applied_active = now;
            return;
        }
        if now == self.applied_active {
            return;
        }
        self.applied_active = now.clone();
        let Some(entry) = now.as_ref().and_then(|k| self.site.get(k)) else {
            return;
        };
        if let Some(f) = entry.focus.clone() {
            f(window, cx);
        }
    }

    /// 树 active 折算成账本键 (野签/无树 → None)。
    pub fn active_key(&self, cx: &App) -> Option<TabKey> {
        let area = self.dock.read(cx);
        let tree = area.layout(placement_of(self.slot))?;
        let mut found: Option<TabKey> = None;
        tree.root().walk(&mut |node| {
            if found.is_none()
                && let PaneRef::Tabs { panels, active_ix } = node.kind()
                && let Some(id) = panels.get(active_ix)
            {
                found = self.by_panel.get(id).cloned();
            }
        });
        found
    }

    /// 已开成员聚焦 (today dedup 命中臂; 焦点走 D22 边沿)。
    pub fn select(&self, key: &TabKey, window: &mut Window, cx: &mut Context<Self>) {
        let Some(entry) = self.site.get(key) else {
            return;
        };
        let panel = entry.panel_id;
        let dock = self.dock.clone();
        dock.update(cx, |area, cx| area.select_panel(panel, window, cx));
    }

    #[cfg(any(test, debug_assertions))]
    /// 句柄查询 (测试与旧 API 兼容缝)。唯一消费方 `tab_panel_id` —
    /// 同门控, release 非测试构建无。
    pub fn panel_id(&self, key: &TabKey) -> Option<PanelId> {
        self.site.get(key).map(|e| e.panel_id)
    }

    /// 已应用位读口 (3.7 焦点场景测试)。
    #[allow(dead_code)] // 3.7 场景测试的观测口 (接线批消费)
    pub fn applied_active(&self) -> Option<&TabKey> {
        self.applied_active.as_ref()
    }

    /// 数据变更重绘: 指定键的签在 site 在场才 notify (今天 notify_panels
    /// 的 sol_config/log_viewer 分支由本方法 + boot 实体接管)。
    pub fn notify_key(&self, key: &TabKey, cx: &mut Context<Self>) {
        let _ = cx;
        // notify 闭包要 &mut App; Context Deref → App, 但闭包签名收
        // &mut App —— 经 self 借位不可行 (Fn(&mut App) 无法从 &mut
        // Context 强转 &mut App 同时保留实体 lease?) 可行: DerefMut。
        if let Some(entry) = self.site.get(key) {
            let f = entry.notify.clone();
            f(cx);
        }
    }

    /// 重放一次"交焦给当前 active" (applied 位不变 —— 供 one-step
    /// focus 的显式再聚焦: 树 active 未翻, 但入口要求把键盘交回去)。
    pub fn refocus_active(&self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(key) = self.active_key(cx) else {
            return;
        };
        if let Some(Some(f)) = self.site.get(&key).map(|e| e.focus.clone()) {
            f(window, cx);
        }
    }
}
