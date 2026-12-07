//! task 4.4 (D21): VM 生命周期 spec 场景的无头钉 —— spec 措辞逐条对号:
//! - view-model-layer spec "An in-flight operation outlives its originating
//!   view": 面板全关, 在途回执照样配对落镜像, 零丢失;
//! - center-tabs "A user close drops the ledger entry" / "A close reported
//!   twice is harmless" / "A drag reorders without being fought"。
//!
//! 走 `tests/` 集成位 (D27 预留): 只用公开面, 顺带证明公开面够用。

use missive_service::contract::ClaimReq;
use missive_service::ops::ParsedRequest;
use service_manager::{Address, Corr, Envelope, InstanceId, Payload, Route, ServiceName};
use workspace_service::contract::{
    TreeSnapshot, KIND_OP_REPLY as KIND_SOL_REPLY,
};
use view_model_layer::{
    plan, LuaDomain, LuaEffect, MissiveDomain, Slot, TabKey, TabKind, TabsVM, WorkspaceVM,
};

fn env<T: 'static + Send + Sync>(kind: &'static str, corr: Option<Corr>, payload: T) -> Envelope {
    let e = Envelope::new(
        Route::Service(ServiceName::from("gui")),
        Address::instance(InstanceId(7)),
        kind,
        Payload::new(payload),
    );
    match corr {
        Some(c) => e.with_corr(c),
        None => e,
    }
}

/// "in-flight outlives view": solution 表单签全关 (账本摘除) 之后, 在途
/// create 回执仍配对 → 成功队列落账 (自关逻辑已无事, 但**回执不丢**,
/// 镜像照样更新)。
#[test]
fn solution_reply_pairs_after_all_views_closed() {
    let mut tabs = TabsVM::default();
    let form = TabKey::new(TabKind::SolutionForm, "solution-config");
    tabs.open(Slot::Center, form.clone());
    let mut sol = WorkspaceVM::default();
    sol.pending_sol_ops
        .insert(Corr(3), ("add-solution".into(), "添加 solution".into()));

    // 用户关掉表单签 (回边/业务关皆可; 这里走账本摘除)
    tabs.close(&form);
    assert!(!tabs.contains(&form), "关签即摘 (A user close drops the entry)");

    // 回执晚到: 仍配对入成功队列 + 镜像落地 —— 面板没了不等于订阅没了
    let mut n = Vec::new();
    sol.on_event(
        &env(
            KIND_SOL_REPLY,
            Some(Corr(3)),
            Ok::<TreeSnapshot, workspace_service::contract::OpError>(TreeSnapshot::default()),
        ),
        &mut n,
    );
    assert_eq!(sol.sol_successes, vec!["add-solution".to_string()], "回执零丢失");
    assert!(sol.tree_view.is_some(), "镜像照更");
    assert!(n.is_empty(), "成功无噪音");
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
    assert!(plan(&members, &present).is_empty(), "同成员异位 = 零编辑 (次序归树)");
}
