//! 右槽书信面板的 **bin 侧集成测试**（change add-missive-subsystem 4.4/5.1/5.2/5.3）：
//! 它驱动 `TerminalApp::new` / 菜单入口 / 真实书信服务，crate 依赖不了 ⇒
//! 留在 `src/` 测「crate 的面板/视图在真实 app 里」。
//!
//! - 5.2：右槽 = 两张签（asset-overview + missive-view），启动时资产签 active；
//! - 5.1 spike 结论（代码实证 + 本组断言）：`render_tab_bar` 在可见面板数
//!   ≥2 时无条件走 `render_tabs`，与 `title_bar=false` 无关 —— 两面板各自
//!   自带 chrome，tab bar 仍渲染并显示各自 `title()`；
//! - 4.4：镜像里出现书信后，面板行在真实 app 里可见；
//! - 5.3：View 菜单入口关坞后重开 + 选签，不产生重复签。

use std::time::{Duration, Instant};

use gpui::gpui_kit::base::dock::PanelId;
use gpui::gpui_kit::base::dock::layout::PaneRef;
use gpui::gpui_kit::component::dock::DockPlacement;
use gpui::gpui_kit::test::TestWindowExt;
use gpui::gpui_kit::{AnyWindowHandle, AppContext, Entity, TestAppContext};

use crate::app::TerminalApp;
use crate::vm::workspace::Workspace;

fn render_texts(handle: AnyWindowHandle, cx: &mut TestAppContext) -> Vec<String> {
    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        gpui::gpui_kit::base::test_support::texts(window)
            .iter()
            .map(|t| t.text().to_string())
            .collect()
    })
    .expect("update window")
}

fn wait_until(mut cond: impl FnMut() -> bool, timeout: Duration) -> bool {
    let deadline = Instant::now() + timeout;
    loop {
        if cond() {
            return true;
        }
        if Instant::now() >= deadline {
            return false;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
}

fn temp_ws(tag: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "missives-app-{tag}-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_millis())
            .unwrap_or(0)
    ));
    std::fs::create_dir_all(&dir).expect("temp workspace");
    dir
}

/// 右槽两签 + 启动时资产签 active（dock-layout MODIFIED 场景）。
#[gpui::gpui_kit::test]
fn right_dock_hosts_asset_and_missive_tabs_with_asset_active(cx: &mut TestAppContext) {
    let (handle, app) = open_app(cx);
    render_texts(handle, cx);
    let (panels, active, asset_id, missive_id, mcp_id, open) = cx.update(|cx| {
        let app = app.read(cx);
        let area = app.dock_area.read(cx);
        let tree = area.layout(DockPlacement::Right).expect("right dock tree");
        let panels: Vec<PanelId> = tree.panels().collect();
        let mut active = None;
        tree.root().walk(&mut |node| {
            if active.is_none()
                && let PaneRef::Tabs { panels, active_ix } = node.kind()
            {
                active = panels.get(active_ix).copied();
            }
        });
        (
            panels,
            active,
            PanelId::from(app.asset_overview.entity_id()),
            PanelId::from(app.missives_panel.entity_id()),
            PanelId::from(app.mcp_panel.entity_id()),
            area.is_dock_open(DockPlacement::Right),
        )
    });
    let texts = render_texts(handle, cx);
    assert!(
        texts.iter().any(|t| t == "文件树"),
        "资产签有名字: {texts:?}"
    );
    assert!(texts.iter().any(|t| t == "书信"), "书信签有名字: {texts:?}");
    assert!(texts.iter().any(|t| t == "MCP"), "MCP 签有名字: {texts:?}");
    assert!(
        !texts.iter().any(|t| t.contains("Unnamed")),
        "三张签都不得回落到默认的 Unnamed: {texts:?}"
    );
    assert!(open, "右槽启动即可见");
    assert_eq!(panels.len(), 3, "右槽恰好三张签: {panels:?}");
    assert!(panels.contains(&asset_id), "资产签在场");
    assert!(panels.contains(&missive_id), "书信签在场");
    assert!(panels.contains(&mcp_id), "MCP 签在场");
    assert_eq!(active, Some(asset_id), "启动时资产签 active");
}

/// 4.4: 真实服务写下书信 → 镜像更新 → 面板行在真实 app 里渲染。
#[gpui::gpui_kit::test]
fn missive_panel_renders_a_missive_from_the_service_mirror(cx: &mut TestAppContext) {
    use missive_subsystem::contract::{Actor, ActorType, CreateReq};
    use missive_subsystem::ops::ParsedRequest;

    let (handle, app) = open_app(cx);
    let dir = temp_ws("mirror");

    // change retire-router-vml 3.2: bootstrap 即 available (同步) ——
    // 绑定落地帧门 (下方 gen>=2) 不变。
    // 走 app 的工作区同步单点（poll_sessions → sync_missive_workspace）。
    cx.update(|cx| {
        app.update(cx, |app, _| {
            app.domains
                .workspace
                .set_workspace_for_test(Some(Workspace::new(dir.clone())));
        })
    });
    // 等绑定落地帧（清场 gen+1、开库完成 gen+1）再发写 —— 避免
    // NoWorkspace 竞态（clean-batch 后镜像读 VM 快照口, 零泵相位）。
    let bound_landed = wait_until(
        || {
            cx.update(|cx| {
                app.update(cx, |app, cx| {
                    app.poll_sessions(cx);
                    app.domains
                        .missive_view(None)
                        .is_some_and(|v| v.generation >= 2)
                })
            })
        },
        Duration::from_secs(5),
    );
    assert!(bound_landed, "工作区绑定应落地");

    cx.update(|cx| {
        app.update(cx, |app, _| {
            assert!(
                app.domains.submit_missive_op(
                    None,
                    ParsedRequest::Create(CreateReq {
                        title: "mirror visible".into(),
                        content: "c".into(),
                        missive_type: Default::default(),
                        from_session: None,
                        to_session: None,
                        from: Actor {
                            kind: ActorType::Agent,
                            id: "agent-1".into(),
                        },
                        to: Actor {
                            kind: ActorType::User,
                            id: "operator".into(),
                        },
                        solution: None,
                        project: None,
                        prev: None,
                    }),
                ),
                "create 命令受理"
            )
        })
    });

    let seen = wait_until(
        || {
            cx.update(|cx| {
                app.update(cx, |app, cx| {
                    app.poll_sessions(cx);
                    app.domains
                        .missive_view(None)
                        .is_some_and(|v| v.missives.iter().any(|t| t.title == "mirror visible"))
                })
            })
        },
        Duration::from_secs(5),
    );
    assert!(seen, "镜像应收到新书信");

    // 选书信签并渲染（面板行读镜像）。
    cx.update_window(handle, |_, window, cx| {
        app.update(cx, |app, cx| app.show_missives_panel(window, cx));
    })
    .expect("select missives tab");
    let texts = render_texts(handle, cx);
    assert!(
        texts.iter().any(|t| t == "mirror visible"),
        "面板行在真实 app 中渲染: {texts:?}"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

/// 5.3: View > Missives 在关坞后重开右槽并选书信签；再来一次不重复建签。
#[gpui::gpui_kit::test]
fn view_menu_entry_reopens_and_focuses_without_duplicating(cx: &mut TestAppContext) {
    let (handle, app) = open_app(cx);
    let missive_id = cx.update(|cx| PanelId::from(app.read(cx).missives_panel.entity_id()));

    // 关坞（× 走 close_right_dock）。
    cx.update_window(handle, |_, window, cx| {
        app.update(cx, |app, cx| app.close_right_dock(window, cx));
    })
    .expect("close dock");
    let closed = cx.update(|cx| {
        !app.read(cx)
            .dock_area
            .read(cx)
            .is_dock_open(DockPlacement::Right)
    });
    assert!(closed, "关坞生效");

    // View > Missives → 重开 + 选签。
    cx.update_window(handle, |_, window, cx| {
        app.update(cx, |app, cx| app.show_missives_panel(window, cx));
    })
    .expect("show missives");
    let (open, panels, active) = cx.update(|cx| {
        let app = app.read(cx);
        let area = app.dock_area.read(cx);
        let tree = area.layout(DockPlacement::Right).expect("right dock tree");
        let panels: Vec<PanelId> = tree.panels().collect();
        let mut active = None;
        tree.root().walk(&mut |node| {
            if active.is_none()
                && let PaneRef::Tabs { panels, active_ix } = node.kind()
            {
                active = panels.get(active_ix).copied();
            }
        });
        (area.is_dock_open(DockPlacement::Right), panels, active)
    });
    assert!(open, "View > Missives 重开右槽");
    assert_eq!(panels.len(), 3, "不产生重复签/第二 tab group");
    assert_eq!(active, Some(missive_id), "书信签被选中");

    // 已开状态下再选一次 → 仍然两签、仍然书信 active。
    cx.update_window(handle, |_, window, cx| {
        app.update(cx, |app, cx| app.show_missives_panel(window, cx));
    })
    .expect("show missives again");
    let panels = cx.update(|cx| {
        app.read(cx)
            .dock_area
            .read(cx)
            .layout(DockPlacement::Right)
            .expect("tree")
            .panels()
            .count()
    });
    assert_eq!(panels, 3, "选签不复制");
}

/// 5.3: View > Assets 相应对称（重开 + 资产签）。
#[gpui::gpui_kit::test]
fn view_menu_assets_entry_reopens_with_asset_tab(cx: &mut TestAppContext) {
    let (handle, app) = open_app(cx);
    let asset_id = cx.update(|cx| PanelId::from(app.read(cx).asset_overview.entity_id()));
    cx.update_window(handle, |_, window, cx| {
        app.update(cx, |app, cx| app.close_right_dock(window, cx));
    })
    .expect("close");
    cx.update_window(handle, |_, window, cx| {
        app.update(cx, |app, cx| app.show_assets_panel(window, cx));
    })
    .expect("show assets");
    let (open, active) = cx.update(|cx| {
        let app = app.read(cx);
        let area = app.dock_area.read(cx);
        let tree = area.layout(DockPlacement::Right).expect("tree");
        let mut active = None;
        tree.root().walk(&mut |node| {
            if active.is_none()
                && let PaneRef::Tabs { panels, active_ix } = node.kind()
            {
                active = panels.get(active_ix).copied();
            }
        });
        (area.is_dock_open(DockPlacement::Right), active)
    });
    assert!(open, "重开右槽");
    assert_eq!(active, Some(asset_id), "资产签 active");
}

fn open_app(cx: &mut TestAppContext) -> (AnyWindowHandle, Entity<TerminalApp>) {
    // task 4.2: 原 1100×700 口径经 kit 定尺寸 (不清 workspace)
    crate::view::test_kit::open_app_sized(cx, 1100., 700.)
}

/// add-missive-chain-detail 4.3: 点行全链路 —— 点行开签 → 链渲染 →
/// 同链另一行切 selected 不开二签 → 关签丢链重开重新取。
#[gpui::gpui_kit::test]
fn row_click_full_flow_opens_selects_and_refetches_chain(cx: &mut TestAppContext) {
    use crate::vm::tabs::TabKind;
    use detail_content_subsystem::{EntryBody, ObjectKey};
    use missive_subsystem::contract::{Actor, ActorType, CompleteReq, CreateReq};
    use missive_subsystem::ops::ParsedRequest;

    let (handle, app) = open_app(cx);
    let dir = temp_ws("chain-flow");

    // ---- 绑定工作区 (mirror 用例同款: poll_sessions → sync_missive_workspace) ----
    cx.update(|cx| {
        app.update(cx, |app, _| {
            app.domains
                .workspace
                .set_workspace_for_test(Some(Workspace::new(dir.clone())));
        })
    });
    assert!(
        wait_until(
            || {
                cx.update(|cx| {
                    app.update(cx, |app, cx| {
                        app.poll_sessions(cx);
                        app.domains
                            .missive_view(None)
                            .is_some_and(|v| v.generation >= 2)
                    })
                })
            },
            Duration::from_secs(5),
        ),
        "工作区绑定应落地"
    );

    // ---- 操作与视图等待的局部工具 ----
    let submit = |cx: &mut TestAppContext, app: &Entity<TerminalApp>, req: ParsedRequest| {
        cx.update(|cx| {
            app.update(cx, |app, _| {
                assert!(app.domains.submit_missive_op(None, req), "op 受理");
            })
        });
    };
    fn wait_view(
        cx: &mut TestAppContext,
        app: &Entity<TerminalApp>,
        pred: impl Fn(&missive_subsystem::contract::MissiveSnapshot) -> bool,
        what: &str,
    ) {
        assert!(
            wait_until(
                || {
                    cx.update(|cx| {
                        app.update(cx, |app, cx| {
                            app.poll_sessions(cx);
                            app.domains
                                .missive_view(None)
                                .as_ref()
                                .is_some_and(|v| pred(v))
                        })
                    })
                },
                Duration::from_secs(5),
            ),
            "{what}"
        );
    }
    let view_id = |cx: &mut TestAppContext, app: &Entity<TerminalApp>, title: &str| -> i64 {
        cx.update(|cx| {
            app.update(cx, |app, cx| {
                app.poll_sessions(cx);
                let v = app.domains.missive_view(None).expect("镜像在场");
                v.missives
                    .iter()
                    .chain(v.finished.iter())
                    .find(|m| m.title == title)
                    .unwrap_or_else(|| panic!("{title} 在镜像中"))
                    .id
            })
        })
    };

    let actor = |kind: ActorType, id: &str| Actor {
        kind,
        id: id.into(),
    };
    let create = |title: &str, prev: Option<i64>| {
        ParsedRequest::Create(CreateReq {
            title: title.into(),
            content: format!("{title} 正文"),
            missive_type: Default::default(),
            from_session: None,
            to_session: None,
            from: actor(ActorType::Agent, "agent-1"),
            to: actor(ActorType::User, "operator"),
            solution: None,
            project: None,
            prev,
        })
    };

    // ---- 造三链: 链头A(PhaseDone) → 中段B(PhaseDone) → 尾段C(new) ----
    submit(cx, &app, create("链头A", None));
    wait_view(
        cx,
        &app,
        |v| v.missives.iter().any(|m| m.title == "链头A"),
        "A 落地",
    );
    let a_id = view_id(cx, &app, "链头A");
    submit(cx, &app, ParsedRequest::Complete(CompleteReq { id: a_id }));
    wait_view(
        cx,
        &app,
        |v| v.finished.iter().any(|m| m.title == "链头A"),
        "A 完成",
    );

    submit(cx, &app, create("中段B", Some(a_id)));
    wait_view(
        cx,
        &app,
        |v| v.missives.iter().any(|m| m.title == "中段B"),
        "B 落地",
    );
    let b_id = view_id(cx, &app, "中段B");
    submit(cx, &app, ParsedRequest::Complete(CompleteReq { id: b_id }));
    wait_view(
        cx,
        &app,
        |v| v.finished.iter().any(|m| m.title == "中段B"),
        "B 完成",
    );

    submit(cx, &app, create("尾段C", Some(b_id)));
    wait_view(
        cx,
        &app,
        |v| v.missives.iter().any(|m| m.title == "尾段C"),
        "C 落地",
    );
    let c_id = view_id(cx, &app, "尾段C");

    // ---- 选书信签并渲染（行可点）----
    cx.update_window(handle, |_, window, cx| {
        app.update(cx, |app, cx| app.show_missives_panel(window, cx));
    })
    .expect("select missives tab");
    let texts = render_texts(handle, cx);
    assert!(texts.iter().any(|t| t == "尾段C"), "活跃行在场: {texts:?}");

    // ---- ① 点行 → 开签（泵排水 → MissiveChain 尾插 active）----
    cx.update_window(handle, |_, window, cx| {
        window.click(format!("missive-row-{c_id}"), cx);
    })
    .expect("click active row");
    let wait_tabs = |cx: &mut TestAppContext, app: &Entity<TerminalApp>, n: usize, what: &str| {
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            cx.executor().advance_clock(Duration::from_millis(60));
            cx.run_until_parked();
            let got = crate::view::test_kit::center_tabs(cx, app).0.len();
            if got == n {
                break;
            }
            if Instant::now() >= deadline {
                panic!("中心签数 {got} != {n}: {what}");
            }
            std::thread::sleep(Duration::from_millis(10));
        }
    };
    wait_tabs(cx, &app, 2, "点行开链签");
    assert_eq!(
        crate::view::test_kit::center_tabs(cx, &app).1,
        1,
        "链签尾插即 active"
    );

    // ---- ② 链渲染（viewer 体内全链节点在场）----
    let _ = render_texts(handle, cx);
    let (body, node_a, node_c) = cx
        .update_window(handle, |_, window, _| {
            (
                window.try_find("missive-chain-body").is_some(),
                window.try_find(format!("missive-node-{a_id}")).is_some(),
                window.try_find(format!("missive-node-{c_id}")).is_some(),
            )
        })
        .expect("find chain body");
    assert!(body, "链体在场");
    assert!(node_a && node_c, "全链节点渲染 (head 与 tail 都在)");

    // ---- ③ 同链另一行（历史面 A）→ 光标翻转、不开二签 ----
    cx.update_window(handle, |_, window, cx| {
        window.click("missives-toggle-finished", cx);
    })
    .expect("toggle finished");
    let _ = render_texts(handle, cx);
    cx.update_window(handle, |_, window, cx| {
        window.click(format!("missive-row-{a_id}"), cx);
    })
    .expect("click finished row of the same chain");
    let flipped = wait_until(
        || {
            cx.update(|cx| {
                app.update(cx, |app, _| {
                    app.domains
                        .detail
                        .snapshot()
                        .and_then(|s| s.entries.get(&ObjectKey::Missive(c_id)).cloned())
                        .is_some_and(|e| {
                            matches!(&e.body, EntryBody::Missive { selected, .. } if *selected == a_id)
                        })
                })
            })
        },
        Duration::from_secs(5),
    );
    assert!(flipped, "同链另一行 = selected 翻到目标");
    wait_tabs(cx, &app, 2, "同链不另开签");

    // ---- ④ 关签（用户 X 路径: remove_panel → LayoutChanged → 回边
    // 账本摘除 + close_missive）→ 丢链 → 重开重新取 ----
    let chain_entity = cx.update(|cx| {
        let app_ref = app.read(cx);
        let panel_id = app_ref
            .tab_panel_id(TabKind::MissiveChain, &c_id.to_string(), cx)
            .expect("账本登记链签");
        let area = app_ref.dock_area.read(cx);
        let dock_handle = area.panel(panel_id).expect("链签在 dock 中");
        let wrapped = gpui::gpui_kit::component::dock::PanelHandle::of(dock_handle)
            .expect("panel_handle 包装");
        wrapped
            .panel()
            .as_any()
            .downcast_ref::<gpui::gpui_kit::Entity<detail_content_subsystem::view::missive::MissiveChainView>>()
            .expect("inner 是 Entity<MissiveChainView>")
            .clone()
    });
    cx.update_window(handle, |_, window, cx| {
        let area = app.read(cx).dock_area.clone();
        area.update(cx, |area, cx| area.remove_panel(chain_entity, window, cx));
    })
    .expect("remove chain panel");
    cx.run_until_parked();
    let dropped = wait_until(
        || {
            cx.update(|cx| {
                app.update(cx, |app, _| {
                    app.domains
                        .detail
                        .snapshot()
                        .is_some_and(|s| s.entries.get(&ObjectKey::Missive(c_id)).is_none())
                })
            })
        },
        Duration::from_secs(5),
    );
    assert!(dropped, "关签即丢链");
    wait_tabs(cx, &app, 1, "关签后仅剩 console");

    let asks0 = cx.update(|cx| app.read(cx).domains.detail.counters().open_asks);
    cx.update_window(handle, |_, window, cx| {
        window.click(format!("missive-row-{c_id}"), cx);
    })
    .expect("click row again");
    wait_tabs(cx, &app, 2, "重开链签");
    let asks1 = cx.update(|cx| app.read(cx).domains.detail.counters().open_asks);
    assert!(
        asks1 > asks0,
        "重开 = 全新取链 (open_asks {asks0} → {asks1})"
    );

    let _ = std::fs::remove_dir_all(&dir);
}

// ---- change iterate-handoff-forward-dialog 5.2: 转发端到端（dialog 驱动） ----

fn overlay_is_open(cx: &mut TestAppContext, app: &Entity<TerminalApp>) -> bool {
    let view = cx.update(|c| app.read(c).dialog_view.clone());
    cx.update(|c| view.read(c).is_open())
}

/// 推进虚拟时钟驱动 `dialog_wake` 泵，直到 overlay 处于期望开/关状态。
fn drive_overlay(cx: &mut TestAppContext, app: &Entity<TerminalApp>, want_open: bool) {
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        cx.executor().advance_clock(Duration::from_millis(
            crate::app::DIALOG_WAKE_INTERVAL_MS + 5,
        ));
        cx.run_until_parked();
        if overlay_is_open(cx, app) == want_open {
            return;
        }
        assert!(
            Instant::now() < deadline,
            "overlay 未达期望状态 (want_open={want_open})"
        );
        std::thread::sleep(Duration::from_millis(3));
    }
}

fn dialog_view_of(
    cx: &mut TestAppContext,
    app: &Entity<TerminalApp>,
) -> Entity<crate::view::dialog::DialogView> {
    cx.update(|c| app.read(c).dialog_view.clone())
}

fn dialog_spec_of(
    cx: &mut TestAppContext,
    app: &Entity<TerminalApp>,
) -> Option<dialog_subsystem::DialogSpec> {
    let view = dialog_view_of(cx, app);
    cx.update(|c| view.read(c).frame().map(|f| f.spec.clone()))
}

/// 右键 handoff 行并激活 `转发`（观测按域分流：单选框 → dialog overlay，
/// 提示条 → notice 域）。
fn trigger_forward(
    cx: &mut TestAppContext,
    handle: AnyWindowHandle,
    app: &Entity<TerminalApp>,
    missive_id: i64,
) {
    use gpui::gpui_kit::Role;
    use gpui::gpui_kit::test::TestQueryExt;

    cx.update_window(handle, |_, window, cx| {
        app.update(cx, |app, cx| app.show_missives_panel(window, cx));
    })
    .expect("show missives panel");
    cx.update_window(handle, |_, window, cx| {
        window.right_click(format!("missive-row-{missive_id}"), cx);
    })
    .expect("right click handoff row");
    cx.run_until_parked();
    let item_id = cx
        .update_window(handle, |_, window, cx| {
            window.render_frame(cx);
            window
                .find_all_by_role(Role::MenuItem)
                .iter()
                .find(|i| i.label() == Some("转发"))
                .expect("菜单里有 转发")
                .path()
                .last()
                .expect("菜单项路径")
                .clone()
        })
        .expect("find 转发");
    cx.update_window(handle, |_, window, cx| {
        let mut menu = window.within("popup-menu");
        menu.click(item_id, cx);
    })
    .expect("click 转发");
    cx.run_until_parked();
}

/// 右键 handoff 行并激活 `转发`，等 dialog overlay 打开，返回其规格。
fn trigger_forward_and_read_dialog(
    cx: &mut TestAppContext,
    handle: AnyWindowHandle,
    app: &Entity<TerminalApp>,
    missive_id: i64,
) -> dialog_subsystem::DialogSpec {
    trigger_forward(cx, handle, app, missive_id);
    drive_overlay(cx, app, true);
    dialog_spec_of(cx, app).expect("overlay frame 在场")
}

/// 等 notice 域出现指定级别的提示条（队列相位或屏上相位，取回文案）——
/// change `migrate-notice-to-notice-subsystem` 4.2：转发提示条改查 notice 域。
fn wait_notice_level(
    cx: &mut TestAppContext,
    app: &Entity<TerminalApp>,
    level: notice_subsystem::NoticeLevel,
    what: &str,
) -> String {
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        cx.executor().advance_clock(Duration::from_millis(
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
                    notice_subsystem::Effect::Show { spec, .. } if spec.level == level => {
                        Some(spec.message)
                    }
                    _ => None,
                })
                .or_else(|| {
                    a.notice_view
                        .read(c)
                        .rows()
                        .iter()
                        .find(|r| r.spec.level == level)
                        .map(|r| r.spec.message.clone())
                })
        });
        if let Some(msg) = hit {
            return msg;
        }
        assert!(Instant::now() < deadline, "{what}");
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// 绑定工作区 + 等镜像落地（各端到端用例共用样板）。
fn bind_workspace(cx: &mut TestAppContext, app: &Entity<TerminalApp>, dir: &std::path::Path) {
    cx.update(|cx| {
        app.update(cx, |app, _| {
            app.domains
                .workspace
                .set_workspace_for_test(Some(Workspace::new(dir.to_path_buf())));
        })
    });
    assert!(
        wait_until(
            || {
                cx.update(|cx| {
                    app.update(cx, |app, cx| {
                        app.poll_sessions(cx);
                        app.domains
                            .missive_view(None)
                            .is_some_and(|v| v.generation >= 2)
                    })
                })
            },
            Duration::from_secs(5),
        ),
        "工作区绑定应落地"
    );
}

fn wait_missive_view(
    cx: &mut TestAppContext,
    app: &Entity<TerminalApp>,
    pred: impl Fn(&missive_subsystem::contract::MissiveSnapshot) -> bool,
    what: &str,
) {
    assert!(
        wait_until(
            || {
                cx.update(|cx| {
                    app.update(cx, |app, cx| {
                        app.poll_sessions(cx);
                        app.domains.missive_view(None).as_ref().is_some_and(&pred)
                    })
                })
            },
            Duration::from_secs(5),
        ),
        "{what}"
    );
}

/// 无有效会话端到端：`转发` → notice 模块 **Info 提示条**（无反馈）→
/// missive 保持 `new`（change `migrate-notice-to-notice-subsystem` 4.2 /
/// spec delta 场景 `No valid session opens an info notification`）。
#[gpui::gpui_kit::test]
fn handoff_forward_without_idle_sessions_opens_info_notice(cx: &mut TestAppContext) {
    use crate::vm::ask_tool::{AskContext, HANDOFF, session_tool_executor};
    use app_core::serde_json::json;

    let (handle, app) = open_app(cx);
    let dir = temp_ws("handoff-no-agent");
    bind_workspace(cx, &app, &dir);

    // tool 造 handoff（无任何会话）
    let (missive_ref, runtime) = cx.update(|cx| {
        app.read_with(cx, |app, _| {
            (
                app.domains
                    .missive_ref
                    .clone()
                    .expect("测试缝: missive 句柄"),
                app.domains.runtime.handle().clone(),
            )
        })
    });
    let exec = session_tool_executor(AskContext {
        root: dir.clone(),
        name: format!("{}/pi-1", dir.file_name().unwrap().to_string_lossy()),
        missive: missive_ref,
        ask_timeout: missive_subsystem::vm::VM_ASK_TIMEOUT,
        runtime,
        project: workspace_subsystem::contract::project_node_id(&dir),
    });
    let md = "# 无会话交接";
    let title = "无会话交接";
    let deadline = Instant::now() + Duration::from_secs(5);
    let result = loop {
        let r = exec(HANDOFF, json!({"title": title, "content": md}));
        if r.is_error && r.text.contains("no workspace bound") && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(20));
            continue;
        }
        break r;
    };
    assert!(!result.is_error, "工具造书信必须成功: {}", result.text);

    wait_missive_view(
        cx,
        &app,
        |v| v.missives.iter().any(|m| m.title == title),
        "handoff 行应落地",
    );
    let missive_id = cx.update(|cx| {
        app.read_with(cx, |app, _| {
            app.domains
                .missive_view(None)
                .unwrap()
                .missives
                .iter()
                .find(|m| m.title == title)
                .unwrap()
                .id
        })
    });

    trigger_forward(cx, handle, &app, missive_id);
    // 改查 notice 域: Info 提示条 (原 dialog Info 断言随迁)
    let info = wait_notice_level(
        cx,
        &app,
        notice_subsystem::NoticeLevel::Info,
        "无会话 → Info 提示条未落",
    );
    assert!(info.contains("空闲会话"), "文案点明无会话: {info}");
    assert!(
        wait_until(
            || {
                cx.update(|cx| {
                    app.read_with(cx, |app, _| {
                        app.domains.missive_view(None).is_some_and(|v| {
                            v.missives.iter().any(|m| {
                                m.id == missive_id
                                    && m.status == missive_subsystem::contract::Status::New
                            })
                        })
                    })
                })
            },
            Duration::from_secs(2),
        ),
        "提示条呈现后 missive 仍 new"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

/// change add-handoff-to-implement 7.1 改写（change
/// `iterate-handoff-forward-dialog` 5.2）：**tool 造书信** → 面板行 `转发`
/// → dialog Select 取消（零变更）→ 再次 `转发` 选中目标确认 → 注入目标
/// 会话 → 书信 `PhaseDone` 且 to 改写。
#[gpui::gpui_kit::test]
fn handoff_forward_end_to_end(cx: &mut TestAppContext) {
    use crate::vm::ask_tool::{AskContext, HANDOFF, composite_id, session_tool_executor};
    use app_core::serde_json::json;

    let (handle, app) = open_app(cx);
    let dir = temp_ws("handoff-e2e");
    bind_workspace(cx, &app, &dir);

    // ---- 目标会话：同 project 的 idle 会话（Running && !busy、IsIdle 可答 true）----
    crate::vm::test_sessions::clear_delivered();
    let root = dir.clone();
    let (_sid, shared) = crate::vm::test_sessions::create_session(cx, &app, &root);
    let shared = shared.expect("平桩会话（无 .rpc_bin 标记）");
    {
        let mut s = shared.lock().unwrap_or_else(|p| p.into_inner());
        s.inject_output(); // → Running
        s.idle = Some(true); // IDLE 二次闸放行
    }
    assert!(
        wait_until(
            || {
                cx.update(|cx| {
                    app.update(cx, |app, cx| {
                        app.poll_sessions(cx);
                        app.domains.sessions_view().is_some_and(|v| {
                            v.sessions.iter().any(|s| {
                                s.working_dir() == root
                                    && s.status == agent_subsystem::contract::SessionStatus::Running
                                    && !s.busy
                            })
                        })
                    })
                })
            },
            Duration::from_secs(5),
        ),
        "目标会话应到 Running 且不 busy"
    );
    let (name, composite) = cx.update(|cx| {
        app.read_with(cx, |app, _| {
            let view = app.domains.sessions_view().expect("投影在场");
            let target = view
                .sessions
                .iter()
                .find(|s| s.working_dir() == root)
                .expect("目标会话在投影中");
            (
                target.name.clone(),
                composite_id(target.working_dir(), &target.name),
            )
        })
    });

    // ---- ① tool 造书信（真执行器）----
    let (missive_ref, runtime) = cx.update(|cx| {
        app.read_with(cx, |app, _| {
            (
                app.domains
                    .missive_ref
                    .clone()
                    .expect("测试缝: missive 服务句柄"),
                app.domains.runtime.handle().clone(),
            )
        })
    });
    let exec = session_tool_executor(AskContext {
        root: root.clone(),
        name: name.clone(),
        missive: missive_ref,
        ask_timeout: missive_subsystem::vm::VM_ASK_TIMEOUT,
        runtime,
        project: workspace_subsystem::contract::project_node_id(&root),
    });
    let md = "# 交接任务\n\n- [ ] 第一步\n正文原样";
    let title = "端到端交接";
    let deadline = Instant::now() + Duration::from_secs(5);
    let result = loop {
        let r = exec(HANDOFF, json!({"title": title, "content": md}));
        if r.is_error && r.text.contains("no workspace bound") && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(20));
            continue;
        }
        break r;
    };
    assert!(!result.is_error, "工具造书信必须成功: {}", result.text);
    assert!(result.terminate, "成功必须收束转 idle");

    wait_missive_view(
        cx,
        &app,
        |v| {
            v.missives.iter().any(|m| {
                m.title == title
                    && m.missive_type
                        == missive_subsystem::contract::MissiveType::HandoffToImplement
            })
        },
        "handoff 行应落地",
    );
    let missive_id = cx.update(|cx| {
        app.read_with(cx, |app, _| {
            app.domains
                .missive_view(None)
                .expect("镜像在场")
                .missives
                .iter()
                .find(|m| m.title == title)
                .expect("handoff 行在场")
                .id
        })
    });

    // ---- ② 面板行 → 右键 `转发` → dialog Select 列候选（仅显示名）----
    let spec = trigger_forward_and_read_dialog(cx, handle, &app, missive_id);
    match &spec {
        dialog_subsystem::DialogSpec::Select { options, .. } => {
            assert!(
                options.iter().any(|o| o.label == name && o.id == composite),
                "候选含目标会话（展示名 + 隐藏复合身份）: {options:?}"
            );
        }
        other => panic!("应弹单选 dialog: {other:?}"),
    }
    let texts = render_texts(handle, cx);
    assert!(
        texts.iter().any(|t| t.contains("选择目标会话")) && texts.iter().any(|t| t == &name),
        "overlay 渲染选择框与展示名: {texts:?}"
    );

    // ---- ③ 取消路径：零变更、不注入 ----
    let view = dialog_view_of(cx, &app);
    cx.update(|c| view.update(c, |v, cx| v.cancel(cx)));
    drive_overlay(cx, &app, false);
    std::thread::sleep(Duration::from_millis(150));
    assert!(
        !crate::vm::test_sessions::delivered_payloads()
            .iter()
            .any(|(id, _)| id == &composite),
        "取消不得向目标会话注入"
    );
    wait_missive_view(
        cx,
        &app,
        |v| {
            v.missives
                .iter()
                .any(|m| m.id == missive_id && m.status == missive_subsystem::contract::Status::New)
        },
        "取消后书信仍 new",
    );

    // ---- ④ 再次 `转发` → 选中目标确认 → 注入并记录 ----
    let spec = trigger_forward_and_read_dialog(cx, handle, &app, missive_id);
    assert!(matches!(spec, dialog_subsystem::DialogSpec::Select { .. }));
    let view = dialog_view_of(cx, &app);
    cx.update(|c| view.update(c, |v, cx| v.select(&composite, cx)));
    cx.run_until_parked();
    cx.update(|c| view.update(c, |v, cx| v.confirm(cx)));
    drive_overlay(cx, &app, false);

    wait_missive_view(
        cx,
        &app,
        |v| {
            v.finished.iter().any(|m| {
                m.id == missive_id
                    && m.status == missive_subsystem::contract::Status::PhaseDone
                    && m.to.id == composite
            })
        },
        "书信应 PhaseDone 且 to 改写为目标会话",
    );

    // ---- ⑤ 注入载荷逐字节精确 ----
    let delivered = crate::vm::test_sessions::delivered_payloads();
    let (delivered_id, payload) = delivered
        .iter()
        .find(|(id, _)| id == &composite)
        .expect("目标会话收到注入");
    assert_eq!(delivered_id, &composite, "注入打到选中的会话");
    assert_eq!(
        payload["message"],
        format!("[交付 {missive_id}]\n{md}"),
        "载荷 = [交付 <id>] + 换行 + 原文: {payload}"
    );
    assert_eq!(payload["type"], json!("prompt"));
    assert_eq!(payload["streamingBehavior"], json!("followUp"));

    // ---- ⑥ 记录面：行离开活跃面；已完成面显示 PhaseDone ----
    wait_missive_view(
        cx,
        &app,
        |v| v.missives.iter().all(|m| m.id != missive_id),
        "handoff 行离开活跃面",
    );
    cx.update_window(handle, |_, window, cx| {
        let mut toggle = window.within("missives-header");
        toggle.click("missives-toggle-finished", cx);
    })
    .expect("show finished");
    cx.run_until_parked();
    let texts = render_texts(handle, cx);
    assert!(
        texts.iter().any(|t| t.contains(title)) && texts.iter().any(|t| t.contains("PhaseDone")),
        "已完成面携带 PhaseDone 的交接行: {texts:?}"
    );

    let _ = std::fs::remove_dir_all(&dir);
}

/// change add-handoff-to-implement 7.3 改写（change
/// `iterate-handoff-forward-dialog` 5.2）：**wt 会话造 handoff（归属 =
/// 属主 project）** → dialog Select 同时列出同 project 的根会话与 wt 会话、
/// 他 project 不在 → 选中 wt 会话 → 注入 wt 会话 + 书信 `PhaseDone` 且
/// `to` 改写。
#[gpui::gpui_kit::test]
fn handoff_forward_across_worktrees_end_to_end(cx: &mut TestAppContext) {
    use crate::vm::ask_tool::{AskContext, HANDOFF, composite_id, session_tool_executor};
    use agent_subsystem::contract::SessionStatus;
    use app_core::serde_json::json;
    use workspace_subsystem::contract::project_node_id;
    use workspace_subsystem::{
        ProjectDesc, ProjectNode, SolutionItem, SolutionNode, TreeSnapshot, WorktreeNode,
    };

    let (handle, app) = open_app(cx);
    let dir = temp_ws("handoff-wt");
    let wt = dir.join(".balabala.worktrees").join("feat");
    let other = temp_ws("handoff-wt-other");
    let dir_name = dir.file_name().unwrap().to_string_lossy().into_owned();
    let other_name = other.file_name().unwrap().to_string_lossy().into_owned();

    // ---- 绑定工作区 + 注入树（project dir 带一个 wt；另一个 project other）----
    cx.update(|cx| {
        app.update(cx, |app, _| {
            app.domains
                .workspace
                .set_workspace_for_test(Some(Workspace::new(dir.clone())));
            let item = SolutionItem::Simple {
                name: (dir.clone())
                    .file_name()
                    .map(|s| s.to_string_lossy().into_owned())
                    .unwrap_or_default(),
                paths: vec![dir.clone()],
                register_to_asset_manager: true,
                git_enabled: true,
            };
            app.domains.set_tree_view_for_test(TreeSnapshot {
                solutions: std::sync::Arc::from(vec![item.clone()]),
                hierarchy: std::sync::Arc::from(vec![SolutionNode {
                    item,
                    projects: std::sync::Arc::from(vec![
                        ProjectNode {
                            desc: ProjectDesc {
                                name: "handoff-wt".into(),
                                root: dir.clone(),
                                is_git: true,
                            },
                            worktrees: std::sync::Arc::from(vec![WorktreeNode {
                                path: wt.clone(),
                                branch: Some("feat".into()),
                                actions: workspace_subsystem::worktree_actions(),
                            }]),
                            actions: workspace_subsystem::project_actions(&[]),
                        },
                        ProjectNode {
                            desc: ProjectDesc {
                                name: "other".into(),
                                root: other.clone(),
                                is_git: false,
                            },
                            worktrees: std::sync::Arc::from([]),
                            actions: workspace_subsystem::project_actions(&[]),
                        },
                    ]),
                    actions: std::sync::Arc::from([]),
                }]),
            });
        })
    });
    assert!(
        wait_until(
            || {
                cx.update(|cx| {
                    app.update(cx, |app, cx| {
                        app.poll_sessions(cx);
                        app.domains
                            .missive_view(None)
                            .is_some_and(|v| v.generation >= 2)
                    })
                })
            },
            Duration::from_secs(5),
        ),
        "工作区绑定应落地"
    );

    // ---- 三个会话（同 project 根 / 同 project wt / 他 project），全 idle ----
    for root in [dir.clone(), other.clone()] {
        let (_id, shared) = crate::vm::test_sessions::create_session(cx, &app, &root);
        let shared = shared.expect("平桩会话");
        let mut s = shared.lock().unwrap_or_else(|p| p.into_inner());
        s.inject_output();
        s.idle = Some(true);
    }
    {
        // worktree 会话：归属 = 属主 project（生产由 workspace 视图创建时给定）
        let (_id, shared) = crate::vm::test_sessions::create_session_at(
            cx,
            &app,
            agent_subsystem::contract::SessionLocation {
                solution: None,
                project: project_node_id(&dir),
                worktree: Some(wt.clone()),
                working_dir: wt.clone(),
            },
            agent_subsystem::contract::TemplateId::DEFAULT,
        );
        let shared = shared.expect("平桩会话");
        let mut s = shared.lock().unwrap_or_else(|p| p.into_inner());
        s.inject_output();
        s.idle = Some(true);
    }
    assert!(
        wait_until(
            || {
                cx.update(|cx| {
                    app.update(cx, |app, cx| {
                        app.poll_sessions(cx);
                        app.domains.sessions_view().is_some_and(|v| {
                            v.sessions
                                .iter()
                                .filter(|s| s.status == SessionStatus::Running && !s.busy)
                                .count()
                                == 3
                        })
                    })
                })
            },
            Duration::from_secs(5),
        ),
        "三会话应到 Running 且不 busy"
    );
    crate::vm::test_sessions::clear_delivered();

    // ---- ① wt 会话造 handoff：归属 = 创建时记录的属主 project ----
    let (missive_ref, runtime) = cx.update(|cx| {
        app.read_with(cx, |app, _| {
            (
                app.domains
                    .missive_ref
                    .clone()
                    .expect("测试缝: missive 句柄"),
                app.domains.runtime.handle().clone(),
            )
        })
    });
    let exec = session_tool_executor(AskContext {
        root: wt.clone(),
        name: "feat/pi-1".into(),
        missive: missive_ref,
        ask_timeout: missive_subsystem::vm::VM_ASK_TIMEOUT,
        runtime,
        project: project_node_id(&dir),
    });
    let md = "# 跨 worktree 交接\n\n- [ ] 第一步";
    let title = "跨 worktree 交接";
    let deadline = Instant::now() + Duration::from_secs(5);
    let result = loop {
        let r = exec(HANDOFF, json!({"title": title, "content": md}));
        if r.is_error && r.text.contains("no workspace bound") && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(20));
            continue;
        }
        break r;
    };
    assert!(!result.is_error, "工具造书信必须成功: {}", result.text);
    assert!(result.terminate, "成功必须收束");

    let missive_id = {
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            let found = cx.update(|cx| {
                app.read_with(cx, |app, _| {
                    app.domains.missive_view(None).and_then(|v| {
                        v.missives
                            .iter()
                            .find(|m| m.title == title)
                            .map(|m| (m.id, m.project.clone()))
                    })
                })
            });
            if let Some((id, project)) = found {
                assert_eq!(
                    project.as_deref(),
                    Some(project_node_id(&dir).as_str()),
                    "project 归一到属主（wt 会话造信）"
                );
                break id;
            }
            assert!(Instant::now() < deadline, "handoff 行应落地");
            std::thread::sleep(Duration::from_millis(10));
        }
    };

    // ---- ② 面板行 → 右键 `转发` → dialog Select 含根会话与 wt 会话、他 project 不在 ----
    let spec = trigger_forward_and_read_dialog(cx, handle, &app, missive_id);
    let wt_composite = composite_id(&wt, "feat/pi-1");
    match &spec {
        dialog_subsystem::DialogSpec::Select { options, .. } => {
            let labels: Vec<&str> = options.iter().map(|o| o.label.as_str()).collect();
            assert!(
                labels.contains(&"feat/pi-1"),
                "wt 会话应在候选里: {labels:?}"
            );
            assert!(
                labels.contains(&format!("{dir_name}/pi-1").as_str()),
                "project 根会话也在候选里: {labels:?}"
            );
            assert!(
                !labels
                    .iter()
                    .any(|l| l.starts_with(&format!("{other_name}/"))),
                "他 project 不在候选里: {labels:?}"
            );
            assert!(
                options.iter().any(|o| o.id == wt_composite),
                "wt 选项隐藏标识 = wt 复合身份"
            );
        }
        other => panic!("应弹单选 dialog: {other:?}"),
    }

    // ---- ③ 选中 wt 会话确认 → 注入 wt 会话 + 流转原书信 ----
    let view = dialog_view_of(cx, &app);
    cx.update(|c| view.update(c, |v, cx| v.select(&wt_composite, cx)));
    cx.run_until_parked();
    cx.update(|c| view.update(c, |v, cx| v.confirm(cx)));
    drive_overlay(cx, &app, false);

    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        let done = cx.update(|cx| {
            app.read_with(cx, |app, _| {
                app.domains.missive_view(None).is_some_and(|v| {
                    v.finished.iter().any(|m| {
                        m.id == missive_id
                            && m.status == missive_subsystem::contract::Status::PhaseDone
                            && m.to.id == wt_composite
                    })
                })
            })
        });
        if done {
            break;
        }
        assert!(
            Instant::now() < deadline,
            "书信应 PhaseDone 且 to = wt 会话"
        );
        cx.run_until_parked();
        app.update(cx, |app, cx| app.poll_sessions(cx));
        std::thread::sleep(Duration::from_millis(10));
    }

    // 注入落在 wt 会话（不是根会话、不是他 project）
    let delivered = crate::vm::test_sessions::delivered_payloads();
    let (_, payload) = delivered
        .iter()
        .find(|(id, _)| id == &wt_composite)
        .expect("wt 会话收到注入");
    assert_eq!(
        payload["message"],
        format!("[交付 {missive_id}]\n{md}"),
        "载荷 = [交付 <id>] + 换行 + 原文: {payload}"
    );
    assert!(
        !delivered
            .iter()
            .any(|(id, _)| id == &composite_id(&dir, &format!("{dir_name}/pi-1"))),
        "根会话不该收到注入: {delivered:?}"
    );

    let _ = std::fs::remove_dir_all(&dir);
    let _ = std::fs::remove_dir_all(&other);
}

/// change add-mcp-subsystem 6.3: View > MCP 选择第三张签（不产生新签）。
#[gpui::gpui_kit::test]
fn show_mcp_panel_selects_third_tab(cx: &mut TestAppContext) {
    let (handle, app) = open_app(cx);
    render_texts(handle, cx);
    cx.update_window(handle, |_, window, cx| {
        app.update(cx, |app, cx| app.show_mcp_panel(window, cx));
    })
    .expect("show mcp");
    let (panels, active, mcp_id) = cx.update(|cx| {
        let app = app.read(cx);
        let area = app.dock_area.read(cx);
        let tree = area.layout(DockPlacement::Right).expect("right dock tree");
        let panels: Vec<PanelId> = tree.panels().collect();
        let mut active = None;
        tree.root().walk(&mut |node| {
            if active.is_none()
                && let PaneRef::Tabs { panels, active_ix } = node.kind()
            {
                active = panels.get(active_ix).copied();
            }
        });
        (panels, active, PanelId::from(app.mcp_panel.entity_id()))
    });
    assert_eq!(panels.len(), 3, "三张签: {panels:?}");
    assert!(panels.contains(&mcp_id), "MCP 签在场");
    assert_eq!(active, Some(mcp_id), "MCP 签被选中");
}
