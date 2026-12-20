//! 面板工厂类型（阶段 A 落定义；装配切换在阶段 C）。
//!
//! 半擦除：注册关系被擦除（`Arc<dyn PanelFactory>`），签名使用 gpui 非泛型
//! 类型（`App`/`Window`）；宿主与插件 gpui 同源（core-ui 共享 dylib）。

use std::rc::Rc;
use std::sync::Arc;

use gpui_kit::base::dock::{DockArea, PanelView};
use gpui_kit::{App, Entity, Window};

use app_core::contract::host_ui::HostUiPort;
use app_core::vocab::{OpenObject, PanelKey, PanelKind, Slot};

/// typed 摘除闭包（`remove_panel` 只吃具体 `Entity<P>`）。
pub type RemoveFn = Rc<dyn Fn(&mut DockArea, &mut Window, &mut gpui_kit::Context<DockArea>)>;
/// 交焦闭包。
pub type FocusFn = Rc<dyn Fn(&mut Window, &mut App)>;
/// 数据变更重绘通道。
pub type NotifyFn = Rc<dyn Fn(&mut App)>;

/// 建面器产物：视图 + typed 摘除闭包 + 交焦闭包 + 重绘通道。
pub struct BuiltPanel {
    pub view: Arc<dyn PanelView>,
    pub remove: RemoveFn,
    pub focus: Option<FocusFn>,
    pub notify: NotifyFn,
}

impl BuiltPanel {
    /// 常规实体面板（`P: 组件层 Panel`）。
    pub fn of<P>(panel: Entity<P>) -> Self
    where
        P: gpui_kit::component::dock::Panel + 'static,
    {
        let view = gpui_kit::component::dock::panel_handle(panel.clone());
        let for_remove = panel.clone();
        let remove: RemoveFn = Rc::new(move |area: &mut DockArea, window: &mut Window, cx| {
            area.remove_panel(for_remove.clone(), window, cx);
        });
        let for_focus = view.clone();
        let focus: Option<FocusFn> = Some(Rc::new(move |window: &mut Window, cx: &mut App| {
            let handle = for_focus.focus_handle(cx);
            handle.focus(window, cx);
        }));
        let for_notify = panel.clone();
        let notify: NotifyFn = Rc::new(move |cx: &mut App| {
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

/// 族→策略声明（kind / slot / pinned / claims）。
#[derive(Clone, Copy)]
pub struct PanelDecl {
    pub kind: PanelKind,
    pub slot: Slot,
    pub pinned: bool,
    /// 认领谓词（纯函数；现仅 File 族有真谓词）。
    pub claims: fn(&OpenObject) -> bool,
}

/// 建面上下文（`key` + 窗口/应用 + 宿主界面端口）。
pub struct PanelBuildCtx<'a> {
    pub key: &'a PanelKey,
    pub window: &'a mut Window,
    pub cx: &'a mut App,
    pub ui: &'a Arc<dyn HostUiPort>,
}

/// 面板工厂（半擦除）。
pub trait PanelFactory: Send + Sync + 'static {
    /// 声明（kind/slot/pinned/claims）。
    fn decl(&self) -> PanelDecl;
    /// 建面（返回 `None` = 认不出该 key，视为无事）。
    fn build(&self, ctx: &PanelBuildCtx) -> Option<BuiltPanel>;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn panel_decl_is_copy_and_build_ctx_shape_compiles() {
        fn _assert_copy<T: Copy>() {}
        _assert_copy::<PanelDecl>();
        fn _assert_ports<T: ?Sized>() {}
        _assert_ports::<dyn PanelFactory>();
    }
}
