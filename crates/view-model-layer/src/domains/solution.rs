//! solution 域（项目树）：树镜像 + 操作/load 台账 + 行徽标。

use std::collections::{HashMap, HashSet};

use service_manager::{Corr, Envelope};
use solution_service::contract::{
    GitOpFinished, KIND_GIT_OP_FINISHED, KIND_OP_REPLY as KIND_SOLUTION_REPLY,
    KIND_TREE_CHANGED as KIND_SOLUTION_CHANGED, OpResult as SolOpResult, RepoState,
    TreeChanged as SolTreeChanged, TreeSnapshot, badge_key, action_label,
};

use crate::push_notice;

/// solution 域五件套（原 `ServiceLayer` 字段逐字搬家，task 1.2）。
#[derive(Default)]
pub struct SolutionVM {
    /// 项目树镜像（`tree_changed` 快照 + 操作回执自带快照；视图/交树渲染源）。
    pub tree_view: Option<TreeSnapshot>,
    /// 行徽标数据（change solution-git-sync D4）：最近一次 git 结果检视
    /// 过的每个仓 path → state；键经 `badge_key` 归一（反斜杠/正斜杠）。
    pub repo_status: HashMap<String, RepoState>,
    /// solution 操作成功回执的 **action_id**（非 load 的 Ok 配对；表单签
    /// 自关消费 — design D7: 路由按 id 不按文案）。
    pub sol_successes: Vec<String>,
    /// solution watch 握手已发出（同 agent 的 loading 规避时序，task 2.2）。
    pub solution_watch_sent: bool,
    /// solution 操作台账: corr -> (action_id, 标签)（回执/route_error 配对）。
    /// design D7: **id 用于路由, label 只进显示文案** — 改文案不得改行为。
    pub pending_sol_ops: HashMap<Corr, (String, String)>,
    /// solution load 台账: corr 集合（回执进 `load_results` 供打开链路拉取）。
    pub pending_loads: HashSet<Corr>,
    /// load 回执队列: corr -> 回执（打开链路轮询消费——pull 模式纪律：
    /// 不 oneshot await，确定性测试调度器禁止外线程唤醒，design D8）。
    pub load_results: Vec<(Corr, SolOpResult)>,
    /// **add-solution 表单的乐观态**（task 5.2 自 `TerminalApp` 迁入）：
    /// 在途位 + 行内错误。成功回执由 `poll_sessions` 消费（自关签），
    /// 失败 notice 按 action_id 同步行内错误 —— 都归本域，表单签读它。
    pub sol_config_inflight: bool,
    /// 行内错误文案（打开新签即清 —— 陈错不跨签存续）。
    pub sol_config_error: Option<String>,
}

impl SolutionVM {
    /// 本域入站分发（task 1.3）：树镜像 / 操作回执（含打开链路回执队列
    /// 与表单自关成功队列）/ git 完成事件（行徽标 + notice）。
    pub fn on_event(&mut self, env: &Envelope, notices: &mut Vec<(Option<String>, String)>) {
        match env.kind {
            KIND_SOLUTION_CHANGED => {
                if let Ok(changed) = env.downcast::<SolTreeChanged>() {
                    self.tree_view = Some(changed.0.clone());
                }
            }
            KIND_SOLUTION_REPLY => {
                let corr = env.corr;
                let is_load = corr.is_some_and(|c| self.pending_loads.remove(&c));
                let paired = corr.and_then(|c| self.pending_sol_ops.remove(&c));
                match env.downcast::<SolOpResult>() {
                    Ok(res) => {
                        let res = res.clone();
                        if let Ok(snap) = &res {
                            // 回执自带快照: 镜像零回程（对齐 SessionsChanged 纪律）
                            self.tree_view = Some(snap.clone());
                        }
                        if is_load {
                            // 打开链路: 落回执队列, 由 begin_open 的轮询拉取
                            if let Some(c) = corr {
                                self.load_results.push((c, res));
                            }
                        } else if let Err(e) = &res {
                            if let Some((action_id, label)) = &paired {
                                // 路由键 = action_id, label 只进文案 (D7)
                                push_notice(
                                    notices,
                                    Some(action_id.as_str()),
                                    format!("{label}失败: {e}"),
                                );
                            }
                        } else if let Some((action_id, _)) = &paired {
                            // 非 load 的 Ok 配对 → 成功队列 (表单签自关)
                            self.sol_successes.push(action_id.clone());
                        }
                    }
                    Err(_) => {
                        if let Some((action_id, label)) = &paired {
                            push_notice(
                                notices,
                                Some(action_id.as_str()),
                                format!("{label}失败: 回执类型不匹配"),
                            );
                        }
                    }
                }
            }
            // ---- change solution-git-worktree 5.2: git 操作完成事件 ----
            // 无 corr 的 tell (design D1) —— 按 kind 直取, 不进销账表,
            // 迟到也无死信噪音; 按 action_id 入 notice (node-actions:
            // 按 id 路由不按 label)。
            KIND_GIT_OP_FINISHED => {
                if let Ok(done) = env.downcast::<GitOpFinished>() {
                    // 行徽标数据 (solution-git-sync D4): 本次运行检视过
                    // 的每个仓 → path→state (键经 badge_key 归一)
                    for st in &done.statuses {
                        self.repo_status.insert(badge_key(&st.path), st.state);
                    }
                    // 文案用 label (solution-git-sync D5, 未知 id 回退裸
                    // id); 成功且带 detail（merge 摘要）→ 一并上屏
                    // (spec: completion notice reports the merge result)
                    let name = action_label(&done.action_id).unwrap_or(done.action_id.as_str());
                    let text = if done.ok {
                        if done.detail.is_empty() {
                            format!("{name}完成: {}", done.target)
                        } else {
                            format!("{name}完成: {} — {}", done.target, done.detail)
                        }
                    } else {
                        format!("{name}失败: {}", done.detail)
                    };
                    push_notice(notices, Some(done.action_id.as_str()), text);
                }
            }
            _ => {}
        }
    }
    /// ROUTE_ERROR 试配臂 (design D29): 动作台账按 action_id 点名
    /// (不落笼统文案), load 链路失败也进回执队列 (打开流程统一收口)。
    pub fn note_route_error(&mut self, corr: Option<Corr>, msg: &str) -> crate::RouteErr {
        let Some(c) = corr else {
            return crate::RouteErr::Unclaimed;
        };
        if let Some((action_id, label)) = self.pending_sol_ops.remove(&c) {
            return crate::RouteErr::Claimed(Some((Some(action_id), format!("{label}失败: {msg}"))));
        }
        if self.pending_loads.remove(&c) {
            self.load_results.push((
                c,
                Err(solution_service::contract::OpError::Persist(format!(
                    "solution 服务请求失败: {msg}"
                ))),
            ));
            return crate::RouteErr::Claimed(None);
        }
        crate::RouteErr::Unclaimed
    }


}

/// delete-worktree 会话前置门的**判决本体**(task 2.10, D26; change
/// agent-worktree-sessions D2 路线 A)。
///
/// 原实现把 `fs::canonicalize` 磁盘调用混在判决里(app.rs 内联闭包)——
/// "判决里混了 IO"是第三类越界。现拆开:
/// - 规范化归宿主能力(`crate::host::canonicalize_or_self`),shell 在
///   事件边界把一切路径**先规范后入参**;
/// - 本函数只剩纯路径比较,无头可断(输入全是规范化后的事实)。
///
/// 返回 `Some((所属 project 名, 占住它的会话名))` = 应拦下;
/// `None` = 无主 worktree 或无会话占用, 放行。
///
/// 入参形状(全部 canonical 化):
/// - `wt_canon`: 待删 worktree 的规范化路径;
/// - `projects`: `(owner 名, [canon worktree 路径], canon 所属 root)`;
/// - `sessions`: `(会话名, canon project_root)`。
pub fn worktree_gate(
    wt_canon: &std::path::Path,
    projects: &[(String, Vec<std::path::PathBuf>, std::path::PathBuf)],
    sessions: &[(String, std::path::PathBuf)],
) -> Option<(String, String)> {
    // 找 wt 的属主 (原判决: worktree 路径全等 —— canon 后比较)
    let (owner_name, owner_wts, owner_root) = projects
        .iter()
        .find(|(_, wts, _)| wts.iter().any(|w| w == wt_canon))?;
    // 属主 root 或 worktree 根下有任意状态的会话 (含 Exited) → 拦
    let (busy, _) = sessions
        .iter()
        .find(|(_, root)| root == owner_root || owner_wts.iter().any(|w| w == root))?;
    Some((owner_name.clone(), busy.clone()))

}

#[cfg(test)]
mod gate_tests {
    use super::worktree_gate;
    use std::path::PathBuf;

    fn projects() -> Vec<(String, Vec<PathBuf>, PathBuf)> {
        vec![
            ("alpha".into(), vec![PathBuf::from("/repo/wt-a")], PathBuf::from("/repo")),
            ("beta".into(), vec![PathBuf::from("/other/wt-b1"), PathBuf::from("/other/wt-b2")], PathBuf::from("/other")),
        ]
    }

    /// 纯比较三面: 属主命中 / 无主放行 / 有主无会话放行。
    #[test]
    fn gate_verdicts_are_pure_path_equality() {
        let p = projects();
        // wt-a 属 alpha, 但 alpha 无会话 → 放行
        assert_eq!(worktree_gate(PathBuf::from("/repo/wt-a").as_path(), &p, &[]), None);
        // 会话在 alpha 的 root 上 → 拦, 点名 owner+session
        let s = vec![("pi-1".to_string(), PathBuf::from("/repo"))];
        assert_eq!(
            worktree_gate(PathBuf::from("/repo/wt-a").as_path(), &p, &s),
            Some(("alpha".into(), "pi-1".into()))
        );
        // 会话直接挂在 worktree 根上 → 拦
        let s2 = vec![("pi-2".to_string(), PathBuf::from("/other/wt-b2"))];
        assert_eq!(
            worktree_gate(PathBuf::from("/other/wt-b2").as_path(), &p, &s2),
            Some(("beta".into(), "pi-2".into()))
        );
        // 无主 worktree → 放行 (spec: 门只管有主的)
        assert_eq!(worktree_gate(PathBuf::from("/stray").as_path(), &p, &s2), None);
    }
}

#[cfg(test)]
mod ledger_tests {
    //! task 4.2 断言下移: solution 台账四臂 (load 队列 / 成功自关 /
    //! 失败按 id 路由 / git 徽标+文案) 的 VM 级权威钉。

    use super::*;
    use service_manager::{Address, InstanceId, Payload, Route, ServiceName};
    use solution_service::contract::{OpError, RepoStatus, KIND_OP_REPLY};

    fn reply<T: 'static + Send + Sync>(corr: Corr, payload: T) -> Envelope {
        Envelope::new(
            Route::Service(ServiceName::from("gui")),
            Address::instance(InstanceId(9)),
            KIND_OP_REPLY,
            Payload::new(payload),
        )
        .with_corr(corr)
    }
    fn tell<T: 'static + Send + Sync>(kind: &'static str, payload: T) -> Envelope {
        Envelope::new(
            Route::Service(ServiceName::from("gui")),
            Address::instance(InstanceId(9)),
            kind,
            Payload::new(payload),
        )
    }

    /// load 臂: pending_loads 在册的回执进 load_results 队列 (打开链路
    /// pull 消费), 不入成功队列; 镜像随回执自带快照零回程。
    #[test]
    fn load_reply_lands_queue_not_successes() {
        let mut vm = SolutionVM::default();
        vm.pending_loads.insert(Corr(1));
        let mut n = Vec::new();
        vm.on_event(&reply::<SolOpResult>(Corr(1), Ok(TreeSnapshot::default())), &mut n);
        assert_eq!(vm.load_results.len(), 1, "队列落账");
        assert!(vm.sol_successes.is_empty(), "load 不算操作成功");
        assert!(vm.tree_view.is_some(), "回执自带镜像");
        assert!(n.is_empty());
    }

    /// 失败臂: notice 路由键 = action_id (非文案), label 只进文本 (D7)。
    #[test]
    fn failure_routes_by_action_id_not_label() {
        let mut vm = SolutionVM::default();
        vm.pending_sol_ops
            .insert(Corr(2), ("add-solution".into(), "添加 solution".into()));
        let mut n = Vec::new();
        vm.on_event(
            &reply::<SolOpResult>(Corr(2), Err(OpError::Persist("boom".into()))),
            &mut n,
        );
        let (id, text) = n.pop().expect("notice 落账");
        assert_eq!(id.as_deref(), Some("add-solution"), "路由按 id");
        assert!(text.contains("添加 solution") && text.contains("boom"), "文案含 label+原因");
        assert!(vm.pending_sol_ops.is_empty(), "销账");
    }

    /// 成功臂: 非 load 的 Ok 配对 → 成功队列 (表单签自关的判据)。
    #[test]
    fn success_enqueues_action_id() {
        let mut vm = SolutionVM::default();
        vm.pending_sol_ops
            .insert(Corr(3), ("add-solution".into(), "添加 solution".into()));
        let mut n = Vec::new();
        vm.on_event(&reply::<SolOpResult>(Corr(3), Ok(TreeSnapshot::default())), &mut n);
        assert_eq!(vm.sol_successes, vec!["add-solution".to_string()]);
        assert!(n.is_empty(), "成功零噪音");
    }

    /// 类型错配臂: 载荷下不对 → 按 id 点名"回执类型不匹配", 不 panic。
    #[test]
    fn type_mismatch_names_action() {
        let mut vm = SolutionVM::default();
        vm.pending_sol_ops
            .insert(Corr(4), ("git.pull".into(), "拉取".into()));
        let mut n = Vec::new();
        vm.on_event(&reply(Corr(4), 42u32), &mut n);
        assert!(n.iter().any(|(id, t)| id.as_deref() == Some("git.pull")
            && t.contains("类型不匹配")), "{n:?}");
    }

    /// git 完成 tell: 徽标键经 badge_key 归一 (正反斜杠同键) + 文案走
    /// action_label 同源表 (未知 id 回退裸 id)。
    #[test]
    fn git_finished_badges_and_label() {
        let mut vm = SolutionVM::default();
        let mut n = Vec::new();
        vm.on_event(
            &tell(
                KIND_GIT_OP_FINISHED,
                GitOpFinished {
                    action_id: "git.push".into(),
                    target: "C:\\repo\\wt".into(),
                    ok: false,
                    detail: "rejected".into(),
                    statuses: vec![
                        RepoStatus { path: "C:\\repo\\wt".into(), state: RepoState::Conflict },
                        RepoStatus { path: "C:/repo/wt".into(), state: RepoState::Clean },
                    ],
                },
            ),
            &mut n,
        );
        let k = badge_key("C:/repo/wt");
        assert_eq!(vm.repo_status.get(&k), Some(&RepoState::Clean), "同键覆盖, 不双记");
        assert_eq!(vm.repo_status.len(), 1, "归一后单键");
        let (id, text) = n.pop().expect("失败点名");
        assert_eq!(id.as_deref(), Some("git.push"));
        assert!(text.contains("rejected"));
    }
}
