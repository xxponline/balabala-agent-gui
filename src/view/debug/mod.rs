//! debug-console change task 1.2: 调试面板模块骨架 (design D1/D2/D5)。
//!
//! **整模块 `#![cfg(debug_assertions)]` 门控**：release 构建中本模块
//! 编译为空, 注册表/section 代码不进二进制 (spec: Debug sections register
//! only in debug builds)。范围 = GUI 进程内模块 (design D1), 不提供
//! 跨进程/插件边界的注册通路。
//!
//! 身份登记 [`DebugSection`] 记 `id`/`title`/`factory`；渲染体是 Entity
//! (design D2), 开签入口 (task 5.1) 经工厂创建后包进
//! [`panel::DebugSectionPanel`]。`TerminalApp` 的开签/摘表方法也实现在
//! 本模块 (task 5.1) — 避免 `crate::view::debug` 的 cfg 门控泄进 `app.rs`。

#![cfg(debug_assertions)]
// 消费方: 开签 5.x/菜单 6.x/注册 8.1 (注册表与开签已接通)
#![allow(dead_code)]

use std::sync::{Mutex, OnceLock};

use gpui::gpui_kit::component::dock::DockPlacement;
use gpui::gpui_kit::{AnyView, App, AppContext, Context, Window};

use crate::app::TerminalApp;

pub mod panel;
pub mod thread_count;
pub mod threads_pipeline;

/// section 视图工厂: 创建渲染体 Entity 并类型擦除为 [`AnyView`]
/// (design D2: section = Entity, 能持状态/订阅/响应点击)。
/// 首参 = section id (工厂内留作可见性门控键, task 7.1)。
// task 3.4 (D18): 同 settings::PanelFactory —— 降到 &mut App (Context Deref 兼容)。
// task 3.4 (D18): 三件通道 —— 建实体走 `App`, **宿主 weak 由调用方传入**
// (Factory 在 TabSurface 上下文跑, 不得 `Context<TerminalApp>` 重入根)。
// task 5.3 (spec R2): 第四参 = 构造期域句柄 —— 工厂跑在 TabSurface 上下文
// (TerminalApp 正在 update, 读根即 panic), 句柄只能由调用方下发。
pub type SectionFactory = fn(
    &'static str,
    &mut App,
    gpui::gpui_kit::WeakEntity<TerminalApp>,
    &crate::vm::handles::DomainHandles,
) -> AnyView;

/// 一个调试 section 的登记项。
// 不派生 PartialEq/Eq: factory 是 fn 指针, 比较不可靠 (rustc 警告) 且无消费方;
// 身份相等一律比 `id` (register/section_by_id 同款)。
#[derive(Clone, Debug)]
pub struct DebugSection {
    /// 去重身份 (specs/center-tabs: section id, 独立于文件路径身份)。
    pub id: &'static str,
    /// 菜单与页签的显示标题。
    pub title: &'static str,
    /// 打开签时创建 section 视图 (task 5.1)。
    pub factory: SectionFactory,
}

/// 进程内注册表 (装配期写入, 菜单构建/开签入口读取)。
fn registry() -> &'static Mutex<Vec<DebugSection>> {
    static REGISTRY: OnceLock<Mutex<Vec<DebugSection>>> = OnceLock::new();
    REGISTRY.get_or_init(|| Mutex::new(Vec::new()))
}

/// 登记一个 section (装配期调用)。
///
/// 同 `id` 重复注册 = 后者覆盖前者 (幂等, 菜单不产生重复项)。
pub fn register(section: DebugSection) {
    let mut regs = registry().lock().expect("debug section registry poisoned");
    match regs.iter_mut().find(|s| s.id == section.id) {
        Some(existing) => *existing = section,
        None => regs.push(section),
    }
}

/// 当前全部已注册 section (按注册序) — 菜单构建 (task 6.2) 的数据源。
pub fn sections() -> Vec<DebugSection> {
    registry()
        .lock()
        .expect("debug section registry poisoned")
        .clone()
}

/// 按 id 查登记项 (开签入口 task 5.1 消费)。
pub fn section_by_id(id: &str) -> Option<DebugSection> {
    sections().into_iter().find(|s| s.id == id)
}

/// 装配期注册内置 sections (task 8.1, design D11: 注册表在
/// `TerminalApp::new` 装配阶段填充, 菜单在装配完成后构建一次)。
/// 幂等 — `register` 按 id 去重, 测试多开窗口重复调无碍。
pub fn register_builtin() {
    register(DebugSection {
        id: "threads-pipeline",
        title: "threads/pipeline",
        factory: threads_pipeline::factory,
    });
    register(DebugSection {
        id: "lua-index",
        title: "lua-index",
        factory: |_, cx, _app, handles| {
            cx.new(|cx| {
                lua_language_subsystem::LuaIndexView::new(cx, handles.lua.clone())
            })
            .into()
        },
    });
    register(DebugSection {
        id: "cpp-index",
        title: "cpp-index",
        factory: |_, cx, _app, handles| {
            cx.new(|cx| {
                cpp_language_subsystem::CppIndexView::new(
                    cx,
                    handles.cpp.clone(),
                    handles.workspace.clone(),
                )
            })
            .into()
        },
    });
    register(DebugSection {
        id: "missives",
        title: "missives",
        factory: |_, cx, _app, handles| {
            cx.new(|cx| {
                missive_subsystem::MissivesDebugView::new(cx, handles.missive.clone())
            })
            .into()
        },
    });
}

/// 菜单项 action (task 6.2 产出 section 项 / 6.3 分发接线): 点击 Debug
/// 菜单项 → 打开对应 section 的签 (走 5.1 [`TerminalApp::open_debug_section`] 入口)。
///
/// 动态 section id → 带载荷; `no_json` → 不经 JSON 构建 (菜单直接构造
/// 实例, 也不需要 serde/schemars)。类型随本模块 `cfg(debug_assertions)`
/// 门控 — release 二进制不进 action 名字符串 (task 6.2 字符串验收)。
#[derive(Clone, PartialEq, gpui::gpui_kit::Action)]
#[action(namespace = debug_console, no_json)]
pub struct OpenDebugSection {
    /// 目标 section id (与注册表/开签 dedup 表同身份)。
    pub id: String,
}

// ---------- task 5.1: section 开签平行入口 ----------
// 实现在 debug 模块内 (而非 app.rs): 方法体引用 `crate::view::debug`,
// 跟着模块的 `#![cfg(debug_assertions)]` 一起在 release 消失。


#[cfg(test)]
mod tests {
    use super::*;

    /// 注册语义测试不打开签 — 工厂占位 (开签走 panel_tests)。
    fn stub_factory(
        _: &'static str,
        _: &mut App,
        _: gpui::gpui_kit::WeakEntity<TerminalApp>,
        _: &crate::vm::handles::DomainHandles,
    ) -> AnyView {
        unimplemented!("注册表测试不创建视图")
    }

    fn sec(id: &'static str) -> DebugSection {
        DebugSection {
            id,
            title: id,
            factory: stub_factory,
        }
    }

    #[test]
    fn register_appends_and_dedups_by_id() {
        register(sec("test::append-a"));
        register(sec("test::append-b"));
        register(sec("test::append-a")); // 同 id 覆盖, 不产生第三项
        let regs = sections();
        let a = regs.iter().filter(|s| s.id == "test::append-a").count();
        assert_eq!(a, 1, "同 id 只留一项");
        assert!(regs.iter().any(|s| s.id == "test::append-b"));
    }

    #[test]
    fn section_by_id_finds_registered_section() {
        register(sec("test::lookup"));
        assert_eq!(
            section_by_id("test::lookup").map(|s| s.title),
            Some("test::lookup")
        );
        assert!(
            section_by_id("test::definitely-missing").is_none(),
            "未登记 → None"
        );
    }

    /// change add-lua-language-subsystem 3.2: 装配期注册含 `lua-index`
    /// (spec: Debug menu SHALL list a lua-index debug section — 注册表是
    /// 菜单唯一数据源, 注册在场 ⇔ 菜单列出)。register 幂等, 直调无碍。
    #[test]
    fn register_builtin_includes_lua_index() {
        register_builtin();
        let sec = sections()
            .into_iter()
            .find(|s| s.id == "lua-index")
            .expect("register_builtin 须登记 lua-index (3.2)");
        assert_eq!(sec.title, "lua-index", "标题与 spec 的节名一致");
        assert!(
            section_by_id("lua-index").is_some(),
            "section_by_id 可查 (开签入口消费)"
        );
    }

    /// change add-missive-subsystem 6.2: 装配期注册含 `missives` section
    /// (spec: debug-console 书信 section)。
    #[test]
    fn register_builtin_includes_missives_section() {
        register_builtin();
        let sec = sections()
            .into_iter()
            .find(|s| s.id == "missives")
            .expect("register_builtin 须登记 missives");
        assert_eq!(sec.title, "missives", "标题与 spec 的节名一致");
        assert!(
            section_by_id("missives").is_some(),
            "section_by_id 可查 (开签入口消费)"
        );
    }

    /// change cpp-language-subsystem 4.2: 装配期注册含 `cpp-index`
    /// (spec: The Debug menu SHALL list a cpp-index debug section)。
    #[test]
    fn register_builtin_includes_cpp_index() {
        register_builtin();
        let sec = sections()
            .into_iter()
            .find(|s| s.id == "cpp-index")
            .expect("register_builtin 须登记 cpp-index (4.2)");
        assert_eq!(sec.title, "cpp-index", "标题与 spec 的节名一致");
        assert!(
            section_by_id("cpp-index").is_some(),
            "section_by_id 可查 (开签入口消费)"
        );
    }
}

#[cfg(test)]
#[path = "lua_index_tests.rs"]
mod lua_index_tests;

#[cfg(test)]
#[path = "cpp_index_tests.rs"]
mod cpp_index_tests;
