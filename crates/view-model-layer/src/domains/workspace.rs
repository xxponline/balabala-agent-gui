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
}

impl WorkspaceVM {
    /// 起一次打开尝试: 代号自增并返回（task 2.6 —— 计数器归 VM）。
    pub fn begin_attempt(&mut self) -> LoadEpoch {
        self.load_epoch += 1;
        self.load_epoch
    }
}

/// 打开编排状态机（task 2.8, design D23 —— 业务归 WorkspaceVM,
/// **不是** SolutionVM: transport 走 solution-service, 但"打开工作区走到
/// 哪一步"与 epoch/open_failure 同拍翻转, VM 边界不等于服务边界）。
///
/// 取代 `begin_open` 的 `SUBMIT_TRIES×50ms` / `REPLY_TRIES×5ms` 两个
/// 轮询循环: 超时改由**每拍比较墙钟 `deadline`**(proposal 承诺 5s 墙钟
/// 语义不变 —— 输入 burst 期泵是 8ms, 按拍计会早到约 6 倍)。
#[derive(Debug)]
pub enum LoadState {
    Idle,
    Pending {
        epoch: LoadEpoch,
        /// 提交/回执阶段共用的墙钟死线 (从进入 Pending 起算 5s)。
        deadline: Instant,
        /// 已拿到的 load 回执 corr (submit 成功前为 None, 每拍重试)。
        corr: Option<Corr>,
        /// submit 重试余次 (每拍至多一次 — 原 50ms×100 同节奏)。
        submit_tries_left: u32,
        /// 最近一次 submit 失败文案 (超时臂沿用原"点名"口径)。
        last_err: String,
        /// 打开目标 (commit 需要; 壳零字段 — D15)。
        path: PathBuf,
    },
    Ready(TreeSnapshot),
    Failed(String),
}

impl Default for LoadState {
    fn default() -> Self {
        LoadState::Idle
    }
}

impl LoadState {
    /// 进入 Pending (probe 通过后由 shell 调用)。
    pub fn pending(epoch: LoadEpoch, path: PathBuf, now: Instant, submit_tries_left: u32) -> Self {
        LoadState::Pending {
            epoch,
            deadline: now + OPEN_TIMEOUT,
            corr: None,
            submit_tries_left,
            last_err: "solution 服务不可达".to_string(),
            path,
        }
    }

    /// 每拍死线检查: Pending 且已过线 → 撤回并转 Failed。
    /// 返回 `Some((应 abandon 的 corr, 失败文案, epoch, path))` —— abandon
    /// (销在途台账) 与 `commit_open` (壳侧副作用: 红条/对话框) 由调用方执行,
    /// 本方法保持纯状态机可无头断言。
    pub fn take_timeout(
        &mut self,
        now: Instant,
    ) -> Option<(Option<Corr>, String, LoadEpoch, PathBuf)> {
        match self {
            LoadState::Pending {
                epoch,
                deadline,
                corr,
                last_err,
                path,
                ..
            } if now >= *deadline => {
                let msg = if corr.is_some() {
                    "solution 服务未响应".to_string()
                } else {
                    last_err.clone()
                };
                let out = (corr.take(), msg.clone(), *epoch, path.clone());
                *self = LoadState::Failed(msg);
                Some(out)
            }
            _ => None,
        }
    }

    /// 死线是否已过 (无头测试与调用方的轻量判据)。
    pub fn is_expired(&self, now: Instant) -> bool {
        matches!(self, LoadState::Pending { deadline, .. } if now >= *deadline)
    }

    /// 是否在途 (advance 每拍只处理 Pending)。
    pub fn is_pending(&self) -> bool {
        matches!(self, LoadState::Pending { .. })
    }
}

/// 打开超时 (墙钟 5s —— submit 与回执阶段共用一个死线, design D23)。
pub const OPEN_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(5);

#[cfg(test)]
mod tests {
    use super::*;

    /// design D23: 新增无头测试以过期 deadline 走超时臂 —— Pending 过线
    /// → take_timeout 返回 abandon 线索并转 Failed; Idle/Failed 不重复触发。
    #[test]
    fn expired_deadline_walks_the_timeout_arm() {
        let now = Instant::now();
        let mut st = LoadState::pending(3, PathBuf::from("/ws"), now, 100);
        assert!(st.is_pending());
        assert!(!st.is_expired(now), "未过线不触发");

        // 过线 (墙钟语义: 与拍频无关)
        let later = now + OPEN_TIMEOUT + std::time::Duration::from_millis(1);
        assert!(st.is_expired(later));
        let (abandon, msg, epoch, path) = st.take_timeout(later).expect("超时臂");
        assert!(abandon.is_none(), "未 submit 成功 = 无在途 corr");
        assert!(msg.contains("不可达"), "沿用 submit 阶段文案: {msg}");
        assert_eq!(epoch, 3);
        assert_eq!(path, PathBuf::from("/ws"));
        assert!(matches!(st, LoadState::Failed(_)));
        // 幂等: 已 Failed 不再触发
        assert!(st.take_timeout(later).is_none());
    }

    #[test]
    fn pending_with_corr_times_out_as_unresponsive() {
        let now = Instant::now();
        let mut st = LoadState::pending(1, PathBuf::from("/ws"), now, 100);
        if let LoadState::Pending { corr, .. } = &mut st {
            *corr = Some(Corr(7));
        }
        let later = now + OPEN_TIMEOUT + std::time::Duration::from_millis(1);
        let (abandon, msg, _, _) = st.take_timeout(later).expect("超时臂");
        assert_eq!(abandon, Some(Corr(7)), "在途 corr 交调用方 abandon");
        assert!(msg.contains("未响应"), "回执阶段文案: {msg}");
    }
}
