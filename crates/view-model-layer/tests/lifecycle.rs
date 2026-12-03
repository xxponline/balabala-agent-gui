//! task 4.4 (D21): VM 生命周期 spec 场景的无头钉 —— spec 措辞逐条对号:
//! - view-model-layer spec "An in-flight operation outlives its originating
//!   view": 面板全关, 在途回执照样配对落镜像, 零丢失;
//! - center-tabs "A user close drops the ledger entry" / "A close reported
//!   twice is harmless" / "A drag reorders without being fought"。
//!
//! 走 `tests/` 集成位 (D27 预留): 只用公开面, 顺带证明公开面够用。

use lua_language_service::contract::{SearchHits, KIND_LUA_SEARCH_REPLY};
use missive_service::contract::{
    KIND_OP_REPLY as KIND_MISSIVE_REPLY, MissiveSnapshot, OpResult as MissiveOpResult,
};
use service_manager::{Address, Corr, Envelope, InstanceId, Payload, Route, ServiceName};
use solution_service::contract::{
    TreeSnapshot, KIND_OP_REPLY as KIND_SOL_REPLY,
};
use view_model_layer::{
    plan, LuaVM, MissiveVM, Slot, SolutionVM, TabKey, TabKind, TabsVM,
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
    let mut sol = SolutionVM::default();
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
            Ok::<TreeSnapshot, solution_service::contract::OpError>(TreeSnapshot::default()),
        ),
        &mut n,
    );
    assert_eq!(sol.sol_successes, vec!["add-solution".to_string()], "回执零丢失");
    assert!(sol.tree_view.is_some(), "镜像照更");
    assert!(n.is_empty(), "成功无噪音");
}

/// lua 同款: 签关后搜索回执仍按 corr 落台账 (销账), 无悬挂泄漏。
#[test]
fn lua_reply_pairs_after_tab_closed() {
    let mut tabs = TabsVM::default();
    let dbg = TabKey::new(TabKind::DebugSection, "lua-index");
    tabs.open(Slot::Center, dbg.clone());
    let mut lua = LuaVM::default();
    lua.pending_search.insert(Corr(8), "q".into());
    tabs.close(&dbg);
    let mut n = Vec::new();
    lua.on_event(
        &env(
            KIND_LUA_SEARCH_REPLY,
            Some(Corr(8)),
            SearchHits { query: "q".into(), hits: Vec::new() },
        ),
        &mut n,
    );
    assert!(lua.pending_search.is_empty(), "配对销账不悬挂");
    assert!(lua.lua_hits.is_some(), "回执照样落镜像");
}

/// missive debug 在途调用: 签摘后回执仍配对销账并落结果 (D21"不拆"的
/// 生命周期红利: 台账与镜像同实体, 视图存亡不相干)。
#[test]
fn missive_debug_reply_outlives_view() {
    let mut tabs = TabsVM::default();
    let key = TabKey::new(TabKind::Missives, "inbox");
    tabs.open(Slot::Right, key.clone());
    let mut mv = MissiveVM::default();
    mv.pending_missive_debug = Some(Corr(5));
    tabs.close(&key);
    let mut n = Vec::new();
    let ok: MissiveOpResult = Ok(MissiveSnapshot::default());
    mv.on_event(&env(KIND_MISSIVE_REPLY, Some(Corr(5)), ok), &mut n);
    assert!(mv.pending_missive_debug.is_none());
    assert_eq!(mv.missive_debug_seq, 1, "结果仍上屏队列");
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
