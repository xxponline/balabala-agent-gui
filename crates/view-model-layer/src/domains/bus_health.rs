//! bus_health 域（总线健康采样，design D14，task 5.5 落地）。

use std::collections::{BTreeMap, HashMap};

use service_manager::{InstanceId, ServiceState};

/// bus_health 域 —— **debug/console 的采样快照**（task 5.5, design D14）。
///
/// 两类拍，同一个脏门：
/// - **总线拍** `sample_bus`：每拍泵采 `{pending, listener_backlog, states}`
///   （spec *Debug introspection also goes through a view-model*：面板读
///   VM 快照，不持 transport/listener 句柄）；
/// - **环境拍** `sample_env`：`threads` / `dropped_frames` / `sessions`，
///   由 threads-pipeline section **可见时**回灌（spec *sampled only while
///   the section is visible* —— OS 查询留在 section 的 1s 任务里，不进泵）。
///
/// **脏门**：与上拍逐项同值 → 返回 `false`，调用方据此**不 notify**。
/// notify 的同轮去重只吃"同拍重复"，不吃"跨拍同值"—— 脏门补的正是后者
/// （D14）。值一律由调用方查好后作**参数**传入（D27: VM 零 IO）。
#[derive(Default)]
pub struct BusHealthVM {
    /// 失败 notice 入站队列 (task 3.8 自 `ViewModelRoot.notices` 归位:
    /// 根级注释预留的落点)。**(action_id, 文案)** 二元组 —— 路由用前者、
    /// 显示用后者 (design D7), 消费口 `ServiceLayer::take_notices`。
    pub queue: Vec<(Option<String>, String)>,
    /// 应用级红条显示位 (task 3.8 自 `TerminalApp.notice` 归位:
    /// D6 "状态不归位、不走队列" —— 这是**状态**, 由 View 经 notify
    /// 通道读; 写入点照常 cx.notify(), 不新增第三驱动者)。
    pub notice: Option<String>,
    /// router 在途请求数（泵采样）。
    pub pending: usize,
    /// GUI mailbox 积压（泵采样）。
    pub listener_backlog: usize,
    /// 各实例最新状态快照（泵采样；真源仍在 transport 层 `root.states`，
    /// 这里是给 debug 面板的只读副本）。
    pub states: HashMap<InstanceId, ServiceState>,
    /// OS 线程数（section 可见时采；None = 平台查询失败 → 行文 unavailable）。
    pub threads: Option<u32>,
    /// 进程级丢帧累计（agent-service 只读暴露）。
    pub dropped_frames: u64,
    /// 当前会话数（sessions 镜像折算）。
    pub sessions: usize,
    /// 环境拍是否落过（首拍前 section 渲染"等待采样…" —— 与注入无关的
    /// 既有首屏口径，见 threads_pipeline render）。
    pub env_sampled: bool,
    /// **actor 通路计数（按域归因）**（change clean-batch-actor-migration
    /// task 5.1, D8）：四域（asset/lua/cpp/missive）VM/服务面的投递失败
    /// 与 ask 超时。旧总线"死信/拒收"计数在 actor 路的等价物。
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
    /// actor 路拍（按域；每拍泵, 与 `sample_bus` 同脏门口径）。逐项同值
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

    /// 总线拍（每拍泵）。逐项同值 = 未翻转 → `false`（不 notify）。
    pub fn sample_bus(
        &mut self,
        pending: usize,
        listener_backlog: usize,
        states: &HashMap<InstanceId, ServiceState>,
    ) -> bool {
        if self.pending == pending
            && self.listener_backlog == listener_backlog
            && &self.states == states
        {
            return false;
        }
        self.pending = pending;
        self.listener_backlog = listener_backlog;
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
    use service_manager::{InstanceId, ServiceState};

    fn states() -> std::collections::HashMap<InstanceId, ServiceState> {
        let mut m = std::collections::HashMap::new();
        m.insert(InstanceId(1), ServiceState::Available);
        m
    }

    /// task 5.5 验收原文: 连续两拍采样值相同 → 观察者只被唤醒一次
    /// —— 即第二拍 `sample_*` 返回 `false`, 调用方据此跳过 notify。
    #[test]
    fn identical_consecutive_samples_do_not_wake() {
        let mut vm = BusHealthVM::default();
        let s = states();
        assert!(vm.sample_bus(3, 7, &s), "首拍必翻转");
        assert!(!vm.sample_bus(3, 7, &s), "同值第二拍不唤醒");
        assert!(!vm.sample_bus(3, 7, &s), "同值第三拍仍不唤醒");
        assert!(vm.sample_bus(4, 7, &s), "pending 变 → 唤醒");
        assert!(vm.sample_bus(4, 8, &s), "backlog 变 → 唤醒");
        assert!(vm.sample_bus(4, 8, &std::collections::HashMap::new()), "states 变 → 唤醒");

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
