//! 宿主界面端口（view → host）：槽位可见性读 + 同步窗口动作。
//!
//! 非服务端口：SHALL NOT 暴露服务 actor 句柄或允许直接触达服务。

use crate::vocab::Slot;

/// 视图侧调用端口时的宿主上下文（类型擦除：`window` = gpui `Window`，
/// `app` = gpui `App`）。契约面不出现三方类型，宿主适配器在实现侧还原。
///
/// 以裸指针承载（`&mut dyn Any` 要求 `'static`，而 `Context<'a>` 借位
/// 生命周期不满足）；视图经 [`ViewCall::new`] 传入自身类型，适配器按
/// 同一类型还原。
pub struct ViewCall<'a> {
    window: *mut (),
    app: *mut (),
    _marker: std::marker::PhantomData<&'a mut ()>,
}

impl<'a> ViewCall<'a> {
    pub fn new<W, A>(window: &'a mut W, app: &'a mut A) -> Self {
        Self {
            window: window as *mut W as *mut (),
            app: app as *mut A as *mut (),
            _marker: std::marker::PhantomData,
        }
    }

    /// 只还原应用引用（槽位可见性等只读 App 的调用）。
    ///
    /// # Safety
    /// 调用方必须以 [`ViewCall::new`] 时完全相同的 `A` 类型调用。
    pub unsafe fn app_part<A>(&mut self) -> &mut A {
        unsafe { &mut *(self.app as *mut A) }
    }

    /// 还原视图传入的窗口与应用引用。
    ///
    /// # Safety
    /// 调用方必须以 [`ViewCall::new`] 时完全相同的 `W`/`A` 类型调用。
    pub unsafe fn parts<W, A>(&mut self) -> (&mut W, &mut A) {
        unsafe {
            (
                &mut *(self.window as *mut W),
                &mut *(self.app as *mut A),
            )
        }
    }
}

/// 宿主界面端口。
pub trait HostUiPort: Send + Sync + 'static {
    /// 槽位是否可见（取代旧 `*Host::right_dock_open` 渲染闸门）。
    fn is_slot_open(&self, slot: Slot) -> bool;
    /// 视图侧带上下文版本（默认退化为无上下文方法）。
    fn is_slot_open_in(&self, slot: Slot, _call: &mut ViewCall<'_>) -> bool {
        self.is_slot_open(slot)
    }
    /// 把键盘焦点交回当前中心面板（同步主线程动作）。
    fn focus_active_center(&self);
    /// 关闭指定坞（同步主线程动作）。
    fn close_dock(&self, slot: Slot);
    /// 视图侧带上下文版本（默认退化为无上下文方法）。
    fn focus_active_center_in(&self, _call: &mut ViewCall<'_>) {
        self.focus_active_center();
    }
    /// 视图侧带上下文版本（默认退化为无上下文方法）。
    fn close_dock_in(&self, slot: Slot, _call: &mut ViewCall<'_>) {
        self.close_dock(slot);
    }
}

/// 宿主界面端口键。
pub const HOST_UI_KEY: crate::skeleton::PortKey<dyn HostUiPort> =
    crate::skeleton::PortKey::new("host.ui");
