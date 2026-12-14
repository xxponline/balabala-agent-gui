//! 右槽书信面板的 **bin 侧集成测试**（change add-missive-service 4.4/5.1/5.2/5.3）：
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

use gpui_kit::base::dock::PanelId;
use gpui_kit::base::dock::layout::PaneRef;
use gpui_kit::component::dock::DockPlacement;
use gpui_kit::test::TestWindowExt;
use gpui_kit::{AnyWindowHandle, AppContext, Entity, TestAppContext};

use crate::app::TerminalApp;
use crate::vm::workspace::Workspace;


fn render_texts(handle: AnyWindowHandle, cx: &mut TestAppContext) -> Vec<String> {
    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        gpui_kit::base::test_support::texts(window)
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
#[gpui_kit::test]
fn right_dock_hosts_asset_and_missive_tabs_with_asset_active(cx: &mut TestAppContext) {
    let (handle, app) = open_app(cx);
    render_texts(handle, cx);
    let (panels, active, asset_id, missive_id, open) = cx.update(|cx| {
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
            area.is_dock_open(DockPlacement::Right),
        )
    });
    let texts = render_texts(handle, cx);
    assert!(
        texts.iter().any(|t| t == "文件树"),
        "资产签有名字: {texts:?}"
    );
    assert!(texts.iter().any(|t| t == "书信"), "书信签有名字: {texts:?}");
    assert!(
        !texts.iter().any(|t| t.contains("Unnamed")),
        "两张签都不得回落到默认的 Unnamed: {texts:?}"
    );
    assert!(open, "右槽启动即可见");
    assert_eq!(panels.len(), 2, "右槽恰好两张签: {panels:?}");
    assert!(panels.contains(&asset_id), "资产签在场");
    assert!(panels.contains(&missive_id), "书信签在场");
    assert_eq!(active, Some(asset_id), "启动时资产签 active");
}

/// 4.4: 真实服务写下书信 → 镜像更新 → 面板行在真实 app 里渲染。
#[gpui_kit::test]
fn missive_panel_renders_a_missive_from_the_service_mirror(cx: &mut TestAppContext) {
    use missive_service::contract::{Actor, ActorType, CreateReq};
    use missive_service::ops::ParsedRequest;

    let (handle, app) = open_app(cx);
    let dir = temp_ws("mirror");

    // change retire-router-vml 3.2: bootstrap 即 available (同步) ——
    // 绑定落地帧门 (下方 gen>=2) 不变。
    // 走 app 的工作区同步单点（poll_sessions → sync_missive_workspace）。
    cx.update(|cx| {
        app.update(cx, |app, _| {
            app.domains.workspace.set_workspace_for_test(Some(Workspace::new(dir.clone())));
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
                        .missive_view(None, )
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
#[gpui_kit::test]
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
    assert_eq!(panels.len(), 2, "不产生重复签/第二 tab group");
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
    assert_eq!(panels, 2, "选签不复制");
}

/// 5.3: View > Assets 相应对称（重开 + 资产签）。
#[gpui_kit::test]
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
#[gpui_kit::test]
fn row_click_full_flow_opens_selects_and_refetches_chain(cx: &mut TestAppContext) {
    use crate::vm::tabs::TabKind;
    use detail_content::{EntryBody, ObjectKey};
    use missive_service::contract::{Actor, ActorType, CompleteReq, CreateReq};
    use missive_service::ops::ParsedRequest;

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
        pred: impl Fn(&missive_service::contract::MissiveSnapshot) -> bool,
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
    let create = |title: &str, prev: Option<i64>| ParsedRequest::Create(CreateReq {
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
    });

    // ---- 造三链: 链头A(PhaseDone) → 中段B(PhaseDone) → 尾段C(new) ----
    submit(cx, &app, create("链头A", None));
    wait_view(cx, &app, |v| v.missives.iter().any(|m| m.title == "链头A"), "A 落地");
    let a_id = view_id(cx, &app, "链头A");
    submit(cx, &app, ParsedRequest::Complete(CompleteReq { id: a_id }));
    wait_view(cx, &app, |v| v.finished.iter().any(|m| m.title == "链头A"), "A 完成");

    submit(cx, &app, create("中段B", Some(a_id)));
    wait_view(cx, &app, |v| v.missives.iter().any(|m| m.title == "中段B"), "B 落地");
    let b_id = view_id(cx, &app, "中段B");
    submit(cx, &app, ParsedRequest::Complete(CompleteReq { id: b_id }));
    wait_view(cx, &app, |v| v.finished.iter().any(|m| m.title == "中段B"), "B 完成");

    submit(cx, &app, create("尾段C", Some(b_id)));
    wait_view(cx, &app, |v| v.missives.iter().any(|m| m.title == "尾段C"), "C 落地");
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
    let (body, node_a, node_c) = cx.update_window(handle, |_, window, _| {
        (
            window.try_find("missive-chain-body").is_some(),
            window
                .try_find(format!("missive-node-{a_id}"))
                .is_some(),
            window
                .try_find(format!("missive-node-{c_id}"))
                .is_some(),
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
        let wrapped = gpui_kit::component::dock::PanelHandle::of(dock_handle)
            .expect("panel_handle 包装");
        wrapped
            .panel()
            .as_any()
            .downcast_ref::<gpui_kit::Entity<detail_content::view::missive::MissiveChainView>>()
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
    assert!(asks1 > asks0, "重开 = 全新取链 (open_asks {asks0} → {asks1})");

    let _ = std::fs::remove_dir_all(&dir);
}
