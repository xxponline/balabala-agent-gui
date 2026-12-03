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
}
