//! task 4.4 (D21): VM 生命周期 spec 场景的无头钉 —— spec 措辞逐条对号:
//! - view-model spec "An in-flight operation outlives its originating
//!   view": 面板全关, 在途回执照样配对落镜像, 零丢失;
//! - center-tabs "A user close drops the ledger entry" / "A close reported
//!   twice is harmless" / "A drag reorders without being fought"。
//!
//! change `retire-router-vml` 3.4: 迁主 crate —— 断言逐字零改写,
//! 仅 import 改道。

use crate::vm::tabs::{Slot, TabKey, TabKind, TabsVM, plan};
use lua_language_subsystem::vm::{LuaDomain, LuaEffect};
use missive_subsystem::contract::ClaimReq;
use missive_subsystem::ops::ParsedRequest;
use missive_subsystem::vm::MissiveDomain;
use workspace_subsystem::vm::WorkspaceDomain;

/// "in-flight outlives view": solution 表单签全关 (账本摘除) 之后, 在途
/// create 回执仍配对 → 成功队列落账 (自关逻辑已无事, 但**回执不丢**,
/// 镜像照样更新)。
#[test]
fn solution_reply_pairs_after_all_views_closed() {
    let mut tabs = TabsVM::default();
    let form = TabKey::new(TabKind::SolutionForm, "solution-config");
    tabs.open(Slot::Center, form.clone());
    // change workspace-kameo-migration: 域态住 `WorkspaceVM` actor（asset/
    // clean-batch 同款），与签账本结构上无关 —— 在途操作的回执由 actor
    // 独立消费，签摘除不影响（成功配对钉在域 crate vm 测试，此处用公开
    // 面走服务缺位臂：回执落可见错误效果）。
    let dom = WorkspaceDomain::spawn(None, None);
    assert!(dom.form_start());
    assert!(dom.op(
        workspace_subsystem::ActionInvoke {
            node: None,
            action_id: "create".to_string(),
            args: None,
        },
        "添加 solution".to_string(),
    ));

    // 用户关掉表单签 (回边/业务关皆可; 这里走账本摘除)
    tabs.close(&form);
    assert!(
        !tabs.contains(&form),
        "关签即摘 (A user close drops the entry)"
    );

    // 回执晚到: 域照样消费 —— 效果在签摘除后落地, 面板没了不等于域没了
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    let named = loop {
        if let Some(workspace_subsystem::vm::VmEffect::Notice(_, text)) = dom.take_effects().first()
        {
            break text.clone();
        }
        assert!(std::time::Instant::now() < deadline, "回执未在窗口内落地");
        std::thread::sleep(std::time::Duration::from_millis(5));
    };
    assert!(named.contains("添加 solution"), "点名操作: {named}");
}

/// lua 同款: 签摘后域仍独立运作（clean-batch 后域态住 VM actor，与签
/// 账本结构上无关）——注入失败效果在签摘除后照样落地（成功路径的
/// 在途配对钉在域 crate vm 测试）。
#[test]
fn lua_reply_pairs_after_tab_closed() {
    let mut tabs = TabsVM::default();
    let dbg = TabKey::new(TabKind::DebugSection, "lua-index");
    tabs.open(Slot::Center, dbg.clone());
    let dom = LuaDomain::spawn(None);
    assert!(dom.set_roots(vec![std::path::PathBuf::from("/tmp")]));
    tabs.close(&dbg);
    // 效果在签摘除后落地: 域与视图存亡不相干。
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    let named = loop {
        if let Some(LuaEffect::Notice(text)) = dom.take_effects().first() {
            break text.clone();
        }
        assert!(std::time::Instant::now() < deadline, "效果未在窗口内落地");
        std::thread::sleep(std::time::Duration::from_millis(5));
    };
    assert!(named.contains("注入失败"), "点名操作: {named}");
}

/// missive debug 在途调用: 签摘后回执仍落结果队列（clean-batch 后域态
/// 住 VM actor，与签账本结构上无关 —— D21"不拆"的生命周期红利保持；
/// 成功路径的在途配对钉在域 crate vm 测试）。此处用公开面：服务缺位
/// 时操作落可见错误回执，签摘除后照样落地。
#[test]
fn missive_debug_reply_outlives_view() {
    let mut tabs = TabsVM::default();
    let key = TabKey::new(TabKind::Missives, "inbox");
    tabs.open(Slot::Right, key.clone());
    let dom = MissiveDomain::spawn(None);
    assert!(dom.debug_op(ParsedRequest::Claim(ClaimReq { id: 1 })));
    tabs.close(&key);
    // 回执在签摘除后落地: 结果队列与视图存亡不相干。
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    let (seq, result) = loop {
        if let Some(r) = dom.debug_result() {
            break r;
        }
        assert!(std::time::Instant::now() < deadline, "回执未在窗口内落地");
        std::thread::sleep(std::time::Duration::from_millis(5));
    };
    assert_eq!(seq, 1, "结果仍上屏队列");
    assert!(result.is_err(), "服务缺位落可见错误");
}

/// center-tabs "A close reported twice is harmless": 回边重放同集 →
/// 账本零变化 (幂等已测于域内, 此处以 spec 场景名再钉一遍公开面)。
#[test]
fn double_close_report_is_harmless() {
    let mut tabs = TabsVM::default();
    let a = TabKey::new(TabKind::File, "a.rs");
    let b = TabKey::new(TabKind::File, "b.rs");
    tabs.open(Slot::Center, a.clone());
    tabs.open(Slot::Center, b.clone());
    let present = vec![b.clone()]; // 树里只剩 b (a 被 X)
    assert!(tabs.reconcile(Slot::Center, &present));
    assert!(!tabs.reconcile(Slot::Center, &present), "重放无害");
    assert_eq!(tabs.members(Slot::Center), vec![b]);
}

/// center-tabs "A drag reorders without being fought": 位次变化不改
/// 成员集 → plan 恒空, 模型永不重申记忆下标。
#[test]
fn reorder_is_never_fought() {
    let a = TabKey::new(TabKind::File, "a.rs");
    let b = TabKey::new(TabKind::File, "b.rs");
    let members = vec![a.clone(), b.clone()];
    // 用户把 b 拖到 a 前: 现场同集异位
    let present = vec![b.clone(), a.clone()];
    assert!(
        plan(&members, &present).is_empty(),
        "同成员异位 = 零编辑 (次序归树)"
    );
}

/// change merge-workspace-domain 3.3 / T2 甲 双订阅断言 (tasks 3.5 的
/// "双订阅断言在位") + change agent-sessions-kameo-migration D5 改代：
/// 同一投影喂两个 VM, **各自持自己的副本** —— 不经对方拉取 (P1 禁长链)。
/// 两域各自直订 agent PushPort (测试面 = 各自的注入命令, 同步 ask 缝,
/// 注入后立即读的旧形态保真)。
#[test]
fn one_projection_lands_in_both_vms_independently() {
    use app_core::vocab::{SessionId, SessionInfo, SessionStatus, SessionView};

    let view = SessionView {
        sessions: std::sync::Arc::from(vec![SessionInfo {
            id: SessionId(7),
            name: "pi-1".into(),
            display_name: None,
            location: agent_subsystem::contract::SessionLocation::from_working_dir(
                std::path::PathBuf::from("/ws"),
            ),
            status: SessionStatus::Running,
            busy: false,
        }]),
        active: None,
    };
    let ws = WorkspaceDomain::spawn(None, None);
    let ses = agent_subsystem::vm::SessionsDomain::spawn(None);

    // 同一件喂两域 (D5 双直订的测试面镜像)
    assert!(ws.set_sessions_for_test(view.clone()));
    assert!(ses.set_sessions_for_test(view.clone()));

    let ws_root = ws
        .snapshot()
        .sessions_view
        .as_ref()
        .map(|v| v.sessions[0].working_dir().to_path_buf())
        .expect("workspace 域收到投影");
    let ses_cnt = ses
        .snapshot()
        .sessions_view
        .as_ref()
        .map(|v| v.sessions.len())
        .expect("sessions 域收到投影");
    assert_eq!(
        ws_root,
        std::path::PathBuf::from("/ws"),
        "workspace 副本独立在手"
    );
    assert_eq!(ses_cnt, 1, "sessions 副本独立在手");

    // 清掉 workspace 侧 → sessions 侧不受影响 (各持一份, 非共享)
    assert!(ws.set_sessions_for_test(SessionView {
        sessions: std::sync::Arc::from(vec![]),
        active: None,
    }));
    assert_eq!(
        ses.snapshot()
            .sessions_view
            .as_ref()
            .map(|v| v.sessions.len()),
        Some(1),
        "两副本互不影响 (P1: 各自订阅, 非经对方拉取)"
    );
    assert!(ses.take_effects().is_empty(), "投影落地零 notice");
}

/// 控制面不进 workspace 域 (双订阅只收投影, 控制台账归 sessions)。
/// change agent-sessions-kameo-migration 3.3 改代钉: 控制面 typed 化后
/// "控制回执" = sessions VM 的域效果 —— 只落 sessions 侧, workspace 侧
/// 无投影可落、零效果 (断言期望值零改写, 驱动缝换代记 tasks 5.1)。
#[test]
fn control_reply_does_not_enter_workspace_domain() {
    use agent_subsystem::contract::SessionId;
    use app_core::vocab::SessionView;

    let ws = WorkspaceDomain::spawn(None, None);
    let ses = agent_subsystem::vm::SessionsDomain::spawn(None);
    // 控制命令 (无服务句柄 → 失败效果只在 sessions 域队列)
    assert!(ses.select(SessionId(1)));
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(3);
    let effects = loop {
        let e = ses.take_effects();
        if !e.is_empty() {
            break e;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "sessions 域控制效果未到"
        );
        std::thread::sleep(std::time::Duration::from_millis(5));
    };
    // workspace 侧: 控制面无投影可落、零效果
    assert!(ws.snapshot().sessions_view.is_none(), "控制面不落投影");
    assert!(
        ws.take_effects().is_empty(),
        "控制面不进 workspace 效果队列"
    );
    // sessions 侧: 恰一条点名失败的 notice (旧 `"{label}失败: {err}"` 同字)
    assert!(
        effects.iter().any(|e| matches!(e,
            agent_subsystem::vm::VmEffect::Notice(None, t)
                if t.contains("切换会话失败"))),
        "sessions 侧点名控制失败: {effects:?}"
    );
    let _ = SessionView {
        sessions: std::sync::Arc::from([]),
        active: None,
    };
}
