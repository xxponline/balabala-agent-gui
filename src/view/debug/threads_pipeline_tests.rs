//! threads/pipeline section 无头契约 (task 7.2; retire-router-vml 换血
//! 至四项): 已知四项 → 断言渲染;
//! `threads: None` → unavailable; **不可见即不采样** (OS 查询
//! 调用计数探针: 可见时涨 / 切走冻结 / 关闭冻结)。
//!
//! 显式导入, 不用 glob — 防 `gpui::gpui_kit::*` 把 `#[test]` 解析到
//! `gpui::gpui_kit::test` (panel_tests 同款教训)。helper 均为 panel_tests
//! 同款本地副本 (codebase 惯例: 样板本地复制不抽公共)。
//!
//! **单测试多阶段** (不拆多个 `#[gpui::gpui_kit::test]`): 每个测试 = 一个完整
//! app 启动 = 一份 service 栈/tokio runtime — 高负载并行下多起 app 会
//! 放大既有 pdm 时序 flake (HEAD c4b1365 同类), 合并控制负载。
//!
//! task 5.5 (design D14): 原 `cfg(test) OVERRIDE` 静态注入缝**退役** ——
//! 真源是 `MetricsVM`, 测试改为**无头喂 VM** ([`feed`])。喂完立刻
//! 渲染一帧, 中间不泵 (泵会用真值覆盖环境拍)。
//!
//! 探针 `os_query_calls` 是线程本地 (测试同步跑在本线程), 只数本测试
//! 自己的 OS 查询。

use std::time::Duration;

use gpui::gpui_kit::base::dock::PanelId;
use gpui::gpui_kit::component::dock::PanelHandle;
use gpui::gpui_kit::test::TestWindowExt;
use gpui::gpui_kit::{AnyWindowHandle, AppContext, Entity, TestAppContext};

use crate::app::TerminalApp;
use crate::view::debug::DebugSection;
use crate::view::debug::panel::DebugSectionPanel;
use crate::view::debug::register;
use crate::view::debug::thread_count::os_query_calls;

use super::{Snapshot, factory, rows};

/// 已知四项 — 值互不为子集 (42/17/23/5/2), 断"值在场"即断字段渲染。
/// actor 计数喂**全域六键** (retire-router-vml 4.2: section 可见时拍
/// 按域采样六键全落 —— 期望行与 VM 实况同形; asset 为非零探测值)。
fn known_snapshot() -> Snapshot {
    let zero = crate::vm::metrics::ActorDomainCounts {
        send_fails: 0,
        ask_timeouts: 0,
    };
    Snapshot {
        threads: Some(42),
        dropped_frames: 17,
        sessions: 23,
        actor_counts: std::collections::BTreeMap::from([
            ("agent", zero),
            (
                "asset",
                crate::vm::metrics::ActorDomainCounts {
                    send_fails: 5,
                    ask_timeouts: 2,
                },
            ),
            ("cpp", zero),
            ("lua", zero),
            ("missive", zero),
            ("workspace", zero),
        ]),
    }
}

/// **无头喂 VM** (task 5.5: 注入缝退役) —— 真源 `MetricsVM`,
/// 直接 `sample_*` 写进去 (脏门: 与上拍不同值才翻转)。状态拍
/// (`sample_states`) 无行文消费, 不在本喂面 (脏门钉在 metrics 单测)。
fn feed(cx: &mut TestAppContext, app: &Entity<TerminalApp>, s: &Snapshot) {
    cx.update(|cx| {
        app.update(cx, |app, cx| {
            app.domains
                .sample_env(Some(cx), s.threads, s.dropped_frames, s.sessions);
            for (domain, c) in &s.actor_counts {
                app.domains
                    .sample_actor(Some(cx), domain, c.send_fails, c.ask_timeouts);
            }
        });
    });
}

// ---------- helper (panel_tests 同款副本) ----------

/// 走平行入口开一个 section (真实调用链: update_window → app.update)。
fn open_section_in(
    cx: &mut TestAppContext,
    handle: AnyWindowHandle,
    app: &Entity<TerminalApp>,
    id: &str,
) {
    cx.update_window(handle, |_, window, cx| {
        app.update(cx, |app, cx| app.open_debug_section(id, window, cx));
    })
    .expect("update window");
    cx.run_until_parked();
}

/// section 面板实体 (dedup 表 → dock → 两跳 downcast)。
fn section_entity(
    cx: &mut TestAppContext,
    app: &Entity<TerminalApp>,
    id: &str,
) -> Entity<DebugSectionPanel> {
    cx.update(|cx| {
        let app = app.read(cx);
        let panel_id = app
            .tab_panel_id(crate::vm::tabs::TabKind::DebugSection, id, cx)
            .expect("账本登记 section");
        let area = app.dock_area.read(cx);
        let handle = area.panel(panel_id).expect("section 在 dock 中");
        let wrapped = PanelHandle::of(handle).expect("panel_handle 包装");
        wrapped
            .panel()
            .as_any()
            .downcast_ref::<Entity<DebugSectionPanel>>()
            .expect("inner 是 Entity<DebugSectionPanel>")
            .clone()
    })
}

/// 关闭 section 签 (关签回写走 LayoutChanged 回边, 不得包在
/// app.update 内 — pdm close_viewer 同款)。
fn close_section(
    cx: &mut TestAppContext,
    handle: AnyWindowHandle,
    app: &Entity<TerminalApp>,
    section: Entity<DebugSectionPanel>,
) {
    cx.update_window(handle, |_, window, cx| {
        let area = app.read(cx).dock_area.clone();
        area.update(cx, |area, cx| area.remove_panel(section, window, cx));
    })
    .expect("update window");
    cx.run_until_parked();
}

/// 切到 console 签 (激活别的签 — D10 的 inactive 分支)。
fn select_console(cx: &mut TestAppContext, handle: AnyWindowHandle, app: &Entity<TerminalApp>) {
    cx.update_window(handle, |_, window, cx| {
        let console = PanelId::from(app.read(cx).console_surface.entity_id());
        let area = app.read(cx).dock_area.clone();
        area.update(cx, |area, cx| area.select_panel(console, window, cx));
    })
    .expect("update window");
    cx.run_until_parked();
}

/// 渲染一帧并取全部文本 (app.rs render_texts 同款)。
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

// ---------- 7.2 验收 (单测试多阶段, 见文件头) ----------

/// 阶段 A: 注入五项 → 断言渲染; 阶段 B: `threads: None` → unavailable;
/// 阶段 C: 清注入走真值 — 可见时 OS 查询探针涨, 切走冻结, 关闭再冻结
/// (spec: sampled only while visible)。
#[gpui::gpui_kit::test]
fn renders_metrics_unavailable_and_invisible_stops_sampling(cx: &mut TestAppContext) {
    let (handle, app) = open_app(cx);
    register(DebugSection {
        id: "test::threads/all",
        title: "threads (all)",
        factory,
    });

    // ---- 阶段 A: 开签 → 推进首拍 (构造拍不可行, 见 factory 注) →
    // 无头喂四项 → 断言行文 + 三值 (actor 计数走行文末行) ----
    let known = known_snapshot();
    open_section_in(cx, handle, &app, "test::threads/all");
    cx.executor().advance_clock(Duration::from_secs(2));
    cx.run_until_parked();
    feed(cx, &app, &known); // 注入缝退役: 直接喂 VM, 喂完立刻渲染

    let texts = render_texts(handle, cx);
    for row in rows(&known) {
        assert!(
            texts.contains(&row),
            "字段行须渲染: {row}\n实际 texts={texts:?}"
        );
    }
    // spec 场景 "Retired bus metrics are gone": 退役行不渲染。
    assert!(
        !texts.iter().any(|t| t.contains("pending=")),
        "pending 行不得渲染: {texts:?}"
    );
    assert!(
        !texts.iter().any(|t| t.contains("listener积压=")),
        "listener 积压行不得渲染: {texts:?}"
    );
    let joined = texts.join("\n");
    let values = [
        known.threads.unwrap().to_string(),
        known.dropped_frames.to_string(),
        known.sessions.to_string(),
    ];
    for value in values {
        assert!(joined.contains(&value), "字段值须渲染: {value}");
    }

    // ---- 阶段 B: 喂 threads: None → 渲染一帧 → 行文 unavailable ----
    // (不必等下一拍: 渲染直接读 VM 快照; 等拍会被真值覆盖)
    let mut unavailable = known_snapshot();
    unavailable.threads = None;
    feed(cx, &app, &unavailable);
    let texts = render_texts(handle, cx);
    let marker = rows(&unavailable)[0].clone();
    assert_eq!(marker, "OS线程数=unavailable");
    assert!(
        texts.contains(&marker),
        "None 须显示 unavailable 行\n实际 texts={texts:?}"
    );

    // ---- 阶段 C: 不再喂 → 下一拍采真值 (VM 里是注入值, 值不同 ⇒ 脏门
    // 放行) → 可见采样 / 切走冻结 / 关闭冻结 ----
    let base = os_query_calls();
    cx.executor().advance_clock(Duration::from_secs(2));
    cx.run_until_parked();
    let visible = os_query_calls();
    assert!(
        visible > base,
        "签可见时按秒采 OS 线程数: {base} → {visible}"
    );

    select_console(cx, handle, &app); // inactive 分支 (实体仍活)
    let inactive_base = os_query_calls();
    cx.executor().advance_clock(Duration::from_secs(3));
    cx.run_until_parked();
    assert_eq!(
        os_query_calls(),
        inactive_base,
        "切到别的签即不采样 (inactive)"
    );

    let panel = section_entity(cx, &app, "test::threads/all");
    close_section(cx, handle, &app, panel);
    let closed_base = os_query_calls();
    cx.executor().advance_clock(Duration::from_secs(3));
    cx.run_until_parked();
    assert_eq!(os_query_calls(), closed_base, "关闭页签即不采样 (closed)");
}

fn open_app(cx: &mut TestAppContext) -> (AnyWindowHandle, Entity<TerminalApp>) {
    // task 4.2: 样板单源 `crate::view::test_kit` (空态钉口径)
    crate::view::test_kit::open_app(cx)
}
