//! embed-gpui-agent-terminal task 2.2：attach 配对的身份 actor（design D4）。
//!
//! - **纯身份**（D4）：无消息面——1:1 执法与死亡探测都读它的存活位；
//! - S1（D12）：陈旧判定 = attach 时惰性 `is_alive()`（kameo 无 watch）；
//! - S2（D12）：**RAII 绑定**——配对表存 `WeakActorRef`、强引用住 GUI
//!   映射表项（关签/表项移除 → 强引用脱落 → actor 自停、upgrade 归 None）；
//! - 落点（task 2.2 结论）：本仓 agent-subsystem——上游 `gpui_agent` 无此
//!   概念（其 `TerminalSinks` 是 ratatui 旧层的无关物）；服务与 GUI
//!   同二进制，GUI 侧经
//!   `agent_subsystem::pairing::TerminalSink` 命名（attach ask payload 类型）。

use app_core::kameo::actor::{Actor, ActorRef};
use app_core::kameo::error::Infallible;

/// attach 配对表的 GUI 侧身份（design D4）。
///
/// GUI 侧 spawn（args = 绑定的会话 id）→ `attach ask {id, ActorRef<Self>>}`
/// 登记进服务配对表；强引用住 GUI 映射表项（S2），组件销毁/关签时随表项
/// 脱落 → actor 自停 → 配对表弱引用探测为陈旧（S1 attach 时替换）。
#[derive(Debug, Clone)]
pub struct TerminalSink {
    /// 绑定的会话 id（配对表反查与诊断）。
    pub session_id: String,
}

impl Actor for TerminalSink {
    type Args = String;
    type Error = Infallible;

    async fn on_start(session_id: String, _actor: ActorRef<Self>) -> Result<Self, Self::Error> {
        Ok(Self { session_id })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use app_core::kameo::actor::Spawn;
    use std::time::Duration;

    /// 服务侧命名 + 起停语义（S2 在本真实类型上的复核）。
    #[app_core::tokio::test(crate = "app_core::tokio")]
    async fn sink_spawn_and_raii_stop() {
        let prepared = TerminalSink::prepare();
        let actor_ref = prepared.actor_ref().clone();
        prepared.spawn("sess-1".to_string());
        assert!(actor_ref.is_alive());

        let weak = actor_ref.downgrade();
        drop(actor_ref); // 强引用脱落（S2: GUI 表项移除同型）
        for _ in 0..200 {
            if !weak.is_alive() {
                break;
            }
            app_core::tokio::time::sleep(Duration::from_millis(5)).await;
        }
        assert!(!weak.is_alive(), "S2: 表项脱落即自停");
        assert!(weak.upgrade().is_none());
    }
}

// ---------- 配对表（task 2.3, design D4 + S1/S2） ----------

use crate::contract::SessionId;
use app_core::kameo::actor::{ActorId, Spawn, WeakActorRef};
use std::collections::HashMap;

/// attach 配对表：`会话 id -> WeakActorRef<TerminalSink>`。
///
/// S2（RAII）：**表内存 Weak**，强引用住 GUI 映射表项——表项移除（关签）
/// 即强引用脱落 → actor 自停 → 本表探测为陈旧。
/// S1（惰性探测）：kameo 无 watch；陈旧判定 = `upgrade()` 成功与否，
/// 在 attach 时进行（陈旧 → 替换）。
#[derive(Default)]
pub struct PairingTable {
    entries: HashMap<SessionId, WeakActorRef<TerminalSink>>,
}

/// attach 冲突（design D4「活配对拒绝并点名」）。
#[derive(Debug, Clone, PartialEq)]
pub enum AttachConflict {
    /// 已有**活**配对（Weak upgrade 成功 = 活）；载荷 = 占用者 actor id。
    Occupied(ActorId),
}

impl PairingTable {
    pub fn new() -> Self {
        Self {
            entries: HashMap::new(),
        }
    }

    /// 登记（task 2.3 三路径）：
    /// - **首挂**：无条目 → 插入 Weak，`Ok(())`；
    /// - **重复拒绝**：占用者活着 → `Err(Occupied(占用者 id))`，表不动；
    /// - **陈旧替换**：占用者已死（upgrade None）→ 换入新 Weak，`Ok(())`。
    pub fn register(
        &mut self,
        id: SessionId,
        sink: &ActorRef<TerminalSink>,
    ) -> Result<(), AttachConflict> {
        if let Some(existing) = self.entries.get(&id)
            && let Some(strong) = existing.upgrade()
        {
            return Err(AttachConflict::Occupied(strong.id()));
        }
        self.entries.insert(id, sink.downgrade());
        Ok(())
    }

    /// 活配对判定（S1：upgrade 成功 = 活）。
    pub fn is_live(&self, id: SessionId) -> bool {
        self.entries
            .get(&id)
            .is_some_and(|w| w.upgrade().is_some())
    }

    /// 摘除（close 路径, task 2.7）。
    pub fn remove(&mut self, id: SessionId) -> Option<WeakActorRef<TerminalSink>> {
        self.entries.remove(&id)
    }

    /// 条目数（观测/测试）。
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }
}

/// 起身份 actor（GUI attach 流程, task 2.4）。
///
/// 惰性 1-worker runtime 静态：kameo `spawn` 需 tokio 上下文，而服务侧
/// runtime 不外借（D7 依赖边：agent-subsystem 不含宿主运行时）。
/// 判活面与驱动无关：配对表一律走 `upgrade()`（Arc 计数，S1/S2 结论）。
pub fn spawn_sink(session_id: SessionId) -> ActorRef<TerminalSink> {
    static RT: std::sync::OnceLock<app_core::tokio::runtime::Runtime> = std::sync::OnceLock::new();
    let rt = RT.get_or_init(|| {
        app_core::tokio::runtime::Builder::new_multi_thread()
            .worker_threads(1)
            .enable_all()
            .build()
            .expect("terminal-sink runtime")
    });
    let _guard = rt.enter();
    let prepared = TerminalSink::prepare();
    let actor_ref = prepared.actor_ref().clone();
    prepared.spawn(session_id.0.to_string());
    actor_ref
}

#[cfg(test)]
mod pairing_tests {
    use super::*;
    use app_core::kameo::actor::Spawn;
    use std::time::Duration;

    fn spawn_sink(session: &str) -> ActorRef<TerminalSink> {
        let prepared = TerminalSink::prepare();
        let actor_ref = prepared.actor_ref().clone();
        prepared.spawn(session.to_string());
        actor_ref
    }

    /// task 2.3 验证：首挂 / 重复拒绝（点名占用者）/ 陈旧替换 三路径。
    #[app_core::tokio::test(crate = "app_core::tokio")]
    async fn attach_three_paths() {
        let mut table = PairingTable::new();
        let id = SessionId(1);

        // 首挂
        let a = spawn_sink("s1");
        assert!(table.register(id, &a).is_ok(), "首挂成功");
        assert!(table.is_live(id));
        assert_eq!(table.len(), 1);

        // 重复：活配对 → 拒绝并点名（占用者 = a 的 actor id），表不动
        let b = spawn_sink("s1-retry");
        let err = table.register(id, &b).expect_err("活配对应拒绝");
        assert_eq!(err, AttachConflict::Occupied(a.id()), "点名占用者");
        assert_eq!(table.len(), 1, "拒绝不动表");

        // 陈旧：a 强引用脱落（GUI 表项移除同型）→ actor 自停 → 替换成功
        let weak_a = a.downgrade();
        drop(a);
        for _ in 0..200 {
            if !weak_a.is_alive() {
                break;
            }
            app_core::tokio::time::sleep(Duration::from_millis(5)).await;
        }
        assert!(!weak_a.is_alive(), "强引用脱落后 actor 自停 (S2)");
        assert!(!table.is_live(id), "配对表探测为陈旧 (S1)");
        assert!(table.register(id, &b).is_ok(), "陈旧替换成功");
        assert!(table.is_live(id));
        assert_eq!(table.len(), 1, "替换不增条目");

        // remove（2.7 close 清理面）
        assert!(table.remove(id).is_some());
        assert!(table.is_empty());
    }
}

// ---- change `retire-router-vml` 3.4 (D5 归位): SinkRef 归位本 crate
// (pairing 同居 —— 类型本就只指 TerminalSink)。原 sink.rs 文档随迁:
//
// `SinkRef` 不透明柄 (task 4.5, design D2): `components`/`sinks` 两表在
// shell 持有它、drop 它 —— sink actor 起停封在本 crate, 类型面与
// agent 域同居。attach 经 `SessionsDomain::attach` typed 命令,
// 载荷取 `SinkRef::actor_ref`。

/// 会话身份 actor 的强引用柄 (S2: 表内存柄, 掉表即 drop, actor 自停)。
/// 字段 pub(crate): 只有本 crate 能取用底层 actor 发信封。
#[derive(Clone)]
pub struct SinkRef {
    pub(crate) actor: app_core::kameo::actor::ActorRef<TerminalSink>,
}

impl std::fmt::Debug for SinkRef {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("SinkRef")
    }
}

impl SinkRef {
    /// 起一个 sink actor ([`spawn_sink`] 直连点)。
    pub fn spawn(session_id: SessionId) -> Self {
        Self {
            actor: spawn_sink(session_id),
        }
    }
}

impl SinkRef {
    /// 取底层 actor 引用（attach 命令的载荷；调用方**不点名类型** ——
    /// kameo 类型仍止步本 crate 的类型面，主 crate 只经推断透传）。
    pub fn actor_ref(&self) -> app_core::kameo::actor::ActorRef<TerminalSink> {
        self.actor.clone()
    }
}

#[cfg(test)]
mod sink_ref_tests {
    use super::*;

    /// change `retire-router-vml` 3.4 (sink 归位): GUI 侧 sink 句柄的跨线程
    /// 约束 (探针随类型迁 pairing, 断言零改写)。
    #[test]
    fn sink_handle_is_send_sync_static() {
        fn assert_send_sync_static<T: Send + Sync + 'static>() {}
        // 底层 actor 载荷类型仍是 TerminalSink (服务侧登记面)
        assert_send_sync_static::<TerminalSink>();
        // 门面柄满足跨线程约束 (S2 表内 Clone/Drop 驱动 actor 自停)
        assert_send_sync_static::<SinkRef>();
        let s = TerminalSink {
            session_id: "sess-probe".to_string(),
        };
        assert_eq!(s.session_id, "sess-probe");
    }
}
