//! bus_health 域（change `retire-router-vml` design D6：自
//! `view-model-layer::domains::bus_health` 归位主 crate —— 采样源换
//! 登记件后类型（`RegistryState`）住本 crate，跨 crate 无路可走）。
//!
//! 两类拍，同一个脏门：
//! - **状态拍** `sample_states`：登记件快照（spec *Debug introspection
//!   also goes through a view-model*：面板读 VM 快照，不持 transport
//!   句柄）。原 `sample_bus` 的 `pending`/`listener_backlog` 随 Router/
//!   Listener 退役（spec debug-console MODIFIED：退役行不渲染）；
//! - **环境拍** `sample_env`：`threads` / `dropped_frames` / `sessions`，
//!   由 threads-pipeline section **可见时**回灌（spec *sampled only while
//!   the section is visible* —— OS 查询留在 section 的 1s 任务里，不进泵）。
//!
//! **脏门**：与上拍逐项同值 → 返回 `false`，调用方据此**不 notify**。
//! 值一律由调用方查好后作**参数**传入（D27: VM 零 IO）。

use std::collections::BTreeMap;

use crate::service_registry::RegistryState;

/// bus_health 域 —— **debug/console 的采样快照**（design D14，D6 换血）。
#[derive(Default)]
pub struct BusHealthVM {
    /// 失败 notice 入站队列 **(action_id, 文案)** 二元组 —— 路由用前者、
    /// 显示用后者 (design D7), 消费口 `ServiceLayer::take_notices`。
    pub queue: Vec<(Option<String>, String)>,
    /// 应用级红条显示位 (D6 "状态不归位、不走队列" —— 这是**状态**,
    /// 由 View 经 notify 通道读; 写入点照常 cx.notify())。
    pub notice: Option<String>,
    /// 各服务最新登记状态快照（状态拍采样；真源 = `ServiceRegistry`,
    /// 这里是给 debug 面板的只读副本 —— 无状态事件投递通道, 可见时读）。
    pub states: BTreeMap<&'static str, RegistryState>,
    /// OS 线程数（section 可见时采；None = 平台查询失败 → 行文 unavailable）。
    pub threads: Option<u32>,
    /// 进程级丢帧累计（agent-service 只读暴露）。
    pub dropped_frames: u64,
    /// 当前会话数（sessions 镜像折算）。
    pub sessions: usize,
    /// 环境拍是否落过（首拍前 section 渲染"等待采样…" —— 与注入无关的
    /// 既有首屏口径，见 threads_pipeline render）。
    pub env_sampled: bool,
    /// **actor 通路计数（按域归因）**（clean-batch task 5.1, D8）：
    /// 四域（asset/lua/cpp/missive）VM/服务面的投递失败与 ask 超时。
    /// BTreeMap → debug 行文按域名稳定序。
    pub actor_counts: BTreeMap<&'static str, ActorDomainCounts>,
}

/// 单域 actor 通路计数（fail-fast 即败 + 调用方截止命中）。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ActorDomainCounts {
    /// try_send 即败数（信箱满 / actor 已停 / ask 打不到死 actor）。
    pub send_fails: usize,
    /// ask/操作截止时限命中数。
    pub ask_timeouts: usize,
}

impl BusHealthVM {
    /// actor 路拍（按域；每拍泵, 与状态拍同脏门口径）。逐项同值
    /// → `false` 不 notify（计数只增不减 —— 增才醒）。
    pub fn sample_actor(
        &mut self,
        domain: &'static str,
        send_fails: usize,
        ask_timeouts: usize,
    ) -> bool {
        let entry = self.actor_counts.entry(domain).or_default();
        if entry.send_fails == send_fails && entry.ask_timeouts == ask_timeouts {
            return false;
        }
        *entry = ActorDomainCounts {
            send_fails,
            ask_timeouts,
        };
        true
    }

    /// 状态拍（原 `sample_bus` 换血, design D6）。逐项同值 = 未翻转 →
    /// `false`（不 notify）。
    pub fn sample_states(&mut self, states: &BTreeMap<&'static str, RegistryState>) -> bool {
        if &self.states == states {
            return false;
        }
        self.states = states.clone();
        true
    }

    /// 环境拍（section 可见时）。同脏门。
    pub fn sample_env(
        &mut self,
        threads: Option<u32>,
        dropped_frames: u64,
        sessions: usize,
    ) -> bool {
        if self.threads == threads
            && self.dropped_frames == dropped_frames
            && self.sessions == sessions
        {
            return false;
        }
        self.threads = threads;
        self.dropped_frames = dropped_frames;
        self.sessions = sessions;
        self.env_sampled = true;
        true
    }
}

#[cfg(test)]
mod dirty_gate_tests {
    use super::BusHealthVM;
    use crate::service_registry::RegistryState;
    use std::collections::BTreeMap;

    fn states() -> BTreeMap<&'static str, RegistryState> {
        let mut m = BTreeMap::new();
        m.insert("asset", RegistryState::Available);
        m
    }

    /// task 5.5 验收原文（D6 换血续用）: 连续两拍采样值相同 → 观察者只被
    /// 唤醒一次 —— 即第二拍 `sample_*` 返回 `false`, 调用方据此跳过 notify。
    /// `pending`/`listener_backlog` 断言随退役行删除（spec 授权驱动缝）。
    #[test]
    fn identical_consecutive_samples_do_not_wake() {
        let mut vm = BusHealthVM::default();
        let s = states();
        assert!(vm.sample_states(&s), "首拍必翻转");
        assert!(!vm.sample_states(&s), "同值第二拍不唤醒");
        assert!(!vm.sample_states(&s), "同值第三拍仍不唤醒");
        let mut s2 = states();
        s2.insert("solution", RegistryState::Error);
        assert!(vm.sample_states(&s2), "states 变 → 唤醒");

        assert!(vm.sample_env(Some(42), 17, 23), "环境拍首拍必翻转");
        assert!(!vm.sample_env(Some(42), 17, 23), "同值不唤醒");
        assert!(vm.sample_env(Some(42), 17, 24), "sessions 变 → 唤醒");
        assert!(!vm.sample_env(Some(42), 17, 24), "再同值 → 不唤醒");
    }

    /// change clean-batch-actor-migration task 5.1: actor 路计数同脏门口径
    /// (连续同值不唤醒; 任一计数翻转才醒; 按域独立)。
    #[test]
    fn actor_sample_shares_dirty_gate() {
        let mut vm = BusHealthVM::default();
        assert!(vm.sample_actor("asset", 1, 0), "首拍必翻转");
        assert!(!vm.sample_actor("asset", 1, 0), "同值不唤醒");
        assert!(vm.sample_actor("asset", 1, 1), "ask 超时计数变 → 唤醒");
        assert!(vm.sample_actor("asset", 2, 1), "投递失败计数变 → 唤醒");
        assert!(!vm.sample_actor("asset", 2, 1), "再同值 → 不唤醒");
        // 按域独立: 异域计数翻转, 不踩 asset 读数。
        assert!(vm.sample_actor("lua", 1, 0), "异域计数翻转");
        assert_eq!(vm.actor_counts["asset"].send_fails, 2, "asset 不被异域踩");
        assert_eq!(vm.actor_counts["lua"].send_fails, 1, "lua 独立计数");
    }
}
