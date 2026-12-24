//! 状态机测试（D10：保持"喂消息、断状态"形态）。
//!
//! 纯核驱动 = 直接调用 handler 背后的状态机方法（typed 消息面本身由
//! [`crate::service::actor_tests`] 在真实 actor 上端到端覆盖）。出站
//! 断言走 [`crate::contract::PushPort`] 探针（替代旧 TestMessaging 的
//! 信封捕获——corr 台账与 kind 分派已随 actor 通路退役）。

use crate::contract::{
    ActionInvoke, AssetEvents, AssetKind, AssetNode, AssetRegistration, AssetState,
    EnumerationDone, ModuleRegistration, OpError, ProjectRegistration, TreeChanged, TreeSnapshot,
};
use crate::service::AssetService;
use std::sync::{Arc, Mutex};

/// VM 推口探针:捕获服务发布的 `TreeChanged`。
struct Probe(Mutex<Vec<TreeChanged>>);

impl AssetEvents for Probe {
    fn push_tree(&self, event: TreeChanged) {
        self.0.lock().expect("probe poisoned").push(event);
    }
}

struct Harness {
    svc: AssetService,
    probe: Arc<Probe>,
}

impl Harness {
    fn new() -> Self {
        Self {
            svc: AssetService::new(),
            probe: Arc::new(Probe(Mutex::new(Vec::new()))),
        }
    }

    /// 握手（typed `WatchReq` 的状态机半边：记推口 + 立即推当前快照）。
    fn watch(&mut self) {
        self.svc.on_watch(self.probe.clone());
    }

    fn push_count(&self) -> usize {
        self.probe.0.lock().expect("probe poisoned").len()
    }

    fn tree_changed(&self) -> Vec<TreeSnapshot> {
        self.probe
            .0
            .lock()
            .expect("probe poisoned")
            .iter()
            .map(|c| c.0.clone())
            .collect()
    }
}

fn node(label: &str) -> AssetNode {
    AssetNode {
        id: format!("/a/{label}"),
        label: label.to_string(),
        kind: AssetKind::File,
        children: Vec::new(),
        actions: crate::contract::view_row_actions(),
    }
}

fn reg(root: &str) -> ProjectRegistration {
    ProjectRegistration {
        name: "p".into(),
        root: root.into(),
        is_git: false,
        modules: vec![ModuleRegistration {
            name: "p".into(),
            root: root.into(),
            children: Vec::new(),
        }],
    }
}

fn registration(ws: &str, projects: Vec<ProjectRegistration>) -> AssetRegistration {
    AssetRegistration {
        workspace_dir: ws.into(),
        projects,
    }
}

/// 3.2: 空态起点。
#[test]
fn starts_empty() {
    let h = Harness::new();
    assert_eq!(h.svc.snapshot().state, AssetState::Empty);
    assert_eq!(h.svc.snapshot().generation, 0);
}

/// 3.2: 零注册 → 停在 Empty 且**不跑枚举**（spec: zero-project … no
/// enumeration runs）。
#[test]
fn register_with_zero_projects_stays_empty_without_enumerating() {
    let mut h = Harness::new();
    h.watch();
    let out = h.svc.on_register(registration("/ws", Vec::new()));
    assert_eq!(h.svc.snapshot().state, AssetState::Empty);
    assert_eq!(h.svc.enum_spawned, 0, "零注册不得起枚举");
    assert!(out.is_ok(), "ask 必须回执");
    assert_eq!(h.svc.snapshot().generation, 1, "失效入口 +1");
    assert_eq!(h.push_count(), 2, "握手即推 + register 清场各一条");
}

/// 3.2: 有注册 → **交接后台**（handler 不内联跑），回执时视图仍是
/// 清场后的 Empty（枚举尚未落地）。
#[test]
fn register_with_projects_hands_enumeration_off() {
    let mut h = Harness::new();
    h.watch();
    h.svc
        .on_register(registration("/ws", vec![reg("/p")]))
        .unwrap();
    assert_eq!(h.svc.enum_spawned, 1, "枚举交给后台，handler 不内联");
    assert_eq!(h.svc.snapshot().state, AssetState::Empty, "尚在途");
    assert_eq!(h.svc.snapshot().generation, 1, "失效入口 +1");
}

/// 3.2: 枚举落地 → 三态转 Forest、代数再 +1、推订阅者。
#[test]
fn enum_done_lands_forest_and_notifies_subscriber() {
    let mut h = Harness::new();
    h.watch();
    h.svc
        .on_register(registration("/ws", vec![reg("/p")]))
        .unwrap();
    h.svc.on_enum_done(EnumerationDone {
        seq: 1, // spawn_enumeration 首次 +1
        result: Ok(vec![node("main.rs")]),
        fs_thread: None,
    });
    match &h.svc.snapshot().state {
        AssetState::Forest { nodes } => assert_eq!(nodes.len(), 1),
        other => panic!("应落 Forest, 实为 {other:?}"),
    }
    assert_eq!(h.svc.snapshot().generation, 2, "落地再 +1");
    assert_eq!(h.push_count(), 3, "握手即推 + 清场 + 落地");
    assert!(matches!(
        h.tree_changed().last().map(|s| s.state.clone()),
        Some(AssetState::Forest { .. })
    ));
}

/// 3.3 关键不变量: 被 supersede 的在途枚举回投时**丢弃** —— 旧结果
/// 不得覆盖新视图（刷新/重注册 supersede 在途）。
#[test]
fn stale_enum_done_is_discarded() {
    let mut h = Harness::new();
    h.svc
        .on_register(registration("/ws", vec![reg("/p")]))
        .unwrap();
    h.svc.on_enum_done(EnumerationDone {
        seq: 99, // 过期令牌
        result: Ok(vec![node("stale.rs")]),
        fs_thread: None,
    });
    assert_eq!(
        h.svc.snapshot().state,
        AssetState::Empty,
        "过期结果必须丢弃"
    );
    assert_eq!(h.svc.snapshot().generation, 1, "丢弃不得动代数");
}

/// 3.2: 枚举失败 → 降级态命名原因（spec: Empty and degraded states）。
#[test]
fn enum_error_lands_degraded() {
    let mut h = Harness::new();
    h.svc
        .on_register(registration("/ws", vec![reg("/p")]))
        .unwrap();
    h.svc.on_enum_done(EnumerationDone {
        seq: 1,
        result: Err("/gone 不是可读目录".into()),
        fs_thread: None,
    });
    assert!(
        matches!(&h.svc.snapshot().state, AssetState::Degraded { message } if message.contains("/gone")),
        "降级态须命名原因"
    );
}

/// 4.6 镜像一致性：换注册集 = **整体替换**——先清场到 Empty（不闪旧树）
/// 再落新集，旧项目行不得残留。
#[test]
fn workspace_switch_replaces_the_view_without_stale_rows() {
    let mut h = Harness::new();
    h.watch();

    // 第一组: 两个项目
    h.svc
        .on_register(registration("/ws1", vec![reg("/a"), reg("/b")]))
        .unwrap();
    assert_eq!(h.svc.snapshot().state, AssetState::Empty, "交接即清场");
    h.svc.on_enum_done(EnumerationDone {
        seq: 1,
        result: Ok(vec![node("a.rs"), node("b.rs")]),
        fs_thread: None,
    });
    assert!(
        matches!(h.svc.snapshot().state, AssetState::Forest { nodes } if nodes.len() == 2),
        "第一组落两行"
    );

    // 换工作区: 一个不同项目
    h.svc
        .on_register(registration("/ws2", vec![reg("/c")]))
        .unwrap();
    assert_eq!(
        h.svc.snapshot().state,
        AssetState::Empty,
        "换注册集必须先清场 — 不得闪旧树 (spec: no stale rows)"
    );
    // 在途的旧枚举回投应被 seq 令牌丢弃
    h.svc.on_enum_done(EnumerationDone {
        seq: 1, // 过期 (第二次 register 已把 enum_seq 推到 2)
        result: Ok(vec![node("a.rs"), node("b.rs")]),
        fs_thread: None,
    });
    assert_eq!(
        h.svc.snapshot().state,
        AssetState::Empty,
        "过期回投不得把旧树写回"
    );
    h.svc.on_enum_done(EnumerationDone {
        seq: 2,
        result: Ok(vec![node("c.rs")]),
        fs_thread: None,
    });
    match &h.svc.snapshot().state {
        AssetState::Forest { nodes } => {
            assert_eq!(nodes.len(), 1, "只剩新注册集");
            assert_eq!(nodes[0].label, "c.rs", "内容为新工作区的产物");
        }
        other => panic!("应落新集的 Forest, 实为 {other:?}"),
    }
    assert!(
        h.push_count() >= 3,
        "每次失效与落地都推镜像, 实收 {}",
        h.push_count()
    );
}

/// spec: Explicit refresh still restarts —— 在途期间 ⟳ 仍起新一轮
/// （supersede：seq 令牌推进，旧结果届时被丢）。
#[test]
fn explicit_refresh_restarts_inflight_enumeration() {
    let mut h = Harness::new();
    h.svc
        .on_register(registration("/ws", vec![reg("/p")]))
        .unwrap();
    assert_eq!(h.svc.enum_spawned, 1, "注册起第一轮");
    h.svc.on_refresh().unwrap();
    assert_eq!(
        h.svc.enum_spawned, 2,
        "⟳ 在途期间仍起新轮 (spec: Explicit refresh still restarts)"
    );
}

/// 3.5: 未注册就刷新 → 结构化 `NoWorkspace`（typed 通路同样立即点名,
/// 不再有 reject/超时两态）。
#[test]
fn refresh_before_register_replies_structured_error() {
    let mut h = Harness::new();
    assert_eq!(h.svc.on_refresh(), Err(OpError::NoWorkspace));
}

/// 3.5: 服务未声明的动作 id → **立即**回 `UnknownAction`（对齐
/// solution 侧实施期定案 C）。
#[test]
fn unknown_action_replies_immediately() {
    let mut h = Harness::new();
    h.svc.on_register(registration("/ws", Vec::new())).unwrap();
    let out = h.svc.on_action(&ActionInvoke {
        node: Some("/p/main.rs".into()),
        action_id: crate::contract::ACTION_COPY_PATH.into(),
    });
    assert_eq!(
        out,
        Err(OpError::UnknownAction(
            crate::contract::ACTION_COPY_PATH.into()
        )),
        "当前两个 asset 动作都归视图执行 ⇒ 服务侧动作一律未声明"
    );
}

/// 4.1: 落地**恰好推一条**（事件自带整视图快照，不流式）。
#[test]
fn landing_publishes_exactly_one_message() {
    let mut h = Harness::new();
    h.watch();
    h.svc
        .on_register(registration("/ws", vec![reg("/p")]))
        .unwrap();
    let before = h.push_count();
    h.svc.on_enum_done(EnumerationDone {
        seq: 1,
        result: Ok(vec![node("main.rs")]),
        fs_thread: None,
    });
    assert_eq!(h.push_count(), before + 1, "一次落地只推一条");
    assert_eq!(h.svc.snapshot().generation, 2, "失效 +1、落地 +1");
}

/// 4.1: **输入未变 → 不推**（不清场、不重枚举、不动代数）——
/// spec: Published view reaches subscribers … no view message is
/// published when inputs have not changed.
#[test]
fn unchanged_registration_publishes_nothing() {
    let mut h = Harness::new();
    h.watch();
    let payload = registration("/ws", vec![reg("/p")]);
    h.svc.on_register(payload.clone()).unwrap();

    let trees = h.push_count();
    let spawned = h.svc.enum_spawned;
    let generation = h.svc.snapshot().generation;
    let state = h.svc.snapshot().state.clone();

    // 同一输入重发
    h.svc.on_register(payload).unwrap();

    assert_eq!(h.push_count(), trees, "输入未变不得发布");
    assert_eq!(h.svc.enum_spawned, spawned, "不得重起枚举");
    assert_eq!(h.svc.snapshot().generation, generation, "不得失效");
    assert_eq!(h.svc.snapshot().state, state, "不得清场");
}

/// watch 幂等重发：重复订阅 = 替换订阅者（单订阅者口径, 对齐
/// solution/agent），事件只推最新持有者。
#[test]
fn repeated_watch_replaces_subscriber() {
    let mut h = Harness::new();
    h.watch();
    let probe_b = std::sync::Arc::new(Probe(std::sync::Mutex::new(Vec::new())));
    h.svc.on_watch(probe_b.clone());
    h.svc.on_register(registration("/ws", Vec::new())).unwrap();
    assert_eq!(
        probe_b.0.lock().expect("probe poisoned").len(),
        2,
        "新订阅者收握手快照 + register 事件"
    );
    assert_eq!(h.push_count(), 1, "旧订阅者只收自己的握手一条 (随后被替换)");
}

/// **无订阅者不发**（spec 发布语义; watch 前 register 的事件不补投 ——
/// 握手时推当前快照补足）。
#[test]
fn no_publish_without_subscriber() {
    let mut h = Harness::new();
    h.svc.on_register(registration("/ws", Vec::new())).unwrap();
    assert_eq!(h.push_count(), 0, "无订阅者零发布");
    h.watch();
    assert_eq!(h.push_count(), 1, "握手即推当前快照");
}
