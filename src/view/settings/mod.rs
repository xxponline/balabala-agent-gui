//! service-config change: 配置面板注册表 + 开签入口 (design D3/D4)。
//!
//! 本模块交付**机制**, 不 ship 真面板 (design D6): 生产注册表保持空,
//! 首个真实注册者是 change `cpp-language-subsystem` 的 clangd 面板。
//!
//! 三件:
//! - **注册表** — `register`/`sections`/`panel_by_id`, 按 id 去重替换,
//!   **release 级** (不随 `debug_assertions` 门控, design D3)。
//! - **[`OpenConfigPanel`] action** — View > Settings… 菜单项载荷,
//!   经 `menu::install` 的全局监听 → [`TerminalApp::open_config_panel`]。
//! - **开签入口** — 走既有中槽路径 (尾插 console 后 / 去重 / 已开聚焦,
//!   specs/app-menu-bar: opens as a center tab after the console)。
//!
//! 配置文件帮助在 [`config_file`] — 单一写者纪律见其模块文档。
//! General 设置面板在 [`general`] (change add-global-settings)。

pub mod config_file;
pub mod general;
pub mod panel;

use std::sync::{Mutex, OnceLock};


use gpui::gpui_kit::{AnyView, App, Context, Window};

use crate::app::TerminalApp;

/// 面板视图工厂 — 签名对齐 debug section 工厂 (task 2.1: 工厂签名对齐)。
/// 首参 = 面板 id (工厂内留作可见性门控键, debug 同款)。
// task 3.4 (D18): 形参降到 `&mut App` —— 建面器跑在 TabSurface 上下文里,
// 不得回头摸 TerminalApp lease; `Context<_>` Deref→App, 原调用点零改。
// task 3.4 (D18): 宿主 weak 由调用方传入 (debug::SectionFactory 同款)。
// task 5.3 (spec R2): 第四参 = 构造期域句柄 (工厂跑在 TabSurface 上下文,
// 读根即 panic — 与 debug::SectionFactory 同款下发)。
pub type PanelFactory = fn(
    &'static str,
    &mut App,
    gpui::gpui_kit::WeakEntity<TerminalApp>,
    &crate::vm::handles::DomainHandles,
) -> AnyView;

/// 一个配置面板的登记项 (id 去重身份 / title 菜单与签标题 / factory 开签建视图)。
// 不派生 PartialEq: factory 是 fn 指针, 身份相等一律比 id (debug 同款)。
#[derive(Clone)]
pub struct ConfigPanel {
    /// 去重身份 (与文件路径身份互不干扰, debug section 同款)。
    pub id: &'static str,
    /// View > Settings… 与页签的显示标题。
    pub title: &'static str,
    /// 打开签时创建面板视图。
    pub factory: PanelFactory,
}

/// 进程内注册表 (装配期写入, 菜单构建/开签入口读取)。
fn registry() -> &'static Mutex<Vec<ConfigPanel>> {
    static REGISTRY: OnceLock<Mutex<Vec<ConfigPanel>>> = OnceLock::new();
    REGISTRY.get_or_init(|| Mutex::new(Vec::new()))
}

/// 登记一个配置面板 (装配期调用)。
///
/// 同 `id` 重复注册 = 后者覆盖前者 (幂等, 菜单不产生重复项 — debug 同款)。
#[allow(dead_code)] // 首个生产注册者: change cpp-language-subsystem (design D6)
pub fn register(panel: ConfigPanel) {
    let mut regs = registry()
        .lock()
        .expect("config panel registry poisoned");
    match regs.iter_mut().find(|p| p.id == panel.id) {
        Some(existing) => *existing = panel,
        None => regs.push(panel),
    }
}

/// 当前全部已登记面板 (按注册序) — View > Settings… 子菜单的数据源。
pub fn sections() -> Vec<ConfigPanel> {
    registry()
        .lock()
        .expect("config panel registry poisoned")
        .clone()
}

/// 按 id 查登记项 (开签入口消费)。
pub fn panel_by_id(id: &str) -> Option<ConfigPanel> {
    sections().into_iter().find(|p| p.id == id)
}

/// 装配期注册内置配置面板 (`TerminalApp::new` 侧, 与 debug 的
/// `register_builtin` 并列 — 注册表先于菜单构建, D11 同序)。
///
/// 生产零内置面板 (design D6: 机制先行, 首个真实注册者是
/// cpp-language-subsystem); `cfg(test)` 注册探针面板, 钉住装配接线
/// (task 2.2: 装配后注册表含测试面板 — 调用点被删则断言失败)。
pub fn register_builtin() {
    #[cfg(test)]
    register(ConfigPanel {
        id: "settings::probe",
        title: "Probe Settings",
        factory: probe_factory,
    });
}

/// 菜单项 action (Settings… 子菜单项载荷): 点击 → `menu::install` 全局
/// 监听 → [`TerminalApp::open_config_panel`]。类型常驻 release (机制非
/// debug 专属)。
#[derive(Clone, PartialEq, gpui::gpui_kit::Action)]
#[action(namespace = settings, no_json)]
pub struct OpenConfigPanel {
    /// 目标面板 id (与注册表/开签 dedup 表同身份)。
    pub id: String,
}

// ---------- 面板开签平行入口 ----------
// 实现在本模块 (而非 app.rs): 与 debug 的 `open_debug_section` 同构 —
// 方法体引用注册表, 留在 settings 模块保持 app.rs 无机制细节。

impl TerminalApp {
    /// 配置面板开签 (specs/app-menu-bar: opens as a center tab after the
    /// console, or focus the existing tab if it is already open)。
    /// dedup key = 面板 id (独立于 `open_tabs` 文件路径身份 — 同字符串
    /// 互不干扰): 命中 `select_panel` 聚焦既有签; 未命中查注册表建签
    /// 尾插 (`add_panel_view(Center)` 尾插, console 恒 index 0);
    /// 未登记 id → no-op (与 unclaimed object 同语义)。
    pub fn open_config_panel(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        // task 3.5 (D8): 账本单入口 (debug 同构); 未登记 id 由建面器落
        // None 兜住。
        self.open_tab(crate::vm::tabs::TabKind::ConfigPanel, id.to_string(), window, cx);
    }
}

// ---------- cfg(test) 装配探针 ----------

/// 探针视图 (只证明注册链路, 永不被生产开签 — register_builtin 仅测试注册)。
#[cfg(test)]
struct ProbeView;

#[cfg(test)]
impl gpui::gpui_kit::Render for ProbeView {
    fn render(
        &mut self,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> impl gpui::gpui_kit::IntoElement {
        use gpui::gpui_kit::{ParentElement, div};
        div().child("settings-probe")
    }
}

#[cfg(test)]
fn probe_factory(
    _: &'static str,
    cx: &mut App,
    _: gpui::gpui_kit::WeakEntity<TerminalApp>,
    _: &crate::vm::handles::DomainHandles,
) -> AnyView {
    use gpui::gpui_kit::AppContext; // 仅测试工厂建 ProbeView 用 (生产无内置面板)
    cx.new(|_| ProbeView).into()
}

#[cfg(test)]
#[path = "panel_tests.rs"]
mod panel_tests;

#[cfg(test)]
mod tests {
    use super::*;

    /// 测试用面板工厂 (只登记, 永不开签 — 开签走 panel_tests)。
    fn never_called(
        _: &'static str,
        _: &mut App,
        _: gpui::gpui_kit::WeakEntity<TerminalApp>,
        _: &crate::vm::handles::DomainHandles,
    ) -> AnyView {
        unimplemented!("注册表测试不创建视图")
    }

    fn panel(id: &'static str, title: &'static str) -> ConfigPanel {
        ConfigPanel {
            id,
            title,
            factory: never_called,
        }
    }

    /// task 2.1: 注册 → 列表 → 同 id 去重替换。
    ///
    /// 注册表进程全局 (debug 同款纪律): 用独立 id, 断言"包含 + 相对顺序"
    /// 而非全集 — 并行测试注册不干扰。
    #[test]
    fn register_appends_and_dedups_by_id() {
        register(panel("test::settings-a", "Alpha"));
        register(panel("test::settings-b", "Beta"));
        register(panel("test::settings-a", "Alpha Renamed")); // 同 id 覆盖

        let regs = sections();
        let a: Vec<_> = regs.iter().filter(|p| p.id == "test::settings-a").collect();
        assert_eq!(a.len(), 1, "同 id 只留一项");
        assert_eq!(a[0].title, "Alpha Renamed", "后者覆盖前者");
        assert!(regs.iter().any(|p| p.id == "test::settings-b"), "另一项在场");

        // 注册序 = 列表序 (菜单按此渲染, spec: in registration order)
        let ia = regs.iter().position(|p| p.id == "test::settings-a").expect("a 在场");
        let ib = regs.iter().position(|p| p.id == "test::settings-b").expect("b 在场");
        assert!(ia < ib, "sections() 保持注册序");
    }

    #[test]
    fn panel_by_id_finds_registered_panel() {
        register(panel("test::settings-lookup", "Lookup"));
        assert_eq!(
            panel_by_id("test::settings-lookup").map(|p| p.title),
            Some("Lookup")
        );
        assert!(
            panel_by_id("test::settings-definitely-missing").is_none(),
            "未登记 → None (开签 no-op)"
        );
    }
}
