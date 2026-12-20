    //! 右槽面板的 bin 侧集成契约: 注册走总线、渲染读镜像 —
    //! 渲染 / 展开贴回 / 渲染缓存 / 隐藏零开销 / 交互分发。
    //!
    //! 显式导入, 不用 glob — 防 `gpui::gpui_kit::*` 把属性宏内层 `#[test]`
    //! 解析到 `gpui::gpui_kit::test` → 递归爆 (app.rs 同款教训)。

    use crate::app::TerminalApp;
    use asset_subsystem::contract::AssetState;
    use crate::project_model::Project;
    use gpui::gpui_kit::test::{TestQueryExt, TestWindowExt};
    use gpui::gpui_kit::{
        AppContext, Bounds, Point, TestAppContext, WindowBounds, WindowOptions, px, size,
    };
    use std::path::{Path, PathBuf};

    /// 起完整 app（拿 weak 引用 + 真实右槽），返回 (窗口句柄, app 实体)。
    fn open_app(cx: &mut TestAppContext) -> (gpui::gpui_kit::AnyWindowHandle, gpui::gpui_kit::Entity<TerminalApp>) {
        cx.update(gpui::gpui_kit::init);
        let (handle, app) = cx.update(|cx| {
            gpui::gpui_kit::open_window(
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
        // hermetic: 清空可能的恢复态 (注册制下树只认 manager)
        app.update(cx, |app, _| {
            app.domains.workspace.set_workspace_for_test(None);
        });
        (handle, app)
    }

    // ==== `AssetManager` 观测面的继任者 (change asset-subsystem 4.5; actor
    // 化改道: change asset-kameo-actor-pilot task 4.2) ====
    // 代数/视图读**版本化快照**（VM actor 发布）；拉视图次数读面板计数；
    // 枚举次数 = VM 命令口的 register/refresh 受理数（每次受理都起一轮枚举）。

    fn view_generation(app: &TerminalApp, _cx: &gpui::gpui_kit::App) -> u64 {
        app.domains
            .asset_view(None, )
            .map(|s| s.generation)
            .unwrap_or(0)
    }

    fn view_state(app: &TerminalApp, _cx: &gpui::gpui_kit::App) -> AssetState {
        app.domains
            .asset_view(None, )
            .map(|s| s.state.clone())
            .unwrap_or(AssetState::Empty)
    }

    fn view_pulls(app: &TerminalApp, cx: &gpui::gpui_kit::App) -> usize {
        app.asset_overview.read(cx).view_pulls
    }

    // ==== 异步落地的等待（`AssetManager` 同步读的继任）====
    // actor 路推送直达 VM（无泵相位）；测试仍需等到快照落定 —— 断言
    // 不得抢在 TreeChanged typed 推送之前（服务枚举在真实线程上跑）。

    fn asset_state_of(app: &TerminalApp, _cx: &gpui::gpui_kit::App) -> AssetState {
        app.domains
            .asset_view(None, )
            .map(|s| s.state.clone())
            .unwrap_or(AssetState::Empty)
    }

    /// 树内是否含某 label（递归）。
    fn tree_has_label(state: &AssetState, label: &str) -> bool {
        fn walk(n: &asset_subsystem::contract::AssetNode, label: &str, hit: &mut bool) {
            if n.label == label {
                *hit = true;
            }
            for c in &n.children {
                walk(c, label, hit);
            }
        }
        let mut found = false;
        if let AssetState::Forest { nodes } = state {
            for n in nodes {
                walk(n, label, &mut found);
            }
        }
        found
    }

    /// 泵到镜像满足条件（默认 5s 上限）。
    fn wait_asset_state(
        cx: &mut TestAppContext,
        app: &gpui::gpui_kit::Entity<TerminalApp>,
        pred: impl Fn(&AssetState) -> bool,
        what: &str,
    ) {
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        loop {
            cx.run_until_parked();
            app.update(cx, |app, cx| app.poll_sessions(cx));
            if cx.update(|cx| pred(&asset_state_of(app.read(cx), cx))) {
                return;
            }
            assert!(
                std::time::Instant::now() < deadline,
                "资产镜像未落定: {what}"
            );
            std::thread::sleep(std::time::Duration::from_millis(4));
        }
    }

    /// 当前镜像代数（⟳ 前取样，用作"是否已重枚举"的判据）。
    fn asset_generation(app: &gpui::gpui_kit::Entity<TerminalApp>, cx: &mut TestAppContext) -> u64 {
        cx.update(|cx| view_generation(app.read(cx), cx))
    }

    /// 泵到代数推进（⟳ / 重注册生效 —— 代数在快照上，不在 `AssetState`）。
    fn wait_asset_generation(
        cx: &mut TestAppContext,
        app: &gpui::gpui_kit::Entity<TerminalApp>,
        from: u64,
        what: &str,
    ) {
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        loop {
            cx.run_until_parked();
            app.update(cx, |app, cx| app.poll_sessions(cx));
            if cx.update(|cx| view_generation(app.read(cx), cx)) > from {
                return;
            }
            assert!(
                std::time::Instant::now() < deadline,
                "资产镜像代数未推进: {what}"
            );
            std::thread::sleep(std::time::Duration::from_millis(4));
        }
    }

    /// 等 notice 域上屏指定级别的提示条（队列相位或屏上相位），返回文案 ——
    /// change `migrate-notice-to-notice-subsystem` 6.2：反馈**去处**（右下角
    /// notice vs 居中 dialog）的判据面；双域读口 `test_kit::wait_notice`
    /// 分不出去处，冒烟样本要钉到域 + 级别。
    fn wait_notice_show_text(
        cx: &mut TestAppContext,
        app: &gpui::gpui_kit::Entity<TerminalApp>,
        level: notice_subsystem::NoticeLevel,
        pred: impl Fn(&str) -> bool,
        what: &str,
    ) -> String {
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        loop {
            cx.executor().advance_clock(std::time::Duration::from_millis(
                crate::app::NOTICE_WAKE_INTERVAL_MS + 5,
            ));
            cx.run_until_parked();
            app.update(cx, |app, cx| app.poll_sessions(cx));
            let hit = cx.update(|c| {
                let a = app.read(c);
                a.domains
                    .notice
                    .peek_effects()
                    .into_iter()
                    .find_map(|e| match e {
                        notice_subsystem::Effect::Show { spec, .. }
                            if spec.level == level && pred(&spec.message) =>
                        {
                            Some(spec.message)
                        }
                        _ => None,
                    })
                    .or_else(|| {
                        a.notice_view
                            .read(c)
                            .rows()
                            .iter()
                            .find(|r| r.spec.level == level && pred(&r.spec.message))
                            .map(|r| r.spec.message.clone())
                    })
            });
            if let Some(msg) = hit {
                return msg;
            }
            assert!(std::time::Instant::now() < deadline, "{what}");
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
    }

    fn enumerate_starts(app: &TerminalApp, _cx: &gpui::gpui_kit::App) -> u64 {
        #[cfg(test)]
        {
            return (app.domains.asset_register_sends()
                + app.domains.asset_refresh_sends()) as u64;
        }
        #[cfg(not(test))]
        0
    }

    /// hermetic 临时目录 (进程 id 隔离, 先清后建)。
    fn temp_ws(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("tree-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn render(handle: gpui::gpui_kit::AnyWindowHandle, cx: &mut TestAppContext) {
        cx.update_window(handle, |_, window, cx| {
            window.render_frame(cx);
        })
        .expect("update window");
        cx.run_until_parked();
    }

    /// 写 hermetic 规则 (项目根 `.gitignore` + `.git` 标记 —
    /// 过滤源 = 项目根 git 供给; D9)。
    fn write_rules(ws: &Path, rules: &[&str]) {
        std::fs::create_dir_all(ws.join(".git")).unwrap();
        let body: String = rules.iter().map(|s| format!("{s}\n")).collect();
        std::fs::write(ws.join(".gitignore"), body).unwrap();
    }

    /// 经**总线**注册一个以 `ws` 为根的项目（change asset-subsystem 4.3 ——
    /// 取代对 `AssetManager` 的直调）。
    ///
    /// **本函数不 pump**：回执/镜像要经 app 的 50ms 泵才回，所以「不 park」
    /// 即天然保住在途态（旧测靠"同步 register 后不 park"得到的语义不变）。
    /// is_git 由 fixture 现算 (write_rules 建 `.git` = git 管理 —— 判定来自
    /// 解析标志, 不再运行时探测)。
    fn register_ws(app: &gpui::gpui_kit::Entity<TerminalApp>, ws: &Path, cx: &mut TestAppContext) {
        let project = Project::from_root_with_git(ws.to_path_buf(), ws.join(".git").exists());
        let reg = asset_subsystem::contract::AssetRegistration {
            workspace_dir: ws.to_path_buf(),
            projects: vec![project.to_registration()],
        };
        app.update(cx, |app, _| {
            let _ = app.domains.submit_asset_register(reg);
        });
    }

    /// 注册 + 规则 + 首次落地 (旧 setup_filetree 同位替换; 不再需要
    /// 活动会话 — spec: Tree scope follows registered projects)。
    fn setup_filetree(
        cx: &mut TestAppContext,
        app: &gpui::gpui_kit::Entity<TerminalApp>,
        ws: &Path,
        rules: Option<&[&str]>,
    ) {
        if let Some(r) = rules {
            write_rules(ws, r);
        }
        register_ws(app, ws, cx);
        for _ in 0..40 {
            cx.run_until_parked();
            app.update(cx, |app, cx| app.poll_sessions(cx));
            std::thread::sleep(std::time::Duration::from_millis(3));
            let landed = cx.update(|cx| {
                matches!(
                    app.read(cx).domains.asset_view(None).map(|s| s.state.clone()),
                    Some(asset_subsystem::contract::AssetState::Forest { .. })
                )
            });
            if landed { break; }
        }
        app.update(cx, |app, cx| app.notify_panels(cx));
        cx.run_until_parked();
    }

    fn click_id(handle: gpui::gpui_kit::AnyWindowHandle, id: &str, cx: &mut TestAppContext) {
        cx.update_window(handle, |_, window, cx| {
            window.click(id.to_string(), cx);
        })
        .expect("update window");
        cx.run_until_parked();
    }

    /// 5.1 渲染冒烟: 注册项目树进右槽 + header 锚点在场
    /// (was: panel_renders_stub_source — 源缝 → 注册缝)。
    #[gpui::gpui_kit::test]
    fn panel_renders_registered_tree(cx: &mut TestAppContext) {
        let (handle, app_entity) = open_app(cx);
        let ws = temp_ws("render");
        std::fs::write(ws.join("stub-top.rs"), "x").unwrap();
        setup_filetree(cx, &app_entity, &ws, None);

        render(handle, cx);
        cx.update_window(handle, |_, window, _cx| {
            assert!(
                window.try_find_by_label("stub-top.rs").is_some(),
                "注册项目的文件应渲染进右槽"
            );
            assert!(
                window.try_find("tree-title").is_some(),
                "header 标题锚点在场"
            );
            assert!(
                window.try_find("tree-refresh").is_some(),
                "header 刷新按钮在场"
            );
        })
        .expect("update window");
    }

    /// DTO→TreeItem 适配 roundtrip: 顶层可见、默认折叠、展开贴回集合。
    #[gpui::gpui_kit::test]
    fn tree_adapter_roundtrip(cx: &mut TestAppContext) {
        let (handle, app_entity) = open_app(cx);
        let ws = temp_ws("adapter");
        std::fs::create_dir_all(ws.join("stub-dir")).unwrap();
        std::fs::write(ws.join("stub-dir/stub-app.rs"), "x").unwrap();
        std::fs::write(ws.join("stub-top.rs"), "x").unwrap();
        setup_filetree(cx, &app_entity, &ws, None);

        render(handle, cx);
        // 模型行 (Project/Module) 默认展开 → ws 顶层条目首屏即可见;
        // 普通目录 (stub-dir) 默认折叠 → 其子不渲染
        cx.update_window(handle, |_, window, _cx| {
            assert!(window.try_find_by_label("stub-dir").is_some(), "顶层目录在场");
            assert!(window.try_find_by_label("stub-top.rs").is_some(), "顶层文件在场");
            assert!(
                window.try_find_by_label("stub-app.rs").is_none(),
                "折叠时子节点不渲染"
            );
        })
        .expect("update window");

        // 展开: 库内置切换 + TreeEvent → 面板集合同步
        let dir_cell = format!("cell-{}", ws.join("stub-dir").display());
        click_id(handle, &dir_cell, cx);
        render(handle, cx);
        cx.update_window(handle, |_, window, _cx| {
            assert!(
                window.try_find_by_label("stub-app.rs").is_some(),
                "展开后子节点渲染"
            );
        })
        .expect("update window");
        app_entity.update(cx, |app, cx| {
            let panel = app.asset_overview.read(cx);
            assert!(
                panel.expanded.contains(&format!("{}", ws.join("stub-dir").display())),
                "展开态集合应记录该目录"
            );
            assert!(
                panel.dir_ids.contains(&format!("{}", ws.join("stub-dir").display())),
                "目录 id 集合应含该目录"
            );
        });

        // 折叠: 视图与集合同时收回
        click_id(handle, &dir_cell, cx);
        render(handle, cx);
        cx.update_window(handle, |_, window, _cx| {
            assert!(
                window.try_find_by_label("stub-app.rs").is_none(),
                "折叠后子节点不渲染"
            );
        })
        .expect("update window");
        app_entity.update(cx, |app, cx| {
            let panel = app.asset_overview.read(cx);
            assert!(
                !panel
                    .expanded
                    .contains(&format!("{}", ws.join("stub-dir").display())),
                "折叠后集合应移除该目录"
            );
        });
    }

    /// 5.3 (spec: Tree scope follows registered projects / Session
    /// switching leaves the tree alone): 树只认注册集 — **无任何活动
    /// 会话**照样渲染; 会话状态从不进入 manager 的失效输入 (枚举只由
    /// 注册/⟳ 触发, 见 in-flight 测试), 二者解耦即覆盖"切会话不重扫"。
    #[gpui::gpui_kit::test]
    fn tree_shows_registered_projects_without_active_session(cx: &mut TestAppContext) {
        let (handle, app_entity) = open_app(cx);
        let ws = temp_ws("no-session");
        std::fs::write(ws.join("no-session-file.txt"), "x").unwrap();
        setup_filetree(cx, &app_entity, &ws, None);

        let (active, registered) = cx.update(|cx| {
            let app = app_entity.read(cx);
            (app.active_session(cx), app.domains.workspace_of(None).workspace.is_some())
        });
        assert!(active.is_none(), "无活动会话");
        assert!(!registered, "甚至无需工作区实体 — 注册即可显树");

        render(handle, cx);
        cx.update_window(handle, |_, window, _cx| {
            assert!(
                window.try_find_by_label("no-session-file.txt").is_some(),
                "注册项目在无会话时照样显示"
            );
            assert!(window.try_find("tree-empty").is_none(), "非空态");
        })
        .expect("update window");
    }

    /// 5.3 (spec: No registered projects shows empty state): 零注册 → 空态。
    #[gpui::gpui_kit::test]
    fn zero_projects_shows_empty_state(cx: &mut TestAppContext) {
        let (handle, app_entity) = open_app(cx);
        render(handle, cx);
        cx.update_window(handle, |_, window, _cx| {
            assert!(
                window.try_find("tree-empty").is_some(),
                "零注册 → 空态提示"
            );
            assert!(
                window.try_find("tree-body").is_none(),
                "空态不出树体"
            );
        })
        .expect("update window");
        let _ = app_entity;
    }

    /// 5.2 (spec: Left-click open hook): 目录行 = 切展开 + 打开意图
    /// no-op; 文件行经 manager → 默认打开后端 (dedup: 两次点击恰一个签)。
    #[gpui::gpui_kit::test]
    fn file_click_invokes_open_once(cx: &mut TestAppContext) {
        let (handle, app) = open_app(cx);
        let ws = temp_ws("clicks");
        std::fs::create_dir_all(ws.join("stub-dir")).unwrap();
        std::fs::write(ws.join("stub-dir/stub-child.txt"), "x").unwrap();
        std::fs::write(ws.join("stub-top.rs"), "x").unwrap();
        setup_filetree(cx, &app, &ws, None);
        render(handle, cx);

        // 目录行: 库内置展开生效 (共存证明), 打开意图为 None → 不入 dedup
        click_id(handle, &format!("cell-{}", ws.join("stub-dir").display()), cx);
        render(handle, cx);
        cx.update_window(handle, |_, window, _cx| {
            assert!(
                window.try_find_by_label("stub-child.txt").is_some(),
                "库内置切换生效 (共存: 内容 handler 与选中/切换各跑一次)"
            );
        })
        .expect("update window");
        let dir_opened = cx.update(|cx| {
            let app = app.read(cx);
            app.tab_open(crate::vm::tabs::TabKind::File, &ws.join("stub-dir").to_string_lossy().to_string(), cx)
        });
        assert!(!dir_opened, "目录行不产生打开意图 (kind 门禁)");

        // 文件行: 点两次 → manager 打开意图 → open_object 认领 .rs →
        // 中槽 viewer 签登记; dedup 保证恰一个 (恰一次语义)
        click_id(handle, &format!("cell-{}", ws.join("stub-top.rs").display()), cx);
        click_id(handle, &format!("cell-{}", ws.join("stub-top.rs").display()), cx);
        // Tell 链等落账（决议 #1 换轨: 点击 → open_object → 域 → 泵 → 签）
        let key = ws.join("stub-top.rs").to_string_lossy().to_string();
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        let opened = loop {
            cx.executor()
                .advance_clock(std::time::Duration::from_millis(60));
            cx.run_until_parked();
            let ok = cx.update(|cx| {
                let app = app.read(cx);
                app.tab_open(crate::vm::tabs::TabKind::File, &key, cx)
                    && app.tabs.read(cx).members(crate::vm::tabs::Slot::Center).len() == 2
            });
            if ok {
                break true;
            }
            if std::time::Instant::now() > deadline {
                break false;
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        };
        assert!(
            opened,
            "文件行点击端到端分发到 open_object (.rs → viewer 签, 恰一个)"
        );
    }

    /// 树行点击不夺键盘: console active 时点未认领行 → 焦点回终端面板
    /// (was tree_click_keeps_keyboard_with_session — 会话依赖已除)。
    #[gpui::gpui_kit::test]
    fn tree_click_keeps_keyboard_with_console_tab(cx: &mut TestAppContext) {
        use gpui::gpui_kit::Focusable;

        let (handle, app) = open_app(cx);
        let ws = temp_ws("kbd");
        std::fs::create_dir_all(ws.join("stub-dir")).unwrap();
        setup_filetree(cx, &app, &ws, None);
        render(handle, cx);

        let term_focus = cx.update(|cx| app.read(cx).console_surface.read(cx).focus_handle(cx));
        let tree_focus = cx.update(|cx| app.read(cx).asset_overview.read(cx).focus_handle(cx));

        // 模拟 dock TabGroup 把焦点交给树面板 (spike E2)
        cx.update_window(handle, |_, window, cx| {
            tree_focus.clone().focus(window, cx);
        })
        .expect("update window");
        cx.run_until_parked();

        // 点目录行 (无打开意图) → 根级 on_click 冒泡把键盘/IME 交回
        // active tab 面板 = 终端面板 (design D6-3)
        click_id(handle, &format!("cell-{}", ws.join("stub-dir").display()), cx);

        let focused = cx.update_window(handle, |_, window, cx| window.focused(cx))
            .expect("update window");
        assert_eq!(
            focused,
            Some(term_focus),
            "console active 时树行点击后键盘焦点必须回到终端面板 (spec: 键盘转发 — 树不持焦)"
        );
    }

    /// viewer active 时树行点击 → 焦点交回 viewer 面板 (design D6-3)。
    #[gpui::gpui_kit::test]
    fn tree_click_moves_keyboard_to_viewer_tab(cx: &mut TestAppContext) {
        use gpui::gpui_kit::Focusable;

        let (handle, app) = open_app(cx);
        let ws = temp_ws("kbd-viewer");
        std::fs::write(ws.join("stub-top.rs"), "x").unwrap();
        setup_filetree(cx, &app, &ws, None);
        render(handle, cx);

        let term_focus = cx.update(|cx| app.read(cx).console_surface.read(cx).focus_handle(cx));

        // 点 .rs 行 → open 分发 → viewer 签开且成 active tab（Tell 链等落账）
        click_id(handle, &format!("cell-{}", ws.join("stub-top.rs").display()), cx);
        let key = ws.join("stub-top.rs").to_string_lossy().to_string();
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        loop {
            cx.executor()
                .advance_clock(std::time::Duration::from_millis(60));
            cx.run_until_parked();
            let opened = cx.update(|cx| {
                app.read(cx)
                    .tab_open(crate::vm::tabs::TabKind::File, &key, cx)
            });
            if opened {
                break;
            }
            assert!(
                std::time::Instant::now() < deadline,
                "等链超时: 点 .rs 行应开 viewer 签"
            );
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        render(handle, cx);

        let viewer_focus = cx.update(|cx| {
            let app = app.read(cx);
            let panel_id = app
                .tab_panel_id(
                    crate::vm::tabs::TabKind::File,
                    &ws.join("stub-top.rs").to_string_lossy().to_string(),
                    cx,
                )
                .expect("点 .rs 行应开 viewer 签");
            let area = app.dock_area.read(cx);
            area.panel(panel_id)
                .expect("viewer 面板在 dock 中")
                .focus_handle(cx)
        });
        assert_ne!(viewer_focus, term_focus, "viewer 焦点 handle 必须区别于终端");

        // 模拟 dock TabGroup 把焦点交给 viewer (tab 切换内建行为)
        cx.update_window(handle, |_, window, cx| {
            viewer_focus.clone().focus(window, cx);
        })
        .expect("update window");
        cx.run_until_parked();

        // 重复点已开行 (dedup 聚焦不换面板) → 冒泡交回 viewer
        click_id(handle, &format!("cell-{}", ws.join("stub-top.rs").display()), cx);

        let focused = cx.update_window(handle, |_, window, cx| window.focused(cx))
            .expect("update window");
        assert_eq!(
            focused,
            Some(viewer_focus),
            "viewer active 时树行点击后焦点必须交回 viewer 面板"
        );
        assert_ne!(focused, Some(term_focus), "焦点不得落回终端面板");
    }

    /// 5.2 (spec: Right-click context menu): 菜单项全部来自 manager
    /// (v1: 复制路径 + 在 Finder 显示, 库不自造项)。
    #[gpui::gpui_kit::test]
    fn right_click_shows_asset_menu(cx: &mut TestAppContext) {
        use gpui::gpui_kit::Role;

        let (handle, app) = open_app(cx);
        let ws = temp_ws("menu");
        std::fs::write(ws.join("stub-top.rs"), "x").unwrap();
        setup_filetree(cx, &app, &ws, None);
        render(handle, cx);

        cx.update_window(handle, |_, window, cx| {
            window.right_click(format!("cell-{}", ws.join("stub-top.rs").display()), cx);
        })
        .expect("update window");
        cx.run_until_parked();
        render(handle, cx);

        cx.update_window(handle, |_, window, _cx| {
            let items = window.find_all_by_role(Role::MenuItem);
            assert_eq!(
                items.len(),
                2,
                "右键菜单项应全部由镜像视图派生 (v1 两项)"
            );
        })
        .expect("update window");
    }

    /// 5.2: 菜单项点击 → manager execute → CopyText 效果 → 面板写剪贴板。
    /// (效果映射本身在同包 `manager` 测试断言 — 源缝的继任。)
    #[gpui::gpui_kit::test]
    fn copy_path_writes_clipboard(cx: &mut TestAppContext) {
        use gpui::gpui_kit::Role;

        let (handle, app) = open_app(cx);
        let ws = temp_ws("copy");
        std::fs::write(ws.join("stub-top.rs"), "x").unwrap();
        setup_filetree(cx, &app, &ws, None);
        render(handle, cx);

        cx.update_window(handle, |_, window, cx| {
            window.right_click(format!("cell-{}", ws.join("stub-top.rs").display()), cx);
        })
        .expect("update window");
        cx.run_until_parked();
        render(handle, cx);

        // task 6.2 基线: 视图执行的动作**不产生任何服务消息**
        let (reg0, ref0) = cx.update(|cx| {
            let app = app.read(cx);
            (
                app.domains.asset_register_sends(),
                app.domains.asset_refresh_sends(),
            )
        });

        // 点击第一项 (复制路径) → 服务声明的动作由**面板**执行 → 写剪贴板
        let item_id = cx.update_window(handle, |_, window, _cx| {
            let items = window.find_all_by_role(Role::MenuItem);
            assert!(!items.is_empty(), "菜单项应可寻址");
            items[0].path().last().expect("菜单项路径").clone()
        })
        .expect("update window");
        // 菜单项 id 是索引 (Integer(0)), 与树行撞 — 限定 popup-menu 子树
        cx.update_window(handle, |_, window, cx| {
            let mut menu = window.within("popup-menu");
            menu.click(item_id, cx);
        })
        .expect("update window");
        cx.run_until_parked();

        let text = cx.update(|cx| cx.read_from_clipboard())
            .and_then(|item| item.text());
        assert_eq!(
            text.as_deref(),
            Some(format!("{}", ws.join("stub-top.rs").display())).as_deref(),
            "复制路径效果应把行的绝对路径写进剪贴板 (服务声明 → 面板执行 → CopyText)"
        );

        // ---- task 6.2 不变量: 全程 0 条服务消息 ----
        let (reg1, ref1, act) = cx.update(|cx| {
            let app = app.read(cx);
            (
                app.domains.asset_register_sends(),
                app.domains.asset_refresh_sends(),
                app.domains.asset_action_sends(),
            )
        });
        assert_eq!(act, 0, "视图执行的动作不得发 invoke (design D5)");
        assert_eq!(reg1, reg0, "激活菜单项不得触发重新注册");
        assert_eq!(ref1, ref0, "激活菜单项不得触发刷新");
    }

    /// task 6.3 (spec: … SHALL declare no actions on project rows):
    /// Project 行是分组头 —— 服务不为它声明动作 ⇒ 右键无菜单。
    #[gpui::gpui_kit::test]
    fn project_row_offers_no_context_menu(cx: &mut TestAppContext) {
        use gpui::gpui_kit::Role;

        let (handle, app) = open_app(cx);
        let ws = temp_ws("projmenu");
        std::fs::write(ws.join("stub-top.rs"), "x").unwrap();
        setup_filetree(cx, &app, &ws, None);
        render(handle, cx);

        // Project 行 id = `project://<绝对路径>`
        let pid = asset_subsystem::contract::project_id(&ws);
        cx.update_window(handle, |_, window, cx| {
            window.right_click(format!("cell-{pid}"), cx);
        })
        .expect("update window");
        cx.run_until_parked();
        render(handle, cx);

        cx.update_window(handle, |_, window, _cx| {
            let items = window.find_all_by_role(Role::MenuItem);
            assert!(
                items.is_empty(),
                "Project 行不声明动作 ⇒ 右键无菜单, 实得 {} 项",
                items.len()
            );
        })
        .expect("update window");
    }

    /// 3.2→5.x (spec: Data-change notification is O(1) / Unchanged view
    /// serves from cache): 代数未变的通知不得拉视图 — manager.view_pulls
    /// 计数 spy; 缓存视图照常渲染。
    #[gpui::gpui_kit::test]
    fn unchanged_epoch_notification_does_not_rebuild_view(cx: &mut TestAppContext) {
        let (handle, app_entity) = open_app(cx);
        let ws = temp_ws("epoch");
        std::fs::write(ws.join("stub-top.rs"), "x").unwrap();
        setup_filetree(cx, &app_entity, &ws, None);
        render(handle, cx); // 首次同步 (setup 的清场通知 + 落地通知各拉一次)

        let (pulls0, gen0) = cx.update(|cx| {
            let __app = app_entity.read(cx);
            (view_pulls(__app, cx), view_generation(__app, cx))
        });
        assert!(pulls0 >= 1, "首次同步后已拉过视图: {pulls0}");

        for _ in 0..5 {
            app_entity.update(cx, |app, cx| app.notify_panels(cx));
            cx.run_until_parked();
        }
        let (pulls1, gen1) = cx.update(|cx| {
            let __app = app_entity.read(cx);
            (view_pulls(__app, cx), view_generation(__app, cx))
        });
        assert_eq!(
            pulls1, pulls0,
            "代数未变的 5 次通知一次都不得拉视图 (spec: O(1) notification)"
        );
        assert_eq!(gen1, gen0, "通知不推进代数");

        // 未重建不等于不渲染: 面板仍从缓存出内容
        render(handle, cx);
        cx.update_window(handle, |_, window, _cx| {
            assert!(
                window.try_find_by_label("stub-top.rs").is_some(),
                "缓存视图照常渲染"
            );
        })
        .expect("update window");
    }

    /// change asset-kameo-actor-pilot task 4.1 (design D6): wake 前台任务 —
    /// 版本翻转 → **一个查检间隔至多一次**同步 (burst 合并), 空闲拍零工作;
    /// `advance_clock` 确定性驱动 (gpui 虚拟时钟, log_viewer 同款模板)。
    #[gpui::gpui_kit::test]
    fn wake_task_coalesces_burst_per_interval(cx: &mut TestAppContext) {
        let (_handle, app) = open_app(cx);
        let ws = temp_ws("wake");
        std::fs::write(ws.join("w1.txt"), "x").unwrap();
        std::fs::write(ws.join("w2.txt"), "y").unwrap();

        register_ws(&app, &ws, cx);
        // 服务端两版 (失效 +1、落地 +1) 在真实线程上发布 —— 墙钟等待落定
        let t0 = std::time::Instant::now();
        loop {
            let ready = cx.update(|cx| {
                app.read(cx)
                    .domains
                    .asset_view(None)
                    .is_some_and(|t| matches!(t.state, AssetState::Forest { .. }))
            });
            if ready {
                break;
            }
            assert!(
                t0.elapsed() < std::time::Duration::from_secs(5),
                "推送应直达 VM 快照 (无泵依赖)"
            );
            std::thread::sleep(std::time::Duration::from_millis(4));
        }
        // 面板尚未同步 (wake 未走): 取基线
        let pulls0 = cx.update(|cx| view_pulls(app.read(cx), cx));
        // 推进一个查检间隔: 两版已积压 ⇒ **一次**同步 (合并判据)
        cx.executor().advance_clock(std::time::Duration::from_millis(
            crate::app::ASSET_WAKE_INTERVAL_MS + 5,
        ));
        cx.run_until_parked();
        let pulls1 = cx.update(|cx| view_pulls(app.read(cx), cx));
        assert_eq!(pulls1 - pulls0, 1, "burst 合并: 多版积压恰一次同步");
        // 空闲拍: 无新版 → 零工作 (spec: burst … re-render once per interval)
        cx.executor().advance_clock(std::time::Duration::from_millis(200));
        cx.run_until_parked();
        let pulls2 = cx.update(|cx| view_pulls(app.read(cx), cx));
        assert_eq!(pulls2, pulls1, "空闲拍零唤醒");
        let _ = std::fs::remove_dir_all(&ws);
    }

    /// change asset-kameo-actor-pilot task 6.1 **链 1 验收样本**: 服务推达
    /// (VM 发布快照) → 面板上屏的**相位开销 ≤ 一个 wake 查检间隔** ——
    /// 旧链要吃 B4 排队 (0-50ms 泵) + B5 通知相位 (再 0-50ms), 合计最多
    /// 白等 100ms; 新链零泵依赖: 版本落定后推进**恰好一个间隔**的虚拟
    /// 时钟, 同步必须已发生。
    #[gpui::gpui_kit::test]
    fn chain1_wake_phase_bounded_by_single_interval(cx: &mut TestAppContext) {
        let (_handle, app) = open_app(cx);
        let ws = temp_ws("phase");
        std::fs::write(ws.join("p.txt"), "x").unwrap();
        register_ws(&app, &ws, cx);
        // 真实线程: 等到版本落定 (此刻面板必然还未同步 —— wake 未走)
        let t0 = std::time::Instant::now();
        loop {
            let (ready, pulls) = cx.update(|cx| {
                let a = app.read(cx);
                (
                    a.domains
                        .asset_view(None)
                        .is_some_and(|t| matches!(t.state, AssetState::Forest { .. })),
                    view_pulls(a, cx),
                )
            });
            if ready {
                assert_eq!(pulls, 0, "版本刚落定、wake 拍未走 → 面板未同步");
                break;
            }
            assert!(t0.elapsed() < std::time::Duration::from_secs(5), "推送应直达");
            std::thread::sleep(std::time::Duration::from_millis(4));
        }
        // **一个查检间隔**内上屏 (旧链此段白等 50-100ms)
        cx.executor()
            .advance_clock(std::time::Duration::from_millis(
                crate::app::ASSET_WAKE_INTERVAL_MS + 5,
            ));
        cx.run_until_parked();
        let pulls = cx.update(|cx| view_pulls(app.read(cx), cx));
        assert_eq!(pulls, 1, "相位开销 ≤ 一个 wake 间隔 (链 1 验收)");
        let _ = std::fs::remove_dir_all(&ws);
    }

    /// change asset-kameo-actor-pilot task 6.3 **fail-fast 端到端**:
    /// VM 信箱灌满 → 命令**立即失败** (调用方不等待) → 观测口计数可见 +
    /// 旧命令积压不清 (放行后照常消费, 有界不是死锁)。
    #[gpui::gpui_kit::test]
    fn vm_mailbox_overflow_fails_fast_end_to_end(cx: &mut TestAppContext) {
        let (_handle, app) = open_app(cx);
        let ws = temp_ws("ff-e2e");
        std::fs::write(ws.join("a.txt"), "x").unwrap();
        let reg = || {
            asset_subsystem::contract::AssetRegistration {
                workspace_dir: ws.clone(),
                projects: vec![asset_subsystem::contract::ProjectRegistration {
                    name: "p".into(),
                    root: ws.clone(),
                    is_git: false,
                    modules: vec![asset_subsystem::contract::ModuleRegistration {
                        name: "p".into(),
                        root: ws.clone(),
                        children: Vec::new(),
                    }],
                }],
            }
        };
        // 紧循环灌命令 (不同输入绕开 VM 零动作短路): 满即败, 全程不等待
        let start = std::time::Instant::now();
        let mut accepted = 0usize;
        let mut rejected = 0usize;
        while rejected < 3 && accepted < 4096 {
            let mut r = reg();
            r.projects[0].name = format!("p{accepted}");
            r.projects[0].modules[0].name = format!("p{accepted}");
            if app.update(cx, |app, _cx| app.domains.submit_asset_register(r).is_ok()) {
                accepted += 1;
            } else {
                rejected += 1;
            }
        }
        let elapsed = start.elapsed();
        assert!(rejected >= 3, "命令面必须有投递即败 (信箱 64 深), 实收 accepted={accepted}");
        assert!(
            elapsed < std::time::Duration::from_millis(200),
            "满信箱不得让调用方等待 (fail-fast, design D4): {elapsed:?}"
        );
        let fails = cx.update(|cx| app.read(cx).domains.asset.counters().failed_sends);
        assert!(fails >= 3, "投递失败计入薄观测口 (不留暗账), 实为 {fails}");
        // 有界 ≠ 死锁: 放行后 VM 照常消费, 快照正常发布
        let t0 = std::time::Instant::now();
        loop {
            let v = cx.update(|cx| app.read(cx).domains.asset.version());
            if v > 0 {
                break;
            }
            assert!(t0.elapsed() < std::time::Duration::from_secs(5), "积压必须被消费");
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        let _ = std::fs::remove_dir_all(&ws);
    }

    /// change asset-kameo-actor-pilot task 5.1 (D9): actor 路故障不留暗账 —
    /// 服务实例 unload 后 ⟳: **效果消息点名回显** (change
    /// `retire-notice-merge-dialog` 后 = dialog 通知框) + 投递/ask 失败
    /// 计数进 MetricsVM 采样 (debug 签总线健康语义等价、来源换位)。
    #[gpui::gpui_kit::test]
    fn actor_failures_surface_in_notice_and_health(cx: &mut TestAppContext) {
        let (_handle, app) = open_app(cx);
        let ws = temp_ws("failvis");
        std::fs::write(ws.join("f.txt"), "x").unwrap();
        register_ws(&app, &ws, cx);
        wait_asset_state(
            cx,
            &app,
            |st| matches!(st, AssetState::Forest { .. }),
            "首注册落地",
        );

        // 故障注入: kill asset 服务 actor (VM 持旧句柄 ⇒ ask 即时失败)
        // —— change retire-router-vml: 直起等价的故障注入缝。
        app.update(cx, |app, _cx| {
            app.domains.kill_asset_for_test();
        });

        // ⟳ → VM ask 失败 → **notice 域 Error 提示条**（6.2 样本①：
        // 右下角红条 —— 去处与级别都钉到域，双域读口分不出去处）
        app.update(cx, |app, cx| app.refresh_assets(cx));
        let text = wait_notice_show_text(
            cx,
            &app,
            notice_subsystem::NoticeLevel::Error,
            |t| t.contains("刷新资产失败"),
            "刷新失败的 Error 提示条须落 notice 域",
        );
        assert!(text.contains("刷新资产失败"), "点名刷新操作: {text}");
        // 观测口: ask 失败计数进 MetricsVM 采样 (泵拍)
        let fails0 = cx.update(|cx| app.read(cx).domains.asset.counters().failed_sends);
        assert!(fails0 >= 1, "投递/ask 失败计入薄观测口");
        // change retire-router-vml 4.2: actor 计数采样迁 threads section
        // 可见时路径 —— 本钉直喂采样口 (驱动缝适配, 断言值零改写)。
        app.update(cx, |app, cx| {
            let c = app.domains.asset.counters();
            app.domains
                .sample_actor(Some(cx), "asset", c.failed_sends, c.ask_timeouts);
        });
        cx.update(|cx| {
            let vm = app.read(cx).domains.metrics_of(None);
            assert_eq!(vm.actor_counts.get("asset").map(|c| c.send_fails).unwrap_or(0), fails0, "debug 面读数 = actor 计数");
        });
        let _ = std::fs::remove_dir_all(&ws);
    }

    /// change `migrate-notice-to-notice-subsystem` 3.3 / design D4.1：注册
    /// 自愈重试中的失败 → **notice Warning 级**提示条（级别由效果变体
    /// `Retrying` 携带、bin 泵唯一映射），而非居中红卡。
    #[gpui::gpui_kit::test]
    fn register_failure_surfaces_as_warning_notice(cx: &mut TestAppContext) {
        let (_handle, app) = open_app(cx);
        let ws = temp_ws("reg-warn");
        std::fs::write(ws.join("f.txt"), "x").unwrap();
        register_ws(&app, &ws, cx);
        wait_asset_state(
            cx,
            &app,
            |st| matches!(st, AssetState::Forest { .. }),
            "首注册落地",
        );

        // 故障注入: kill asset 服务 (VM 持旧句柄 ⇒ 下一次 ask 即败)
        app.update(cx, |app, _| {
            app.domains.kill_asset_for_test();
        });
        // 新输入注册 → ask 失败 → register_failed → Retrying 效果 → 泵 → Warning
        let ws2 = temp_ws("reg-warn-2");
        std::fs::write(ws2.join("f.txt"), "x").unwrap();
        register_ws(&app, &ws2, cx);

        let warn = wait_notice_show_text(
            cx,
            &app,
            notice_subsystem::NoticeLevel::Warning,
            |t| t.contains("资产注册失败"),
            "注册失败的 Warning 提示条未落",
        );
        assert!(warn.contains("资产注册失败"), "点名注册失败: {warn}");
        let _ = std::fs::remove_dir_all(&ws);
        let _ = std::fs::remove_dir_all(&ws2);
    }

    /// 5.x (spec: In-flight enumeration is not restarted by notifications):
    /// 注册后枚举在途期间的连续数据通知 — 恰一次枚举、代数不动;
    /// pump 后单次落地上屏。
    #[gpui::gpui_kit::test]
    fn notifications_during_inflight_start_exactly_one_enumeration(
        cx: &mut TestAppContext,
    ) {
        let (handle, app) = open_app(cx);
        let ws = temp_ws("slowscan");
        std::fs::write(ws.join("slow-a.txt"), "x").unwrap();

        // 注册 → 枚举启动; 不 pump → 后台枚举保持在途
        register_ws(&app, &ws, cx);
        let (starts0, gen_inflight, view) = cx.update(|cx| {
            let __app = app.read(cx);
            (
                enumerate_starts(__app, cx),
                view_generation(__app, cx),
                view_state(__app, cx),
            )
        });
        assert_eq!(starts0, 1, "注册恰启动一次枚举");
        assert!(
            matches!(view, AssetState::Empty),
            "枚举在途: 尚未落地 (view = 清场后的 Empty)"
        );

        // 在途期间的连续帧 (打字消费): 5 次数据通知
        let tree = cx.update(|cx| app.read(cx).asset_overview.clone());
        for _ in 0..5 {
            tree.update(cx, |panel, cx| panel.on_data_changed(cx));
        }
        let (starts1, gen_after) = cx.update(|cx| {
            let __app = app.read(cx);
            (enumerate_starts(__app, cx), view_generation(__app, cx))
        });
        assert_eq!(starts1, 1, "在途枚举不得被通知重启 (恰一次)");
        // actor 化后推送直达 (无泵相位): 真枚举可能在窗口内合法落地 ——
        // 代数至多走完"清场 +1、落地 +1"两步; **通知本身零失效**是 spec
        // "In-flight enumeration is not restarted by notifications" 的
        // wake 协议等价判据 (旧断言"代数不动"吃的是泵滞后的运气)。
        assert!(
            gen_after - gen_inflight <= 2,
            "通知不得触发现效: 窗口内至多 register 清场 + 一次落地, 实际增量={}",
            gen_after - gen_inflight
        );

        // 总线异步: 泵到镜像真含该文件 → 再断言"落地不增枚举数"
        wait_asset_state(
            cx,
            &app,
            |st| tree_has_label(st, "slow-a.txt"),
            "枚举落地后文件进镜像",
        );
        let starts2 = cx.update(|cx| enumerate_starts(app.read(cx), cx));
        assert_eq!(starts2, 1, "落地不增枚举数 (single completion)");
        render(handle, cx);
        cx.update_window(handle, |_, window, _cx| {
            assert!(
                window.try_find_by_label("slow-a.txt").is_some(),
                "枚举落地后文件上屏"
            );
        })
        .expect("update window");
    }

    /// spec: Explicit refresh still restarts — 在途期间 ⟳ 必须启动新枚举。
    #[gpui::gpui_kit::test]
    fn explicit_refresh_restarts_inflight_enumeration(cx: &mut TestAppContext) {
        let (handle, app) = open_app(cx);
        let ws = temp_ws("explicit-restart");
        std::fs::write(ws.join("restart-a.txt"), "x").unwrap();

        register_ws(&app, &ws, cx); // 不 park: 在途
        assert_eq!(cx.update(|cx| enumerate_starts(app.read(cx), cx)), 1);

        // 显式刷新 (⟳ 处理器同路径 app.refresh_assets) → 必须重启
        app.update(cx, |app, cx| app.refresh_assets(cx));
        assert_eq!(
            cx.update(|cx| enumerate_starts(app.read(cx), cx)),
            2,
            "显式刷新在在途期间仍启动新枚举 (spec)"
        );

        wait_asset_state(
            cx,
            &app,
            |st| tree_has_label(st, "restart-a.txt"),
            "重启后的枚举内容落地",
        );
        assert_eq!(cx.update(|cx| enumerate_starts(app.read(cx), cx)), 2);
        render(handle, cx);
        cx.update_window(handle, |_, window, _cx| {
            assert!(
                window.try_find_by_label("restart-a.txt").is_some(),
                "重启后的枚举内容上屏"
            );
        })
        .expect("update window");
    }

    /// 5.1 (spec: Hidden panel costs nothing per frame): 右 dock 关闭期间
    /// 的数据通知不得拉视图/触碰枚举; 重开渲染缓存内容且不触发刷新。
    #[gpui::gpui_kit::test]
    fn hidden_panel_notifications_do_no_work(cx: &mut TestAppContext) {
        let (handle, app_entity) = open_app(cx);
        let ws = temp_ws("hidden");
        std::fs::write(ws.join("stub-top.rs"), "x").unwrap();
        setup_filetree(cx, &app_entity, &ws, None);
        render(handle, cx); // 可见状态: tree-close 按钮在帧中

        // 关闭右 dock (× → close_right_dock); 再渲一帧确认面板未渲染
        cx.update_window(handle, |_, window, cx| {
            window.click("tree-close".to_string(), cx)
        })
        .expect("update window");
        render(handle, cx);
        cx.update_window(handle, |_, window, _cx| {
            assert!(
                window.try_find("tree-root").is_none(),
                "dock 关闭 → 面板未渲染"
            );
        })
        .expect("update window");

        // 隐藏期间 5 次数据通知 → 零面板工作 (闸门先于一切 manager 触碰)
        let (pulls0, starts0) = cx.update(|cx| {
            let __app = app_entity.read(cx);
            (view_pulls(__app, cx), enumerate_starts(__app, cx))
        });
        for _ in 0..5 {
            app_entity.update(cx, |app, cx| app.notify_panels(cx));
            cx.run_until_parked();
        }
        let (pulls1, starts1) = cx.update(|cx| {
            let __app = app_entity.read(cx);
            (view_pulls(__app, cx), enumerate_starts(__app, cx))
        });
        assert_eq!(pulls1, pulls0, "隐藏期间不得拉视图");
        assert_eq!(starts1, starts0, "隐藏期间不得触碰枚举");

        // 重开 (toggle-dock:Right) → 渲染缓存内容, 不触发新枚举/重拉
        cx.update_window(handle, |_, window, cx| {
            window.click("toggle-dock:Right".to_string(), cx)
        })
        .expect("update window");
        render(handle, cx);
        cx.update_window(handle, |_, window, _cx| {
            assert!(
                window.try_find_by_label("stub-top.rs").is_some(),
                "重开显示缓存视图"
            );
        })
        .expect("update window");
        let (pulls2, starts2) = cx.update(|cx| {
            let __app = app_entity.read(cx);
            (view_pulls(__app, cx), enumerate_starts(__app, cx))
        });
        assert_eq!(pulls2, pulls0, "代数未变: 重开渲染不重拉视图");
        assert_eq!(starts2, starts0, "重开不触发枚举 (无重扫)");
    }

    /// 5.1 (spec: Reopening the dock shows the current tree): 隐藏期间
    /// 落地的枚举推进代数但通知被闸门拦下; 重开渲染的惰性代数检查补
    /// 同步 → 最后失效时的内容上屏, 且不因曾隐藏而重枚举。
    #[gpui::gpui_kit::test]
    fn reopen_after_hidden_shows_landed_enumeration_without_rescan(cx: &mut TestAppContext) {
        let (handle, app) = open_app(cx);
        let ws = temp_ws("reopen");
        std::fs::write(ws.join("reopen-a.txt"), "x").unwrap();
        // 总线模型下 `submit` 即起枚举 ⇒ 待枚举的文件必须先在盘上
        // (旧 manager 是 spawn 后才跑, 写晚点也能赶上 —— 时序前提变了)。
        std::fs::write(ws.join("reopen-b.txt"), "x").unwrap();

        // 注册, 不 pump → 首次枚举在途; 先渲一帧 (不 park! — 清场空态,
        // 枚举保持在途, 对齐旧测时序)
        register_ws(&app, &ws, cx);
        assert_eq!(cx.update(|cx| enumerate_starts(app.read(cx), cx)), 1);

        cx.update_window(handle, |_, window, cx| window.render_frame(cx))
            .expect("update window");
        // 关闭 dock → 确认面板未渲染 (枚举仍在途)
        cx.update_window(handle, |_, window, cx| {
            window.click("tree-close".to_string(), cx)
        })
        .expect("update window");
        cx.update_window(handle, |_, window, cx| window.render_frame(cx))
            .expect("update window");
        cx.update_window(handle, |_, window, _cx| {
            assert!(window.try_find("tree-root").is_none(), "dock 关闭 → 未渲染");
        })
        .expect("update window");

        // 隐藏期间: pump → 枚举落地 (代数推进), 落地通知被闸门拦下
        // → 面板代数仍停在隐藏前
        cx.run_until_parked();
        assert_eq!(
            cx.update(|cx| enumerate_starts(app.read(cx), cx)),
            1,
            "落地不启动新枚举"
        );

        // 隐藏期间枚举应已落地 (镜像收到 → 重开时面板才有内容)
        wait_asset_state(
            cx,
            &app,
            |st| tree_has_label(st, "reopen-a.txt") && tree_has_label(st, "reopen-b.txt"),
            "隐藏期间落地的枚举",
        );
        // 重开 → 渲染路径惰性代数检查 → 最后失效时的内容上屏
        cx.update_window(handle, |_, window, cx| {
            window.click("toggle-dock:Right".to_string(), cx)
        })
        .expect("update window");
        render(handle, cx);
        cx.update_window(handle, |_, window, _cx| {
            assert!(
                window.try_find_by_label("reopen-a.txt").is_some(),
                "重开显示最后失效时的树"
            );
            assert!(
                window.try_find_by_label("reopen-b.txt").is_some(),
                "隐藏期间落地的枚举内容也在 (代数补同步)"
            );
        })
        .expect("update window");
        assert_eq!(
            cx.update(|cx| enumerate_starts(app.read(cx), cx)),
            1,
            "重开不因曾隐藏而重枚举 (spec: no rescan)"
        );
    }

    /// spec: Refresh picks up new files — ⟳ → manager 重枚举。
    #[gpui::gpui_kit::test]
    fn refresh_picks_up_new_files(cx: &mut TestAppContext) {
        let (handle, app) = open_app(cx);
        let ws = temp_ws("refresh");
        std::fs::write(ws.join("refresh-before.txt"), "x").unwrap();
        setup_filetree(cx, &app, &ws, None);
        render(handle, cx);
        cx.update_window(handle, |_, window, _cx| {
            assert!(
                window.try_find_by_label("refresh-before.txt").is_some(),
                "首枚举后旧文件在树中 (first registration)"
            );
        })
        .expect("update window");

        // 磁盘新文件 → 点 ⟳ (显式重枚举, spec: manual refresh)
        std::fs::write(ws.join("refresh-after.txt"), "x").unwrap();
        let gen_before = asset_generation(&app, cx);
        click_id(handle, "tree-refresh", cx);
        wait_asset_generation(cx, &app, gen_before, "⟳ 重枚举落地");
        render(handle, cx);
        cx.update_window(handle, |_, window, _cx| {
            assert!(
                window.try_find_by_label("refresh-after.txt").is_some(),
                "⟳ 后新文件出现在树中"
            );
        })
        .expect("update window");
    }

    /// spec: Refresh 重读规则 — 改 .gitignore → ⟳ 生效。
    #[gpui::gpui_kit::test]
    fn refresh_rereads_rules(cx: &mut TestAppContext) {
        let (handle, app) = open_app(cx);
        let ws = temp_ws("reread");
        std::fs::write(ws.join("reread-a.txt"), "x").unwrap();
        std::fs::write(ws.join("reread-b.rs"), "x").unwrap();
        setup_filetree(cx, &app, &ws, Some(&["*.txt"]));
        render(handle, cx);
        cx.update_window(handle, |_, window, _cx| {
            assert!(
                window.try_find_by_label("reread-b.rs").is_some(),
                "未匹配规则的文件显示"
            );
            assert!(
                window.try_find_by_label("reread-a.txt").is_none(),
                "首枚举即应用规则 *.txt (a.txt 被藏)"
            );
        })
        .expect("update window");

        // 改配置文件 → ⟳ 重读规则 (spec: refresh 重读规则)
        write_rules(&ws, &["*.rs"]);
        let gen_before = asset_generation(&app, cx);
        click_id(handle, "tree-refresh", cx);
        wait_asset_state(
            cx,
            &app,
            |st| tree_has_label(st, "reread-a.txt"),
            "⟳ 重读规则后落地",
        );
        let _ = gen_before;
        render(handle, cx);
        cx.update_window(handle, |_, window, _cx| {
            assert!(
                window.try_find_by_label("reread-a.txt").is_some(),
                "新规则 *.rs 生效 → a.txt 回来"
            );
            assert!(
                window.try_find_by_label("reread-b.rs").is_none(),
                "新规则 *.rs 生效 → b.rs 被藏"
            );
        })
        .expect("update window");
    }

    /// spec: Refresh preserves expansion — ⟳ 后展开态从面板集合贴回。
    #[gpui::gpui_kit::test]
    fn refresh_preserves_expansion(cx: &mut TestAppContext) {
        let (handle, app) = open_app(cx);
        let ws = temp_ws("keepexp");
        std::fs::create_dir_all(ws.join("keepdir")).unwrap();
        std::fs::write(ws.join("keepdir/keep-child.txt"), "x").unwrap();
        setup_filetree(cx, &app, &ws, None);
        render(handle, cx);

        let dir_cell = format!("cell-{}", ws.join("keepdir").display());
        click_id(handle, &dir_cell, cx);
        render(handle, cx);
        cx.update_window(handle, |_, window, _cx| {
            assert!(
                window.try_find_by_label("keep-child.txt").is_some(),
                "展开后子文件可见"
            );
        })
        .expect("update window");

        // ⟳ 全量重枚举 → 展开态从面板集合贴回 (design D4)
        click_id(handle, "tree-refresh", cx);
        render(handle, cx);
        cx.update_window(handle, |_, window, _cx| {
            assert!(
                window.try_find_by_label("keep-child.txt").is_some(),
                "重枚举后展开态保留 (spec: Refresh preserves expansion)"
            );
        })
        .expect("update window");
        app.update(cx, |app, cx| {
            assert!(
                app.asset_overview
                    .read(cx)
                    .expanded
                    .contains(&format!("{}", ws.join("keepdir").display())),
                "expanded 集合跨刷新保留"
            );
        });
    }

    /// 5.3 (spec: Degraded view shows hint): 删根 → ⟳ → 降级提示, 不崩,
    /// 不把旧内容当现状。
    #[gpui::gpui_kit::test]
    fn deleted_root_degrades_gracefully(cx: &mut TestAppContext) {
        let (handle, app) = open_app(cx);
        let ws = temp_ws("degrade");
        std::fs::write(ws.join("degrade-x.txt"), "x").unwrap();
        setup_filetree(cx, &app, &ws, None);
        render(handle, cx);
        cx.update_window(handle, |_, window, _cx| {
            assert!(window.try_find_by_label("degrade-x.txt").is_some());
        })
        .expect("update window");

        // 删根 → ⟳ → 降级提示, 不崩, 不把旧内容当现状
        std::fs::remove_dir_all(&ws).unwrap();
        click_id(handle, "tree-refresh", cx);
        wait_asset_state(
            cx,
            &app,
            |st| matches!(st, AssetState::Degraded { .. }),
            "根不可读 → 降级态",
        );
        render(handle, cx);
        cx.update_window(handle, |_, window, _cx| {
            assert!(
                window.try_find("tree-degraded").is_some(),
                "根不可读 → 降级提示 (spec: degraded state)"
            );
            assert!(
                window.try_find_by_label("degrade-x.txt").is_none(),
                "降级不得把旧内容当现状"
            );
        })
        .expect("update window");

        // 应用仍存活: 再触发一次刷新不 panic
        click_id(handle, "tree-refresh", cx);
        render(handle, cx);
    }

    /// dock-layout delta (D9): header 摘要位已撤除 —
    /// 规则源 = 项目根 .gitignore, 头部只保留 标题 + ⟳ + 关闭。
    #[gpui::gpui_kit::test]
    fn header_has_no_rule_summary(cx: &mut TestAppContext) {
        let (handle, app) = open_app(cx);
        let ws = temp_ws("summary");
        std::fs::write(ws.join("summary-a.txt"), "x").unwrap();
        setup_filetree(cx, &app, &ws, Some(&["*.txt"]));
        render(handle, cx);

        let read_texts = |cx: &mut TestAppContext| -> Vec<String> {
            cx.update_window(handle, |_, window, _cx| {
                gpui::gpui_kit::base::test_support::texts(window)
                    .iter()
                    .map(|t| t.text().to_string())
                    .collect()
            })
            .expect("update window")
        };
        // 标题/摘要位按 id 查 (texts() 只收录 test_text 节点 — 原摘要
        // 用 test_text, 标题与结构性检查走 try_find)
        cx.update_window(handle, |_, window, _cx| {
            assert!(
                window.try_find("tree-title").is_some(),
                "header 标题在帧 (dock-layout: Header chrome present)"
            );
            assert!(
                window.try_find("tree-rules").is_none(),
                "摘要位已撤除 (dock-layout delta): tree-rules 不在帧"
            );
        })
        .expect("update window");
        let texts = read_texts(cx);
        assert!(
            !texts.iter().any(|t| t.contains("过滤:")),
            "摘要位已撤除, 不应出现规则摘要, 实际文本: {texts:?}"
        );

        // 刷新后仍无摘要 (规则变化不再映射为头部文本; ⟳ 钮仍在)
        write_rules(&ws, &["*.log"]);
        click_id(handle, "tree-refresh", cx);
        render(handle, cx);
        let texts = read_texts(cx);
        assert!(
            !texts.iter().any(|t| t.contains("过滤:")),
            "刷新后仍无摘要, 实际文本: {texts:?}"
        );
    }
    /// 7.1 全链路 (app × 面板贯通): 打开注册 → 异步枚举落树 → 过滤 →
    /// ⟳ 保展开 → 加 solution 增量 → 切换清场。
    #[gpui::gpui_kit::test]
    fn full_chain_open_rules_refresh_add_switch(cx: &mut TestAppContext) {
        let (handle, app) = open_app(cx);

        // 1. 工作区 ws1 (项目根 = ws1 自身): 被过滤的 .log + 目录 + .rs
        let ws1 = temp_ws("chain1");
        std::fs::write(ws1.join("top.rs"), "x").unwrap();
        std::fs::write(ws1.join("noise.log"), "x").unwrap();
        std::fs::create_dir_all(ws1.join("keepdir")).unwrap();
        std::fs::write(ws1.join("keepdir/child.txt"), "x").unwrap();
        // 规则在项目根 .gitignore (D9), 与 marker
        // 无涉 — 先建工作区文件后写规则即可
        crate::project_model::create_workspace_files(&ws1).unwrap();
        std::fs::write(
            crate::project_model::files::solutions_path(&ws1),
            app_core::serde_json::json!([{"type": "simple", "path": ws1}]).to_string(),
        )
        .unwrap();
        write_rules(&ws1, &["*.log"]);

        // 隔离历史: commit 会写历史, 不得污染进程共享的默认路径
        let hist = std::env::temp_dir().join(format!(
            "chain-hist-{}-{}.json",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let _ = std::fs::remove_file(&hist);
        app.update(cx, |app, _| {
            app.history_path = hist;
        });

        // 打开 → 注册 → 异步落树 → 过滤生效
        app.update(cx, |app, cx| app.begin_open(ws1.clone(), cx));
        wait_asset_state(
            cx,
            &app,
            |st| tree_has_label(st, "top.rs"),
            "打开后项目树落镜像",
        );
        render(handle, cx);
        cx.update_window(handle, |_, window, _cx| {
            assert!(
                window.try_find_by_label("top.rs").is_some(),
                "打开后项目树落屏"
            );
            assert!(
                window.try_find_by_label("noise.log").is_none(),
                "规则 *.log 在 land 时生效"
            );
            assert!(
                window
                    .try_find(format!("cell-{}", asset_subsystem::contract::project_id(&ws1)))
                    .is_some(),
                "Project 行在场"
            );
        })
        .expect("update window");

        // 展开 keepdir
        click_id(handle, &format!("cell-{}", ws1.join("keepdir").display()), cx);
        render(handle, cx);
        cx.update_window(handle, |_, window, _cx| {
            assert!(window.try_find_by_label("child.txt").is_some(), "展开可见子文件");
        })
        .expect("update window");

        // ⟳ → 保展开 + 过滤仍生效 (规则重读同值)
        click_id(handle, "tree-refresh", cx);
        render(handle, cx);
        cx.update_window(handle, |_, window, _cx| {
            assert!(
                window.try_find_by_label("child.txt").is_some(),
                "⟳ 后展开态保留"
            );
            assert!(
                window.try_find_by_label("noise.log").is_none(),
                "⟳ 后过滤仍生效"
            );
            assert!(window.try_find_by_label("top.rs").is_some());
        })
        .expect("update window");

        // 加 solution (工作区外项目) → 增量注册, 无重启 (5.2: create ask)
        let p2 = temp_ws("chain-p2");
        std::fs::write(p2.join("second.rs"), "x").unwrap();
        app.update(cx, |app, cx| app.request_create_solution_at(p2.clone(), true, true, cx));
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        loop {
            cx.run_until_parked();
            app.update(cx, |app, cx| {
                app.poll_sessions(cx);
            });
            let done = cx.update(|cx| {
                app.read(cx)
                    .domains
                    .tree_view(None, )
                    .is_some_and(|t| t.tree().projects.iter().any(|p| p.root == p2))
            });
            if done {
                break;
            }
            assert!(std::time::Instant::now() < deadline, "create p2 未落定");
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        // 总线异步: 等新项目真进镜像 (旧 manager 是同步 register)
        wait_asset_state(
            cx,
            &app,
            |st| tree_has_label(st, "second.rs"),
            "增量注册落镜像",
        );
        render(handle, cx);
        cx.update_window(handle, |_, window, _cx| {
            assert!(
                window
                    .try_find(format!("cell-{}", asset_subsystem::contract::project_id(&p2)))
                    .is_some(),
                "新注册项目行出现 (增量)"
            );
            assert!(
                window.try_find_by_label("second.rs").is_some(),
                "新项目文件落屏"
            );
        })
        .expect("update window");

        // 切换到 ws2 → 注册集整体替换 (旧项目行无残留)
        let ws2 = temp_ws("chain2");
        std::fs::write(ws2.join("only2.txt"), "x").unwrap();
        crate::project_model::create_workspace_files(&ws2).unwrap();
        std::fs::write(
            crate::project_model::files::solutions_path(&ws2),
            app_core::serde_json::json!([{"type": "simple", "path": ws2}]).to_string(),
        )
        .unwrap();
        app.update(cx, |app, cx| app.begin_open(ws2.clone(), cx));
        // 切换也是总线异步: 等新工作区真进镜像 (旧模型是同步 register)
        wait_asset_state(
            cx,
            &app,
            |st| tree_has_label(st, "only2.txt"),
            "切换后新工作区树进镜像",
        );
        render(handle, cx);
        cx.update_window(handle, |_, window, _cx| {
            assert!(
                window.try_find_by_label("only2.txt").is_some(),
                "切换后新工作区树在场"
            );
            assert!(
                window
                    .try_find(format!("cell-{}", asset_subsystem::contract::project_id(&ws2)))
                    .is_some(),
                "ws2 项目行在场"
            );
            assert!(
                window
                    .try_find(format!("cell-{}", asset_subsystem::contract::project_id(&ws1)))
                    .is_none(),
                "ws1 项目行无残留"
            );
            assert!(
                window
                    .try_find(format!("cell-{}", asset_subsystem::contract::project_id(&p2)))
                    .is_none(),
                "ws1 注册的外部项目行也无残留"
            );
            assert!(window.try_find_by_label("top.rs").is_none(), "旧树内容清空");
        })
        .expect("update window");

        // manager 侧终态: 视图只含 ws2 的一个注册
        cx.update(|cx| {
            let view = view_state(app.read(cx), cx);
            let AssetState::Forest { nodes, .. } = view else {
                panic!("切换后应为 Forest, got {view:?}")
            };
            assert_eq!(nodes.len(), 1);
            assert_eq!(nodes[0].id, asset_subsystem::contract::project_id(&ws2));
        });
    }

