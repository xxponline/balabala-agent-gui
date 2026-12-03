//! workspace 域（工作区打开生命周期, design D15/D23; task 2.6 状态族迁入）。

use std::collections::HashSet;
use std::path::PathBuf;
use std::time::Instant;

use service_manager::Corr;
use solution_service::contract::TreeSnapshot;

/// 当前打开的工作区: 目录 + UI 折叠态。
///
/// task 2.6 自 `src/workspace/mod.rs` 迁入（模型区, 零 gpui —— 它是
/// [`WorkspaceVM`] 的字段类型, 与域状态同居）; 主 crate 经
/// `crate::workspace::Workspace` re-export 继续可用。
///
/// 会话与 active 不在此存 — 一律读 AgentService 投影
/// (`sessions_view()`, change solution-overview); 所属 Project 由
/// `AgentEntity::project_root()` 即 cwd 决定 (spec: Session working
/// directory)。
pub struct Workspace {
    /// 工作区目录绝对路径 (去重身份; 右树扫描根)。
    pub path: PathBuf,
    /// 折叠的 Project 行 (易失, 不持久化 — 对齐"折叠态不持久化"立场;
    /// 纯 UI 层状态, 留本地 — 定案 2026-11-23)。
    pub collapsed_projects: HashSet<PathBuf>,
    /// 折叠的 Solution 行 (同上: 易失、不持久化)。
    ///
    /// 键 = `solution://<path>` 节点 id (change solution-overview D2 —
    /// 与 project 行的裸路径键不同命名空间, 不会撞)。
    pub collapsed_solutions: HashSet<String>,
}

impl Workspace {
    pub fn new(path: PathBuf) -> Self {
        Self {
            path,
            collapsed_projects: HashSet::new(),
            collapsed_solutions: HashSet::new(),
        }
    }
}

/// 打开代号: `begin_open` 自增, `commit_open` 校验 — 旧 load 的结果
/// 直接丢弃 (design D5: 切换与在途加载的竞态)。
pub type LoadEpoch = u64;

/// workspace 域（task 2.6: `TerminalApp` 四字段迁入, 壳零字段零转发）。
///
/// **epoch 计数住在 VM**（design D15 修正）: [`WorkspaceVM::begin_attempt`]
/// 返回本次尝试的代号, shell 只拿返回值喂后台 task 与回灌口 —— 否则
/// "壳零字段" 与 D23 "begin_open 起 epoch" 自相矛盾。
/// 原字段名逐字保留（机械搬家零改名）; `open_failure` 的正式路径
/// （错误框 + 退出）仍由 shell 在回灌时执行 —— 对话框是宿主能力 (D25)。
#[derive(Default)]
pub struct WorkspaceVM {
    /// 当前打开的工作区 (单实例, spec: Startup workspace restore;
    /// None = 空态, 等待目录选择器)。
    pub workspace: Option<Workspace>,
    /// 打开代号（见 [`LoadEpoch`]）。
    pub load_epoch: LoadEpoch,
    /// 最近一次工作区打开失败 (错误框+退出路径的测试观测面;
    /// 正式构建在记录后 dialog + exit)。
    pub open_failure: Option<String>,
    /// 最近一次持久化失败的错误信息 (在 solution-overview 顶部显示; spec:
    /// Persistence write failure surfacing — 配置写失败红条)。
    pub save_error: Option<String>,
    /// 打开编排状态机 (task 2.8, D23) —— 取代 `begin_open` 的两个轮询
    /// 循环; 主泵每拍 `advance` 推一格, 无第三驱动者。
    pub load: LoadState,
    /// MRU 历史列表 (most-recent-first; D15 修正 2: **列表是 VM 状态**,
    /// `History::load_at`/`save_at` 磁盘读写归宿主 —— 启动回灌
    /// [`Self::note_history_loaded`], 记录走 [`Self::push_history`]
    /// 返回整表交壳落盘)。
    pub history: Vec<PathBuf>,
}

impl WorkspaceVM {
    /// 历史封顶条数 (规则随 `History::push` 迁入 VM; 文件形状留宿主。
    /// 与 `workspace::history::MAX_RECENT` 同值, 测试钉死不漂移)。
    pub const HISTORY_MAX: usize = 10;

    /// 启动回灌: 宿主读盘结果作参数进来 (D25)。
    pub fn note_history_loaded(&mut self, entries: Vec<PathBuf>) {
        self.history = entries;
    }

    /// 记一次打开: 置顶 + 去重 + 封顶 (判决在 VM); 返回**整表**交壳
    /// 经宿主 `History::save_recent_at` 落盘 —— VM 只见参数, 不碰磁盘。
    pub fn push_history(&mut self, dir: PathBuf) -> Vec<PathBuf> {
        self.history.retain(|p| *p != dir);
        self.history.insert(0, dir);
        self.history.truncate(Self::HISTORY_MAX);
        self.history.clone()
    }

    /// 起一次打开尝试: 代号自增并返回（task 2.6 —— 计数器归 VM）。
    pub fn begin_attempt(&mut self) -> LoadEpoch {
        self.load_epoch += 1;
        self.load_epoch
    }
}

/// 打开超时 (墙钟 5s —— submit 与回执两段共用, design D23: 按拍计会让
/// 8ms 快泵期的"未响应"比今天早到约 6 倍, 故只与 `Instant` 比较)。
pub const OPEN_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(5);
/// submit 重试间距 (原 `SUBMIT_TRIES×50ms` 的 50ms —— 时间闸, 与拍频
/// 解耦: 8ms burst 期也不会提前烧完重试次数)。
pub const SUBMIT_TRY_GAP: std::time::Duration = std::time::Duration::from_millis(50);
/// submit 重试上限 (原值 100; 与 5s 死线等距, 留作"重试烧穿"兜底)。
pub const SUBMIT_TRIES: u32 = 100;

/// 打开编排状态机 (task 2.8, design D23 —— 业务归 WorkspaceVM, **不是**
/// SolutionVM: transport 走 solution-service, 但"打开工作区走到哪一步"
/// 与 epoch/open_failure 同拍翻转, VM 边界不等于服务边界)。
///
/// 取代 `begin_open` 的 `SUBMIT_TRIES×50ms` / `REPLY_TRIES×5ms` 两个
/// 轮询循环。与 D23 草图的唯一偏差: 不设驻留的 `Ready(TreeSnapshot)` ——
/// 快照经 [`WorkspaceVM::note_reply`] 一次性交给壳直接喂 `commit_open`,
/// 成功即回 Idle; 大对象不在 VM 过夜 (对齐"VM 零驻留外部大块"口径)。
#[derive(Debug)]
pub enum LoadState {
    /// 无在途打开。
    Idle,
    /// 后台 `probe_open` 在途 (fs 属宿主能力 D25, task 只跑探测不碰泵)。
    Probing { epoch: LoadEpoch, path: PathBuf },
    /// 探测已过: 提交 LoadReq + 拉回执, 每拍一格。
    Pending {
        epoch: LoadEpoch,
        path: PathBuf,
        /// 死线 (自进入 Pending 起算 5s, 覆盖 submit+回执两段)。
        deadline: Instant,
        /// 下次 submit 重试的最早时刻 (时间闸, [`SUBMIT_TRY_GAP`])。
        next_try_at: Instant,
        /// 重试余次。
        submit_tries_left: u32,
        /// 已拿到的回执 corr (submit 成功前为 None)。
        corr: Option<Corr>,
        /// 最近一次 submit 失败文案 (超时臂沿用"点名"口径)。
        last_err: String,
    },
    /// 失败终态 (sticky 到下次 begin_open; `open_failure` 同步记录)。
    Failed { epoch: LoadEpoch, msg: String },
}

impl Default for LoadState {
    fn default() -> Self {
        LoadState::Idle
    }
}

/// 回执落账后壳要执行的结局。
#[derive(Debug)]
pub enum LoadResolved {
    /// 树快照到账 → 壳走 `commit_open(epoch, path, Ready(snapshot))`。
    Ready {
        epoch: LoadEpoch,
        path: PathBuf,
        snapshot: TreeSnapshot,
    },
    /// 服务判死 → 壳走 `surface_fatal(msg)` (lease 外, D8)。
    Failed { epoch: LoadEpoch, msg: String },
}

impl WorkspaceVM {
    /// `begin_open` 入口: epoch++ → Probing (后台 task 只跑 probe)。
    /// 返回 `(epoch, 旧在途 corr)` —— 旧 attempt 被覆盖时其 corr 交壳
    /// `abandon_load` 销账 (今天靠旧 task 自然超时回收, 改状态机后
    /// 不残留: 换 attempt 即清)。
    pub fn open_now(&mut self, path: PathBuf, now: Instant) -> (LoadEpoch, Option<Corr>) {
        let stale = match &mut self.load {
            LoadState::Pending { corr, .. } => corr.take(),
            _ => None,
        };
        let epoch = self.begin_attempt();
        self.load = LoadState::Probing { epoch, path };
        let _ = now;
        (epoch, stale)
    }

    /// probe 判死回灌 (epoch 守卫: 非当前 attempt = no-op, 返回 false
    /// 即"已被更新尝试覆盖, 不弹框")。命中则记 `open_failure` + Failed。
    pub fn note_probe_failed(&mut self, epoch: LoadEpoch, msg: &str) -> bool {
        match &mut self.load {
            LoadState::Probing { epoch: e, .. } if *e == epoch => {
                self.load = LoadState::Failed { epoch, msg: msg.to_string() };
                self.open_failure = Some(msg.to_string());
                true
            }
            _ => false,
        }
    }

    /// probe 通过回灌: Probing → Pending (死线从此刻起算 —— 原实现
    /// 的 5s 预算同样不含 probe 段)。
    pub fn note_probe_ok(&mut self, epoch: LoadEpoch, now: Instant) -> bool {
        match &mut self.load {
            LoadState::Probing { epoch: e, path } if *e == epoch => {
                let path = path.clone();
                self.load = LoadState::Pending {
                    epoch,
                    path,
                    deadline: now + OPEN_TIMEOUT,
                    next_try_at: now, // 首拍立即 submit (原实现先 submit 后睡)
                    submit_tries_left: SUBMIT_TRIES,
                    corr: None,
                    last_err: "solution 服务不可达".to_string(),
                };
                true
            }
            _ => false,
        }
    }

    /// 每拍取一次 submit 机会 (时间闸 + 余次闸双限, 无 corr 时才发)。
    /// 返回 `(epoch, path)` 交壳 `submit_solution_load`。
    pub fn next_try(&mut self, now: Instant) -> Option<(LoadEpoch, PathBuf)> {
        match &mut self.load {
            LoadState::Pending {
                epoch,
                path,
                next_try_at,
                submit_tries_left,
                corr: None,
                ..
            } if now >= *next_try_at && *submit_tries_left > 0 => {
                *submit_tries_left -= 1;
                *next_try_at = now + SUBMIT_TRY_GAP;
                Some((*epoch, path.clone()))
            }
            _ => None,
        }
    }

    /// submit 成功回灌 (epoch 守卫: 迟到的旧 attempt 回执不入账 ——
    /// 其 corr 已在 `open_now` 被 abandon, 入台账反成孤儿)。
    pub fn note_submitted(&mut self, epoch: LoadEpoch, corr: Corr) {
        if let LoadState::Pending { epoch: e, corr: c, .. } = &mut self.load {
            if *e == epoch {
                *c = Some(corr);
            }
        }
    }

    /// submit 失败回灌: 记文案, 等下一拍重试或超时臂收。
    pub fn note_submit_err(&mut self, epoch: LoadEpoch, msg: String) {
        if let LoadState::Pending { epoch: e, last_err, .. } = &mut self.load {
            if *e == epoch {
                *last_err = msg;
            }
        }
    }

    /// 在途 corr (回执拉取位)。壳据此每拍 `take_load_result` 摸一次。
    pub fn poll_corr(&self) -> Option<(LoadEpoch, Corr)> {
        match &self.load {
            LoadState::Pending { epoch, corr: Some(c), .. } => Some((*epoch, *c)),
            _ => None,
        }
    }

    /// 超时臂: 死线过线, 或 submit 重试烧穿且仍无 corr → Failed
    /// (`open_failure` 同步记录)。返回 `Some((应 abandon 的 corr, msg,
    /// epoch))` —— 销账与对话框 (lease 外, D8) 由壳执行。
    pub fn note_expired(
        &mut self,
        now: Instant,
    ) -> Option<(Option<Corr>, String, LoadEpoch)> {
        let fire = match &self.load {
            LoadState::Pending {
                deadline,
                submit_tries_left,
                corr,
                next_try_at,
                ..
            } => {
                now >= *deadline
                    || (*corr).is_none()
                        && *submit_tries_left == 0
                        && now >= *next_try_at
            }
            _ => false,
        };
        if !fire {
            return None;
        }
        let out = match std::mem::replace(&mut self.load, LoadState::Idle) {
            LoadState::Pending {
                epoch,
                corr,
                last_err,
                ..
            } => {
                // 有 corr = 服务收单未回; 无 corr = 投递未成 (点名口径同今天)
                let msg = if corr.is_some() {
                    "solution 服务未响应".to_string()
                } else {
                    last_err
                };
                (corr, msg, epoch)
            }
            other => {
                self.load = other;
                return None;
            }
        };
        self.load = LoadState::Failed {
            epoch: out.2,
            msg: out.1.clone(),
        };
        self.open_failure = Some(out.1.clone());
        Some(out)
    }

    /// 回执落账 (epoch 守卫: 非当前 attempt 的迟到件 = 吞掉返回 None,
    /// 台账已被 `take_load_result` 摘走, 无残留)。成功 → Idle + 快照
    /// 一次过交壳; 失败 → Failed + `open_failure`。
    pub fn note_reply(
        &mut self,
        epoch: LoadEpoch,
        result: Result<TreeSnapshot, String>,
    ) -> Option<LoadResolved> {
        let pending = match std::mem::replace(&mut self.load, LoadState::Idle) {
            LoadState::Pending { epoch: e, path, .. } if e == epoch => path,
            other => {
                self.load = other;
                return None;
            }
        };
        Some(match result {
            Ok(snapshot) => {
                self.load = LoadState::Idle;
                LoadResolved::Ready {
                    epoch,
                    path: pending,
                    snapshot,
                }
            }
            Err(msg) => {
                self.load = LoadState::Failed {
                    epoch,
                    msg: msg.clone(),
                };
                self.open_failure = Some(msg.clone());
                LoadResolved::Failed { epoch, msg }
            }
        })
    }

    /// 是否在途 (probing/pending 均算; 壳与测试的轻量判据)。
    pub fn is_open_inflight(&self) -> bool {
        matches!(
            self.load,
            LoadState::Probing { .. } | LoadState::Pending { .. }
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pending_at(now: Instant) -> WorkspaceVM {
        let mut vm = WorkspaceVM::default();
        let (epoch, stale) = vm.open_now(PathBuf::from("/ws"), now);
        assert_eq!(epoch, 1);
        assert_eq!(stale, None);
        assert!(vm.note_probe_ok(epoch, now));
        vm
    }

    /// design D23 超时臂: 过期 deadline → 撤回并转 Failed; Idle/Failed
    /// 不重复触发 (每拍 advance 幂等)。
    #[test]
    fn expired_deadline_walks_the_timeout_arm() {
        let now = Instant::now();
        let mut vm = pending_at(now);
        let later = now + OPEN_TIMEOUT + std::time::Duration::from_millis(1);
        let (abandon, msg, epoch) = vm.note_expired(later).expect("超时臂");
        assert_eq!(abandon, None, "未 submit 成功 = 无在途 corr");
        assert!(msg.contains("不可达"), "沿用 submit 阶段文案: {msg}");
        assert_eq!(epoch, 1);
        assert_eq!(vm.open_failure.as_deref(), Some(msg.as_str()), "失败记录同拍");
        assert!(matches!(vm.load, LoadState::Failed { .. }));
        assert!(vm.note_expired(later).is_none(), "已 Failed 不再触发");
    }

    #[test]
    fn pending_with_corr_times_out_as_unresponsive() {
        let now = Instant::now();
        let mut vm = pending_at(now);
        vm.note_submitted(1, Corr(7));
        let later = now + OPEN_TIMEOUT + std::time::Duration::from_millis(1);
        let (abandon, msg, _) = vm.note_expired(later).expect("超时臂");
        assert_eq!(abandon, Some(Corr(7)), "在途 corr 交调用方 abandon");
        assert!(msg.contains("未响应"), "回执阶段文案: {msg}");
    }

    /// 时间闸: 50ms 间距与拍频解耦 (8ms burst 不得提前烧余次), 且
    /// 重试烧穿 = 立即走超时臂点名 (不必等满 5s)。
    #[test]
    fn submit_try_is_time_gated_and_tries_exhaustion_fails_fast() {
        let now = Instant::now();
        let mut vm = pending_at(now);
        // 首拍发一次
        assert!(vm.next_try(now).is_some());
        // 8ms 快泵连拍不再发 (时间闸)
        for i in 1..6 {
            assert_eq!(vm.next_try(now + i * std::time::Duration::from_millis(8)), None);
        }
        // 50ms 后第二次
        assert!(vm.next_try(now + SUBMIT_TRY_GAP).is_some());
        // 烧穿余次 (无 corr) → 到下次重试位即点名
        if let LoadState::Pending {
            submit_tries_left, ..
        } = &mut vm.load
        {
            *submit_tries_left = 0;
        }
        let at = now + SUBMIT_TRY_GAP;
        assert!(vm.next_try(at + SUBMIT_TRY_GAP).is_none(), "余次 0 不发");
        let (abandon, msg, _) = vm.note_expired(at + SUBMIT_TRY_GAP).expect("烧穿臂");
        assert_eq!(abandon, None);
        assert!(msg.contains("不可达"), "{msg}");
    }

    /// 竞态守卫: 第二次 begin_open 覆盖在途 attempt —— 旧 corr 交壳
    /// abandon; 旧 attempt 的迟到 submit 回执 / probe 回灌 / 服务回执
    /// 全部被 epoch 守卫吞掉, open_failure 不被旧件污染。
    #[test]
    fn superseded_attempt_is_dropped_and_late_feeds_are_swallowed() {
        let now = Instant::now();
        let mut vm = pending_at(now);
        vm.note_submitted(1, Corr(7));
        // 换 attempt: 旧 corr 吐出, 旧 Pending 作废
        let (epoch2, stale) = vm.open_now(PathBuf::from("/ws2"), now);
        assert_eq!(epoch2, 2);
        assert_eq!(stale, Some(Corr(7)));
        assert!(matches!(vm.load, LoadState::Probing { epoch: 2, .. }));
        // 旧件迟到全吞
        assert!(!vm.note_probe_ok(1, now), "旧 probe 回灌 no-op");
        vm.note_submitted(1, Corr(8));
        assert_eq!(vm.poll_corr(), None, "旧 corr 不入新账");
        assert!(vm.note_reply(1, Ok(TreeSnapshot::default())).is_none(), "旧回执丢弃");
        assert!(vm.open_failure.is_none(), "旧件不污染失败记录");
        // 新 attempt 自走
        assert!(vm.note_probe_ok(2, now));
        vm.note_submitted(2, Corr(9));
        assert_eq!(vm.poll_corr(), Some((2, Corr(9))));
    }

    /// 成功臂: 快照一次过交壳 (VM 不驻留), 状态回 Idle; 服务判死臂
    /// 记 open_failure 且同一次调用返回点名文案。
    #[test]
    fn reply_arms_resolve_ready_and_failed() {
        let now = Instant::now();
        let mut vm = pending_at(now);
        vm.note_submitted(1, Corr(3));
        let got = vm
            .note_reply(1, Ok(TreeSnapshot::default()))
            .expect("ready 臂");
        match got {
            LoadResolved::Ready { epoch, path, .. } => {
                assert_eq!((epoch, path), (1, PathBuf::from("/ws")));
            }
            _ => panic!("应走 Ready"),
        }
        assert!(matches!(vm.load, LoadState::Idle), "成功即回 Idle, 快照不过夜");
        // 服务判死臂: 先验 stale epoch 吞件, 再验当前 epoch 落账
        let mut vm2 = pending_at(now);
        vm2.note_submitted(1, Corr(4));
        assert!(vm2.note_reply(9, Err("ghost".into())).is_none(), "epoch 不匹配 = 吞");
        assert!(vm2.open_failure.is_none(), "吞件不污染记录");
        match vm2.note_reply(1, Err("boom".into())).expect("判死臂") {
            LoadResolved::Failed { epoch, msg } => {
                assert_eq!((epoch, msg.as_str()), (1, "boom"));
            }
            _ => panic!("应走 Failed"),
        }
        assert_eq!(vm2.open_failure.as_deref(), Some("boom"));
        assert!(matches!(vm2.load, LoadState::Failed { .. }));
        // Failed 终态不再被每拍重复交件
        assert!(vm2.note_reply(1, Err("boom2".into())).is_none());
    }
}

#[cfg(test)]
mod history_tests {
    use super::*;

    /// D15 修正 2 验收: 置顶/去重/封顶判决在无头 VM 内完成, 磁盘零参与
    /// (返回整表是给壳落盘的"回灌回程")。
    #[test]
    fn push_history_decides_order_dedup_and_cap() {
        let mut vm = WorkspaceVM::default();
        vm.note_history_loaded(vec![PathBuf::from("/a"), PathBuf::from("/b")]);
        let after = vm.push_history(PathBuf::from("/c"));
        assert_eq!(after, vec![PathBuf::from("/c"), PathBuf::from("/a"), PathBuf::from("/b")]);
        // 重复打开 → 置顶不重复
        let after = vm.push_history(PathBuf::from("/b"));
        assert_eq!(after, vec![PathBuf::from("/b"), PathBuf::from("/c"), PathBuf::from("/a")]);
        // 封顶
        for i in 0..15 {
            vm.push_history(PathBuf::from(format!("/x{i}")));
        }
        assert_eq!(vm.history.len(), WorkspaceVM::HISTORY_MAX);
        assert_eq!(vm.history[0], PathBuf::from("/x14"));
    }
}
