//! 默认打开系统（change: center-slot-multi-tab, design D1）。
//!
//! 统一后端接口：任意槽（当前=右槽 asset-overview）把**中立封装对象**
//! [`OpenObject`] 交给 [`TerminalApp::open_object`]，由静态 handler
//! 注册表 [`HANDLERS`] 按序认领，未命中 no-op；命中则查 dedup 表
//! （key = 绝对路径字符串，与 `AssetNode.id` 同一身份体系）：
//! 已有 → 聚焦既有签，没有 → `add_panel_view(Center)` 尾插新签。
//!
//! console 恒为第一签：尾插天然保位 + `AgentTerminal::closable()=false`
//! （specs/center-tabs: Console is the permanent first center tab）。

pub mod editor_panel;
pub mod md_panel;

use std::sync::Arc;

use gpui_kit::base::dock::{DockArea, PanelId, PanelView};
use gpui_kit::component::dock::DockPlacement;
use gpui_kit::{Context, Window};

use crate::app::TerminalApp;
use asset_service::contract::AssetKind;
use editor_panel::{LuaViewerHandler, RustViewerHandler};
use md_panel::MarkdownViewerHandler;

/// 待打开对象的中立封装——不含 gpui 类型，可跨插件边界
/// （design D2; `kind` 由镜像视图 `find_kind` 给出 —— change asset-service 4.4）。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OpenObject {
    /// 对象的绝对路径（去重 key = 其字符串形式）。
    pub path: std::path::PathBuf,
    /// 对象种类（Dir 在认领阶段被天然拒绝）。
    pub kind: AssetKind,
}

/// 打开处理器契约（dyn-safe, design D1）。
///
/// v1 静态注册表 [`HANDLERS`]；未来热插拔只换注册表构造方式。
pub trait OpenHandler: Send + Sync + 'static {
    /// 是否认领该对象（按序第一个 true 胜出）。
    fn claims(&self, obj: &OpenObject) -> bool;

    /// 为认领的对象创建面板（handler 负责自己的 `on_removed` 摘 dedup）。
    fn create_panel(
        &self,
        obj: &OpenObject,
        window: &mut Window,
        cx: &mut Context<TerminalApp>,
    ) -> Arc<dyn PanelView>;
}

/// 静态 handler 注册表（按序第一个认领者胜出; `.rs` / `.lua` / `.md` 只读查看器）。
static HANDLERS: &[&dyn OpenHandler] =
    &[&RustViewerHandler, &LuaViewerHandler, &MarkdownViewerHandler];

/// 按注册顺序取第一个认领 `obj` 的 handler。
pub(crate) fn handler_for(obj: &OpenObject) -> Option<&'static dyn OpenHandler> {
    HANDLERS.iter().copied().find(|h| h.claims(obj))
}

/// 当前中心槽 active tab 的面板 id（焦点交回目标, design D6-3）。
///
/// 遍历 center 布局树取第一个 tab 组的 active；单 console 签时即 console。
pub fn active_center_panel_id(area: &DockArea) -> Option<PanelId> {
    let tree = area.layout(DockPlacement::Center)?;
    let mut active = None;
    tree.root().walk(&mut |node| {
        if active.is_none() {
            if let gpui_kit::base::dock::layout::PaneRef::Tabs { panels, active_ix } = node.kind()
            {
                active = panels.get(active_ix).copied();
            }
        }
    });
    active
}

#[cfg(test)]
mod tests {
    //! 无头测试 (center-slot-multi-tab tasks 1.x/2.1/3.x/5.x):
    //! 签序不变量 / dedup 生命周期 / 只读 viewer / 焦点键盘跟随 active tab。
    //! 显式导入, 不用 glob — 防 `gpui_kit::*` 把 `#[test]` 宏遮蔽掉
    //! (app.rs tests 同款教训)。

    use super::*;
    use crate::app::TerminalApp;
    use gpui_kit::component::dock::BasePanel;
    use gpui_kit::component::dock::PanelHandle;
    use gpui_kit::test::{TestQueryExt, TestWindowExt};
    use gpui_kit::{
        AnyWindowHandle, AppContext, Bounds, Focusable, Point, TestAppContext, WindowBounds,
        WindowOptions, px, size,
    };
    use std::path::PathBuf;

    /// 起完整 app（隔离全局历史/外部配置, 模式同 tree tests）。
    fn open_app(
        cx: &mut TestAppContext,
    ) -> (AnyWindowHandle, gpui_kit::Entity<TerminalApp>) {
        cx.update(gpui_kit::init);
        let (handle, app) = cx.update(|cx| {
            gpui_kit::open_window(
                WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(Bounds {
                        origin: Point::default(),
                        size: size(px(1000.), px(600.)),
                    })),
                    ..Default::default()
                },
                cx,
                |window, cx| cx.new(|cx| TerminalApp::new(window, cx, None).expect("app 启动")),
            )
            .expect("open test window")
        });
        app.update(cx, |app, _| {
            app.service_layer.workspace.workspace = None;
        });
        (handle, app)
    }

    fn render(handle: AnyWindowHandle, cx: &mut TestAppContext) {
        cx.update_window(handle, |_, window, cx| {
            window.render_frame(cx);
        })
        .expect("update window");
        cx.run_until_parked();
    }

    /// 中心 tab 组 (panels 预序, active_ix) — 签序断言的观测口。
    fn center_tabs(
        cx: &mut TestAppContext,
        app: &gpui_kit::Entity<TerminalApp>,
    ) -> (Vec<PanelId>, usize) {
        cx.update(|cx| {
            let app = app.read(cx);
            let area = app.dock_area.read(cx);
            let tree = area.layout(DockPlacement::Center).expect("center 槽在场");
            let mut found = (Vec::new(), 0usize);
            tree.root().walk(&mut |node| {
                if let gpui_kit::base::dock::layout::PaneRef::Tabs { panels, active_ix } =
                    node.kind()
                {
                    if found.0.is_empty() {
                        found = (panels.to_vec(), active_ix);
                    }
                }
            });
            found
        })
    }

    fn console_id(cx: &mut TestAppContext, app: &gpui_kit::Entity<TerminalApp>) -> PanelId {
        cx.update(|cx| PanelId::from(app.read(cx).console_surface.entity_id()))
    }

    /// 写 hermetic 临时文件（pid 隔离）, 返回绝对路径字符串。
    fn write_temp_file(tag: &str, ext: &str, content: &str) -> String {
        let path = std::env::temp_dir().join(format!("pdm-{tag}-{}.{ext}", std::process::id()));
        std::fs::write(&path, content).expect("写临时文件");
        path.to_string_lossy().into_owned()
    }

    /// 走统一后端开一个对象（真实调用链: update_window → app.update）。
    fn open_object_in(
        cx: &mut TestAppContext,
        handle: AnyWindowHandle,
        app: &gpui_kit::Entity<TerminalApp>,
        obj: OpenObject,
    ) {
        cx.update_window(handle, |_, window, cx| {
            app.update(cx, |app, cx| app.open_object(obj, window, cx));
        })
        .expect("update window");
        cx.run_until_parked();
    }

    /// viewer 面板实体（dedup 表 → dock → 两跳 downcast: PanelHandle →
    /// 裸 Entity<EditorPanel>）。
    fn viewer_entity(
        cx: &mut TestAppContext,
        app: &gpui_kit::Entity<TerminalApp>,
        key: &str,
    ) -> gpui_kit::Entity<crate::property_detail_manager::editor_panel::EditorPanel> {
        cx.update(|cx| {
            let app = app.read(cx);
            let panel_id = *app.open_tabs.get(key).expect("dedup 表登记 viewer");
            let area = app.dock_area.read(cx);
            let handle = area.panel(panel_id).expect("viewer 在 dock 中");
            let wrapped = PanelHandle::of(handle).expect("panel_handle 包装");
            wrapped
                .panel()
                .as_any()
                .downcast_ref::<gpui_kit::Entity<crate::property_detail_manager::editor_panel::EditorPanel>>()
                .expect("inner 是 Entity<EditorPanel>")
                .clone()
        })
    }

    /// 关闭 viewer 签（库公开 API; 栈为 App → DockArea, on_removed 回摘
    /// dedup 时 TerminalApp 无 lease — 不得包在 app.update 内, 否则重入）。
    fn close_viewer(
        cx: &mut TestAppContext,
        handle: AnyWindowHandle,
        app: &gpui_kit::Entity<TerminalApp>,
        viewer: gpui_kit::Entity<crate::property_detail_manager::editor_panel::EditorPanel>,
    ) {
        cx.update_window(handle, |_, window, cx| {
            let area = app.read(cx).dock_area.clone();
            area.update(cx, |area, cx| area.remove_panel(viewer, window, cx));
        })
        .expect("update window");
        cx.run_until_parked();
    }



    #[gpui_kit::test]
    fn top_bar_always_visible(cx: &mut TestAppContext) {
        let (handle, _app) = open_app(cx);
        let _ = render(handle, cx);

        // 单 console 签 (方案 B): 顶栏常驻为 simple title 形态 (30px, 标题
        // console), 不是 tab 条; 多签时才切 tab 条 (Auto 样式, 用户选定 B,
        // 左右槽不受影响)。
        let (title_there, not_tab_strip) = cx
            .update_window(handle, |_, window, _cx| {
                // render_title 顶栏的专属锚点: 我们 title() 里的 console-title
                // (探针实证: tab-panel → tab → console-title)
                let title = window.elements().iter().any(|e| {
                    let path = format!("{:?}", e.path());
                    path.contains("dock-area-center") && path.contains("\"console-title\"")
                });
                let tab_strip = window.elements().iter().any(|e| {
                    let path = format!("{:?}", e.path());
                    path.contains("dock-area-center") && path.contains("\"tabs-inner\"")
                });
                (title, !tab_strip)
            })
            .expect("update window");
        assert!(title_there, "单 console 签时顶栏常驻 (render_title 顶栏在场)");
        assert!(not_tab_strip, "单签形态为 simple title 而非 tab 条 (Auto 样式)");
    }

    // ---------- 2.2 滚轮/点击分发 ----------
    // ---------- 3.2 滚轮链路 ----------
    // ---------- 4.1 Cmd+C 复制 ----------

    // ---------- 3.1 快照哨兵 ----------

    // ---------- 2.2 手势分离 ----------

    // ---------- 3.3 滚轮 hover 归属 ----------
    // ---------- 2.1 选区手势与 overlay ----------

    // ---------- 4.1 点击坐标转发 ----------




    // ---------- 1.x dedup 生命周期 ----------

    #[gpui_kit::test]
    fn open_object_without_handler_is_noop(cx: &mut TestAppContext) {
        let (handle, app) = open_app(cx);
        let (before, active_before) = center_tabs(cx, &app);
        assert_eq!(before.len(), 1, "初始仅 console 签");
        assert_eq!(before[0], console_id(cx, &app), "console 恒 index 0");

        // 无 handler 认领: 非 rs/md 文件 + 目录 (md 现由 md viewer 认领)
        let unclaimed = write_temp_file("noop", "toml", "k = 1");
        open_object_in(
            cx,
            handle,
            &app,
            OpenObject {
                path: PathBuf::from(&unclaimed),
                kind: AssetKind::File,
            },
        );
        open_object_in(
            cx,
            handle,
            &app,
            OpenObject {
                path: PathBuf::from("/pdm-definitely-missing-dir"),
                kind: AssetKind::Dir,
            },
        );
        cx.run_until_parked();

        let (after, active_after) = center_tabs(cx, &app);
        assert_eq!(after, before, "未认领对象不建签 (spec: Unclaimed opens nothing)");
        assert_eq!(active_after, active_before, "active 不变");
        let _ = render(handle, cx);
    }

    #[gpui_kit::test]
    fn open_object_twice_yields_one_tab(cx: &mut TestAppContext) {
        let (handle, app) = open_app(cx);
        let path = write_temp_file("dedup", "rs", "fn dedup_probe() {}");
        let obj = || OpenObject {
            path: PathBuf::from(&path),
            kind: AssetKind::File,
        };

        open_object_in(cx, handle, &app, obj());
        let (tabs1, active1) = center_tabs(cx, &app);
        assert_eq!(tabs1.len(), 2, "console + viewer");
        assert_eq!(active1, 1, "新签尾插即 activate");

        // 切回 console, 再开同一对象 → 不新建, 而是聚焦既有 viewer
        cx.update_window(handle, |_, window, cx| {
            app.update(cx, |app, cx| {
                app.dock_area
                    .update(cx, |area, cx| area.select_panel(console_id_raw(app), window, cx));
            });
        })
        .expect("update window");
        cx.run_until_parked();
        let (_, active_console) = center_tabs(cx, &app);
        assert_eq!(active_console, 0, "已切回 console");

        open_object_in(cx, handle, &app, obj());
        let (tabs2, active2) = center_tabs(cx, &app);
        assert_eq!(tabs2.len(), 2, "重复对象不重开 (spec: Duplicate objects)");
        assert_eq!(active2, 1, "既有 viewer 被 select_panel 聚焦");
        let _ = render(handle, cx);
    }

    /// console 的 PanelId（在 TerminalApp 上下文外取, 供闭包内用）。
    fn console_id_raw(app: &TerminalApp) -> PanelId {
        PanelId::from(app.console_surface.entity_id())
    }

    #[gpui_kit::test]
    fn closed_tab_can_be_reopened(cx: &mut TestAppContext) {
        let (handle, app) = open_app(cx);
        let path = write_temp_file("reopen", "rs", "fn reopen_probe() {}");
        let obj = || OpenObject {
            path: PathBuf::from(&path),
            kind: AssetKind::File,
        };

        open_object_in(cx, handle, &app, obj());
        assert_eq!(center_tabs(cx, &app).0.len(), 2, "开 viewer");
        let viewer = viewer_entity(cx, &app, &path);
        close_viewer(cx, handle, &app, viewer);
        let (after_close, _) = center_tabs(cx, &app);
        assert_eq!(after_close.len(), 1, "viewer 已关, 仅剩 console");
        assert!(
            cx.update(|cx| app.read(cx).open_tabs.is_empty()),
            "on_removed 必须摘 dedup (design D5)"
        );

        open_object_in(cx, handle, &app, obj());
        let (after_reopen, active) = center_tabs(cx, &app);
        assert_eq!(after_reopen.len(), 2, "摘表后同对象可重开 (spec: Reopen)");
        assert_eq!(active, 1, "重开的签 active");
        let _ = render(handle, cx);
    }

    // ---------- 2.1 console 第一签不变量 ----------

    #[gpui_kit::test]
    fn console_is_first_and_unclosable(cx: &mut TestAppContext) {
        let (handle, app) = open_app(cx);
        let path = write_temp_file("first", "rs", "fn first_probe() {}");
        open_object_in(
            cx,
            handle,
            &app,
            OpenObject {
                path: PathBuf::from(&path),
                kind: AssetKind::File,
            },
        );

        let (tabs, _) = center_tabs(cx, &app);
        assert_eq!(tabs.len(), 2);
        assert_eq!(tabs[0], console_id(cx, &app), "console 恒第一签 (尾插保位)");
        assert!(
            !cx.update(|cx| app.read(cx).console_surface.read(cx).closable(cx)),
            "console 不可关 (spec: NOT closable)"
        );
        let viewer = viewer_entity(cx, &app, &path);
        assert!(
            cx.update(|cx| viewer.read(cx).closable(cx)),
            "viewer 签可关"
        );

        // 关 viewer → 回落单 console 签
        close_viewer(cx, handle, &app, viewer);
        let (tabs_after, _) = center_tabs(cx, &app);
        assert_eq!(tabs_after, vec![console_id(cx, &app)], "关 viewer 后仅剩 console");
        let _ = render(handle, cx);
    }

    // ---------- 3.x 只读 viewer ----------

    #[gpui_kit::test]
    fn viewer_shows_content_readonly(cx: &mut TestAppContext) {
        let (handle, app) = open_app(cx);
        let path = write_temp_file("readonly", "rs", "fn readonly_probe() { let n = 1; }");
        open_object_in(
            cx,
            handle,
            &app,
            OpenObject {
                path: PathBuf::from(&path),
                kind: AssetKind::File,
            },
        );

        let viewer = viewer_entity(cx, &app, &path);
        let (value, readonly, lang, cursor) = cx.update(|cx| {
            let state = viewer.read(cx).state.clone();
            let state = state.read(cx);
            (
                state.value().to_string(),
                !state.is_editable(),
                state.language_name(),
                state.cursor(),
            )
        });
        assert_eq!(
            cursor, 0,
            "打开即文件开头 (headed 验收修复: default_value, 非 replace 的尾部光标)"
        );
        assert!(
            value.contains("fn readonly_probe()"),
            "viewer 灌入文件内容: {value:?}"
        );
        assert!(readonly, "状态侧 readonly (design D4 双保险, !is_editable)");
        assert_eq!(lang, "rust", "language(\"rust\") 生效");

        // 键入不得改变 buffer（spec scenario: Viewer is read-only）
        let viewer_focus = cx.update(|cx| viewer.read(cx).focus_handle(cx));
        cx.update_window(handle, |_, window, cx| {
            viewer_focus.clone().focus(window, cx);
        })
        .expect("update window");
        cx.run_until_parked();
        cx.update_window(handle, |_, window, cx| {
            let mut scope = window.within("viewer-pane");
            scope.input("HACKED", cx);
        })
        .expect("update window");
        cx.run_until_parked();

        let value_after = cx.update(|cx| viewer.read(cx).state.read(cx).value().to_string());
        assert_eq!(value_after, value, "readonly viewer 键入后内容不变");
        let _ = render(handle, cx);
    }

    #[gpui_kit::test]
    fn rs_file_opens_viewer_non_rs_noop(cx: &mut TestAppContext) {
        let (handle, app) = open_app(cx);
        let rs = write_temp_file("claim", "rs", "fn claim_probe() {}");
        let unclaimed = write_temp_file("claim", "toml", "k = 1");

        open_object_in(
            cx,
            handle,
            &app,
            OpenObject {
                path: PathBuf::from(&rs),
                kind: AssetKind::File,
            },
        );
        assert_eq!(center_tabs(cx, &app).0.len(), 2, ".rs → 开 viewer 签");
        let viewer_rs = viewer_entity(cx, &app, &rs);
        let title = cx.update(|cx| viewer_rs.read(cx).title.clone());
        let expected = std::path::Path::new(&rs)
            .file_name()
            .unwrap()
            .to_string_lossy()
            .into_owned();
        assert_eq!(title.to_string(), expected, "tab 标题 = 文件名");

        open_object_in(
            cx,
            handle,
            &app,
            OpenObject {
                path: PathBuf::from(&unclaimed),
                kind: AssetKind::File,
            },
        );
        open_object_in(
            cx,
            handle,
            &app,
            OpenObject {
                path: PathBuf::from("/pdm-claim-dir"),
                kind: AssetKind::Dir,
            },
        );
        assert_eq!(
            center_tabs(cx, &app).0.len(),
            2,
            ".toml / 目录不认领 → 无新签 (spec scenario: Non-viewer file has no viewer)"
        );
        let _ = render(handle, cx);
    }

    // ---------- change add-lua-language-service 4.1/4.2: .lua 只读 viewer ----------

    /// 4.1: `.lua` 认领 → 只读签 (标题=文件名, 灌入内容, readonly 双保险,
    /// `language("lua")` 生效 — syntect Lua 语法在场由 gpui-component
    /// highlighter 自测 `find_syntax("lua")` 保证, 本层断言口径与 rust
    /// viewer 测试一致)。
    #[gpui_kit::test]
    fn lua_viewer_shows_content_readonly(cx: &mut TestAppContext) {
        let (handle, app) = open_app(cx);
        let path = write_temp_file("lua-ro", "lua", "local function lua_probe()\n  return 1\nend\n");
        open_object_in(
            cx,
            handle,
            &app,
            OpenObject {
                path: PathBuf::from(&path),
                kind: AssetKind::File,
            },
        );

        assert_eq!(
            center_tabs(cx, &app).0.len(),
            2,
            ".lua → 开 viewer 签 (spec: Read-only Lua viewer handler)"
        );
        let viewer = viewer_entity(cx, &app, &path);
        let (value, readonly, lang) = cx.update(|cx| {
            let state = viewer.read(cx).state.clone();
            let state = state.read(cx);
            (
                state.value().to_string(),
                !state.is_editable(),
                state.language_name(),
            )
        });
        assert!(
            value.contains("local function lua_probe()"),
            "viewer 灌入 lua 内容: {value:?}"
        );
        assert!(readonly, "状态侧 readonly (spec: SHALL NOT permit modifying)");
        assert_eq!(lang, "lua", "language(\"lua\") 生效 — syntect Lua 高亮选中");

        // tab 标题 = 文件名 (spec: titled with the file's name)
        let title = cx.update(|cx| viewer.read(cx).title.clone());
        let expected = std::path::Path::new(&path)
            .file_name()
            .unwrap()
            .to_string_lossy()
            .into_owned();
        assert_eq!(title.to_string(), expected, "tab 标题 = 文件名");

        // 键入不得改 buffer (spec scenario: Lua tab is read-only)
        let viewer_focus = cx.update(|cx| viewer.read(cx).focus_handle(cx));
        cx.update_window(handle, |_, window, cx| {
            viewer_focus.clone().focus(window, cx);
        })
        .expect("update window");
        cx.run_until_parked();
        cx.update_window(handle, |_, window, cx| {
            let mut scope = window.within("viewer-pane");
            scope.input("HACKED", cx);
        })
        .expect("update window");
        cx.run_until_parked();
        let value_after = cx.update(|cx| viewer.read(cx).state.read(cx).value().to_string());
        assert_eq!(value_after, value, "readonly lua viewer 键入后内容不变");
        let _ = render(handle, cx);
    }

    /// 4.2: 同一 `.lua` 开两次 → 不重开, 聚焦既有签 (spec scenario:
    /// Lua tab is read-only and deduplicated)。
    #[gpui_kit::test]
    fn lua_open_twice_yields_one_tab_and_focuses(cx: &mut TestAppContext) {
        let (handle, app) = open_app(cx);
        let path = write_temp_file("lua-dedup", "lua", "local x = 1\n");
        let obj = || OpenObject {
            path: PathBuf::from(&path),
            kind: AssetKind::File,
        };

        open_object_in(cx, handle, &app, obj());
        let (tabs1, active1) = center_tabs(cx, &app);
        assert_eq!(tabs1.len(), 2, "console + lua viewer");
        assert_eq!(active1, 1, "新签尾插即 activate");
        let first = viewer_entity(cx, &app, &path);

        // 切回 console, 再开同一 .lua → 不新建, 聚焦既有签
        cx.update_window(handle, |_, window, cx| {
            app.update(cx, |app, cx| {
                app.dock_area.update(cx, |area, cx| {
                    area.select_panel(console_id_raw(app), window, cx)
                });
            });
        })
        .expect("update window");
        cx.run_until_parked();
        let (_, active_console) = center_tabs(cx, &app);
        assert_eq!(active_console, 0, "已切回 console");

        open_object_in(cx, handle, &app, obj());
        let (tabs2, active2) = center_tabs(cx, &app);
        assert_eq!(tabs2.len(), 2, "同 path 不重开 (spec: deduplicated)");
        assert_eq!(active2, 1, "既有 lua 签被 select_panel 聚焦");
        // dedup 表仍指向同一实体 (重开 = select, 非重建)
        let again = viewer_entity(cx, &app, &path);
        assert_eq!(again, first, "dedup → 同一实体");
        let _ = render(handle, cx);
    }

    /// 4.2: 高亮器语法集含 Lua — `two_face::syntax::extra_newlines` 是
    /// gpui-component `syntect_backend` 的 `SYNTAXES` 同源 (其自测
    /// `common_fence_names_find_a_syntax` 亦断言 "lua" 在场)。编辑器侧
    /// `language("lua")` 由上面 readonly 测试断言, 两头合起来 = 高亮链路成立。
    #[test]
    fn syntect_syntax_set_contains_lua() {
        let set = two_face::syntax::extra_newlines();
        assert!(
            set.find_syntax_by_token("lua").is_some(),
            "语法集须含 Lua (spec: displays with Lua syntax highlighting)"
        );
        // 顺带: 不能退化到纯文本 — token 命中的必须是 Lua 而非 Plain Text
        let syntax = set.find_syntax_by_token("lua").expect("lua 在场");
        assert_ne!(syntax.name, "Plain Text", "lua 不得退化为纯文本");
    }

    // ---------- md-viewer-toggle (1.3 / 2.x / 3.x / 4.x) ----------

    use crate::property_detail_manager::md_panel::{MdPanel, ViewMode};

    /// md 面板实体（dedup 表 → dock → 两跳 downcast, viewer_entity 同款）。
    fn md_panel_entity(
        cx: &mut TestAppContext,
        app: &gpui_kit::Entity<TerminalApp>,
        key: &str,
    ) -> gpui_kit::Entity<MdPanel> {
        cx.update(|cx| {
            let app = app.read(cx);
            let panel_id = *app.open_tabs.get(key).expect("dedup 表登记 md viewer");
            let area = app.dock_area.read(cx);
            let handle = area.panel(panel_id).expect("md viewer 在 dock 中");
            let wrapped = PanelHandle::of(handle).expect("panel_handle 包装");
            wrapped
                .panel()
                .as_any()
                .downcast_ref::<gpui_kit::Entity<MdPanel>>()
                .expect("inner 是 Entity<MdPanel>")
                .clone()
        })
    }

    fn open_md(
        cx: &mut TestAppContext,
        handle: AnyWindowHandle,
        app: &gpui_kit::Entity<TerminalApp>,
        path: &str,
    ) {
        open_object_in(
            cx,
            handle,
            app,
            OpenObject {
                path: PathBuf::from(path),
                kind: AssetKind::File,
            },
        );
    }

    /// 关闭 md 签（remove_panel; on_removed 摘 dedup — close_viewer 同款）。
    fn close_md(
        cx: &mut TestAppContext,
        handle: AnyWindowHandle,
        app: &gpui_kit::Entity<TerminalApp>,
        md: gpui_kit::Entity<MdPanel>,
    ) {
        cx.update_window(handle, |_, window, cx| {
            let area = app.read(cx).dock_area.clone();
            area.update(cx, |area, cx| area.remove_panel(md, window, cx));
        })
        .expect("update window");
        cx.run_until_parked();
    }

    #[gpui_kit::test]
    fn md_opens_rendered_with_dual_states(cx: &mut TestAppContext) {
        let (handle, app) = open_app(cx);
        let md = write_temp_file("md-open", "md", "# 标题\n\n正文 `code`");
        open_md(cx, handle, &app, &md);

        assert_eq!(center_tabs(cx, &app).0.len(), 2, ".md → 开 md viewer 签 (2.1)");
        let panel = md_panel_entity(cx, &app, &md);
        let (mode, title, has_md, has_editor) = cx.update(|cx| {
            let p = panel.read(cx);
            (
                p.view_mode,
                p.title.clone(),
                p.md_state.entity_id(),
                p.editor.entity_id(),
            )
        });
        assert_eq!(mode, ViewMode::Rendered, "默认渲染视图 (1.3, proposal 定案)");
        let expected = std::path::Path::new(&md)
            .file_name()
            .unwrap()
            .to_string_lossy()
            .into_owned();
        assert_eq!(title.to_string(), expected, "tab 标题 = 文件名");
        // 双态 state 构造期都在 (D3): entity_id 稳定即两态在场
        assert_ne!(has_md, has_editor, "两态是不同实体 (1.3)");
        let _ = render(handle, cx);
    }

    #[gpui_kit::test]
    fn md_dedup_close_reopen_resets_to_rendered(cx: &mut TestAppContext) {
        let (handle, app) = open_app(cx);
        let md = write_temp_file("md-dedup", "md", "# dedup");
        open_md(cx, handle, &app, &md);
        open_md(cx, handle, &app, &md);
        assert_eq!(
            center_tabs(cx, &app).0.len(),
            2,
            "同一 md 开两次仍单签 (2.2 dedup)"
        );

        // 切到 source (按钮点击, 端到端)
        let panel = md_panel_entity(cx, &app, &md);
        let _ = render(handle, cx);
        cx.update_window(handle, |_, window, cx| window.click("md-toggle", cx))
            .expect("click toggle");
        cx.run_until_parked();
        let mode = cx.update(|cx| panel.read(cx).view_mode);
        assert_eq!(mode, ViewMode::Source, "按钮切换到源码 (3.2)");

        // 关签 → 摘 dedup → 重开 → 回渲染 (4.2 不记忆)
        close_md(cx, handle, &app, panel);
        assert!(
            cx.update(|cx| !app.read(cx).open_tabs.contains_key(&md)),
            "关签摘 dedup (2.2)"
        );
        open_md(cx, handle, &app, &md);
        let reopened = md_panel_entity(cx, &app, &md);
        let mode = cx.update(|cx| reopened.read(cx).view_mode);
        assert_eq!(
            mode,
            ViewMode::Rendered,
            "重开回渲染视图 (spec: Reopen resets to rendered)"
        );
        let _ = render(handle, cx);
    }

    #[gpui_kit::test]
    fn md_toggle_action_dispatches_in_place(cx: &mut TestAppContext) {
        let (handle, app) = open_app(cx);
        let md = write_temp_file("md-action", "md", "# action");
        open_md(cx, handle, &app, &md);
        let panel = md_panel_entity(cx, &app, &md);
        let _ = render(handle, cx);

        // action 路径 (3.1): on_action 沿焦点路径冒泡 → 先聚焦面板再 dispatch
        let focus = cx.update(|cx| panel.read(cx).focus_handle(cx));
        cx.update_window(handle, |_, window, cx| {
            focus.clone().focus(window, cx);
        })
        .expect("focus");
        cx.run_until_parked();
        cx.update_window(handle, |_, window, cx| {
            let mut scope = window.within("md-pane");
            scope.press("secondary-shift-m", cx);
        })
        .expect("press");
        cx.run_until_parked();
        let mode = cx.update(|cx| panel.read(cx).view_mode);
        assert_eq!(mode, ViewMode::Source, "action 切到源码 (3.1)");
        assert_eq!(
            center_tabs(cx, &app).0.len(),
            2,
            "切换不重建 tab (spec: in place, 无第二签)"
        );

        // 按钮路径同 body: 再点回渲染
        cx.update_window(handle, |_, window, cx| window.click("md-toggle", cx))
            .expect("click");
        cx.run_until_parked();
        let mode = cx.update(|cx| panel.read(cx).view_mode);
        assert_eq!(mode, ViewMode::Rendered, "按钮切回渲染 (3.2)");
        let _ = render(handle, cx);
    }

    #[gpui_kit::test]
    fn md_toggle_absent_on_console_and_rs(cx: &mut TestAppContext) {
        let (handle, app) = open_app(cx);
        // console 恒为首签且默认 active (spec: permanent first tab)
        let _ = render(handle, cx);
        let has_toggle = cx.update_window(handle, |_, window, _| {
            window.try_find("md-toggle").is_some()
        })
        .expect("find");
        assert!(!has_toggle, "console 无切换按钮 (spec: no toggle)");

        // 开 rs viewer (激活该签): 同样无
        let rs = write_temp_file("md-none", "rs", "fn none() {}");
        open_object_in(
            cx,
            handle,
            &app,
            OpenObject {
                path: PathBuf::from(&rs),
                kind: AssetKind::File,
            },
        );
        let _ = render(handle, cx);
        let has_toggle = cx.update_window(handle, |_, window, _| {
            window.try_find("md-toggle").is_some()
        })
        .expect("find");
        assert!(!has_toggle, "rs viewer 无切换按钮 (spec: no toggle)");
    }

    #[gpui_kit::test]
    fn md_readonly_source_mode(cx: &mut TestAppContext) {
        let (handle, app) = open_app(cx);
        let md = write_temp_file("md-ro", "md", "# readonly probe");
        open_md(cx, handle, &app, &md);
        let panel = md_panel_entity(cx, &app, &md);
        let value = cx.update(|cx| panel.read(cx).editor.read(cx).value().to_string());
        assert!(value.contains("# readonly probe"), "source 灌入: {value:?}");

        // 切到 source (按钮), 键入不改内容 (spec: Viewer is read-only)
        let _ = render(handle, cx);
        cx.update_window(handle, |_, window, cx| window.click("md-toggle", cx))
            .expect("click");
        cx.run_until_parked();
        let focus = cx.update(|cx| panel.read(cx).focus_handle(cx));
        cx.update_window(handle, |_, window, cx| {
            focus.clone().focus(window, cx);
        })
        .expect("focus");
        cx.run_until_parked();
        cx.update_window(handle, |_, window, cx| {
            let mut scope = window.within("md-source-pane");
            scope.input("HACKED", cx);
        })
        .expect("input");
        cx.run_until_parked();
        let after = cx.update(|cx| panel.read(cx).editor.read(cx).value().to_string());
        assert_eq!(after, value, "source 模式键入后内容不变 (4.1)");
        let _ = render(handle, cx);
    }

    #[gpui_kit::test]
    fn md_rendered_view_renders_format(cx: &mut TestAppContext) {
        let (handle, app) = open_app(cx);
        let md = write_temp_file("md-render", "md", "# 大标题\n\n- 项目一");
        open_md(cx, handle, &app, &md);
        let _ = render(handle, cx);

        // 默认渲染: md-pane 在树, source pane 不在 (spec: opens rendered)
        let (in_rendered, in_source) = cx.update_window(handle, |_, window, _| {
            (window.try_find("md-pane").is_some(), window.try_find("md-source-pane").is_some())
        })
        .expect("find");
        assert!(in_rendered, "默认渲染视图元素在场 (4.1)");
        assert!(!in_source, "源码元素未挂载 (4.1)");

        // 切 source: 反转
        let panel = md_panel_entity(cx, &app, &md);
        cx.update_window(handle, |_, window, cx| window.click("md-toggle", cx))
            .expect("click");
        cx.run_until_parked();
        let _ = render(handle, cx);
        let (in_rendered, in_source) = cx.update_window(handle, |_, window, _| {
            (window.try_find("md-pane").is_some(), window.try_find("md-source-pane").is_some())
        })
        .expect("find");
        assert!(!in_rendered && in_source, "切换后源码视图元素在场 (3.2/4.1)");
        let _ = panel;
        let _ = render(handle, cx);
    }

    // ---------- 5.x 焦点/键盘跟随 active tab ----------

}
