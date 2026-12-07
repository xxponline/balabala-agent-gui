//! workspace 域（工作区打开生命周期, design D15/D23; task 2.6 状态族迁入）。

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Instant;

use agent_service::contract::{
    CloseReq, KIND_CLOSE, SessionId, SessionStatus, SessionView, SessionsChanged,
    KIND_SESSIONS_CHANGED,
};
use service_manager::{Address, Corr, Envelope, Payload, Route, Router};
use workspace_service::contract::{
    ActionDesc, GitOpFinished, KIND_GIT_OP_FINISHED, KIND_OP_REPLY as KIND_SOLUTION_REPLY,
    KIND_TREE_CHANGED as KIND_SOLUTION_CHANGED, OpResult as SolOpResult, ProjectNode, RepoState,
    TreeChanged as SolTreeChanged, TreeSnapshot, action_label, badge_key, solution_node_id,
};

use crate::push_notice;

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

// ---- 左槽行数据 (change merge-workspace-domain 3.3: 自 `workspace_overview`
// 迁入 —— 树 × 会话 × 折叠态 × 徽标的 **join 归 VM**, view 只读快照) ----

/// 当前工作区视图 (None = 未打开 → 无行)。
pub struct WsView {
    /// solution 行 — **每个 solution 一个**, 其下挂自己的 project 行
    /// (change solution-overview D1: 层级来自 `TreeSnapshot::hierarchy`)。
    pub solutions: Vec<SolutionRow>,
    /// 零 solution 时渲染 add-solution 动作 (空态条件 = 零 solution)。
    pub show_add_solution: bool,
}

/// 一个 Solution 行的渲染数据 (拥有值)。
pub struct SolutionRow {
    /// `solution://<path>` — 命名空间化身份 (D2)。v1 的 solution path 与
    /// project root 是同一目录, 裸路径会撞 id。
    pub id: String,
    /// `foo · simple` — 类型标记是与下方同名 project 行的唯一视觉区分。
    pub label: String,
    /// 完整 path (tooltip)。
    pub tooltip: String,
    /// 是否折叠 (折叠隐藏其下 project/agent 行)。
    pub collapsed: bool,
    /// 服务为该节点声明的动作 (右键菜单源)。
    pub actions: Vec<ActionDesc>,
    /// 该 solution 下的 project 行。
    pub projects: Vec<ProjectRow>,
}

/// 一个 project 行的渲染数据 (拥有值)。
pub struct ProjectRow {
    /// project root 绝对路径 (事件载荷 / 锚点 id; spec: 身份 = root)。
    pub root: String,
    /// 显示名 (project name = root 末段)。
    pub name: String,
    /// 是否折叠 (折叠隐藏 agent 行与 [+ agent], spec)。
    pub collapsed: bool,
    /// 展开时渲染的 agent 行 (collapsed 时为空)。
    pub agents: Vec<AgentRow>,
    /// 展开时渲染的 worktree 行 (hierarchy 第三层; collapsed 时为空)。
    pub worktrees: Vec<WorktreeRow>,
    /// 服务为该节点声明的动作 (右键菜单源)。
    pub actions: Vec<ActionDesc>,
    /// 仓库状态徽标: None = 未观测 (灰)。
    pub badge: Option<RepoState>,
}

/// 一个 worktree 行的渲染数据 (拥有值)。
pub struct WorktreeRow {
    /// worktree 绝对路径 (身份 / 锚点 id; worktree 行用裸路径)。
    pub path: String,
    /// 显示名: 分支名 (detached → 目录末段)。
    pub name: String,
    /// 服务为该节点声明的动作 (右键菜单源, 恒含 delete)。
    pub actions: Vec<ActionDesc>,
    /// 展开时渲染的 agent 行 (worktree 会话按 root 归到本行)。
    pub agents: Vec<AgentRow>,
    /// 仓库状态徽标: None = 未观测 (灰)。
    pub badge: Option<RepoState>,
}

/// 一个 agent 行的渲染数据 (拥有值)。
pub struct AgentRow {
    /// 稳定身份 (服务分配 SessionId; active 比较/选中/关闭用)。
    pub id: SessionId,
    /// 显示名 (如 "foo/pi-1")。
    pub name: String,
    pub status: SessionStatus,
    /// 是否是当前 active (高亮 + 粗体)
    pub is_active: bool,
}

/// 按 root 把会话归成 agent 行 (project 行与 worktree 行共用 —— 会话按其
/// root 落到所属容器行; 裸等值、与创建载荷同源, 不需要 badge_key 式归一)。
fn agent_rows_for(sessions: Option<&SessionView>, root: &std::path::Path) -> Vec<AgentRow> {
    sessions
        .map(|v| {
            v.sessions
                .iter()
                .filter(|s| s.project_root == root)
                .map(|s| AgentRow {
                    id: s.id,
                    name: s.name.clone(),
                    status: s.status,
                    is_active: v.active == Some(s.id),
                })
                .collect::<Vec<_>>()
        })
        .unwrap_or_default()
}

/// 组装一个 project 行 (含其 agent/worktree 行; project 折叠时两者为空)。
fn project_row(p: &ProjectNode, ws: &Workspace, sessions: Option<&SessionView>) -> ProjectRow {
    let desc = &p.desc;
    let collapsed = ws.collapsed_projects.contains(&desc.root);
    let agents = if collapsed {
        Vec::new()
    } else {
        agent_rows_for(sessions, &desc.root)
    };
    let worktrees = if collapsed {
        Vec::new()
    } else {
        p.worktrees
            .iter()
            .map(|w| WorktreeRow {
                path: w.path.to_string_lossy().into_owned(),
                name: w
                    .branch
                    .clone()
                    .unwrap_or_else(|| {
                        w.path
                            .file_name()
                            .map(|s| s.to_string_lossy().into_owned())
                            .unwrap_or_default()
                    }),
                actions: w.actions.to_vec(),
                agents: agent_rows_for(sessions, &w.path),
                badge: None, // 由 `ws_view` 按徽标表回填
            })
            .collect::<Vec<_>>()
    };
    ProjectRow {
        root: desc.root.to_string_lossy().into_owned(),
        name: desc.name.clone(),
        collapsed,
        agents,
        worktrees,
        actions: p.actions.to_vec(),
        badge: None, // 由 `ws_view` 按徽标表回填
    }
}

/// 行内短名: 路径末段 (e.g. "foo" for "/Users/me/code/foo")。
fn node_name(path: &std::path::Path) -> String {
    path.file_name()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_else(|| "/".to_string())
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
    /// 最近一次持久化失败的错误信息 (在 workspace-overview 顶部显示; spec:
    /// Persistence write failure surfacing — 配置写失败红条)。
    pub save_error: Option<String>,
    /// 打开编排状态机 (task 2.8, D23) —— 取代 `begin_open` 的两个轮询
    /// 循环; 主泵每拍 `advance` 推一格, 无第三驱动者。
    pub load: LoadState,

    // ---- 以下为原 `SolutionVM` 五件套 (change merge-workspace-domain 3.1:
    // solution 域并入 workspace 域 —— 字段名逐字保留, 机械搬家零改名) ----
    /// 项目树镜像（`tree_changed` 快照 + 操作回执自带快照；视图/交树渲染源）。
    pub tree_view: Option<TreeSnapshot>,
    /// 测试注入覆盖 (change merge-workspace-domain 3.3 自 `ServiceLayer`
    /// 单源化搬入 — join 住本域, 抗踩保护必须同处): 无头测试不经真实
    /// load 时的视图数据源; **服务首推空快照不得踩掉注入值**。
    /// 生产永不写入 (恒 `None`), [`Self::ws_view`] 优先读它。
    pub tree_view_override: Option<TreeSnapshot>,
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
    /// **agent 会话投影镜像**（change merge-workspace-domain 3.3, T2 甲
    /// 双订阅）：WorkspaceVM 与 SessionsVM **各自**订阅 AgentService 的
    /// `sessions_changed` —— 不经 SessionsVM 拉数据（P1 禁长链）。本副本
    /// 只服务本域的 join（树 × 会话 → 行）与删 worktree 会话门；
    /// 控制回执（KIND_CONTROL_REPLY）不进本域。
    pub sessions_view: Option<SessionView>,
    /// **delete-worktree 门的比较键**（change merge-workspace-domain 3.2,
    /// 方案 1）：跨源路径必须 canonicalize 才能正确比较（macOS 上
    /// `/var` vs `/private/var` 同目录不同串），而 canon 读 symlink = IO —
    /// VM 禁 IO（D27 + spec *external facts enter as parameters*）。
    /// 故 canon 在 **ingestion 边界**（`ServiceLayer::dispatch`，shell 侧）
    /// 算好，以参数形式落地本域；本域只存结果、只做纯比较。
    ///
    /// 与 raw 字段（`tree_view` / `sessions_view`）**并存**：raw 供渲染/
    /// 行 id（改 canon 会让 `project-name-{root}` 锚点失配），本键供门。
    ///
    /// (project 名, [canon worktree 路径], canon project root)
    pub gate_projects: Vec<(String, Vec<PathBuf>, PathBuf)>,
    /// (会话名, canon project_root)
    pub gate_sessions: Vec<(String, PathBuf)>,
    /// **总线发送口**（change merge-workspace-domain 3.4, B2 直调）：
    /// `ServiceManager::router()` 的 Arc 共享句柄 —— VM 作为总线节点
    /// 自己发信，不经 ServiceLayer 转手。`Router::send` 每次**route 解析**
    /// 到当前实例，与旧 `manager.tell` 语义逐位相同（不像缓存 `ActorRef`
    /// 会在实例重建后变陈）。装配期注入；`Default` 构造下为 `None`（清场
    /// no-op）。
    pub router: Option<Arc<Router>>,
    /// 发信人地址 —— 取 GUI 参与者（`listener`）的地址，保证回执路径与
    /// 旧实现一致（回执仍落 GUI 信箱、经泵分发）。
    pub addr: Option<Address>,
}

impl WorkspaceVM {
    /// 起一次打开尝试: 代号自增并返回（task 2.6 —— 计数器归 VM）。
    pub fn begin_attempt(&mut self) -> LoadEpoch {
        self.load_epoch += 1;
        self.load_epoch
    }

    /// delete-worktree 会话前置门（change merge-workspace-domain 3.2,
    /// 方案 1）：返回 `Some(原因)` = 应拦下（属主 project 或 worktree 根下
    /// 有**任何状态**、含 Exited 的会话 —— 删前清场），`None` = 放行。
    ///
    /// **纯路径比较、零 IO** —— 三路比较键已在 ingestion 边界
    /// （`ServiceLayer::dispatch` / 测试注入缝）canonicalize 落地：跨源路径
    /// 必须 canon 才可比（macOS `/var` vs `/private/var` 同目录不同串），
    /// 而 canon 读 symlink = IO，VM 禁 IO（D27 + spec *external facts
    /// enter as parameters*）。D26 口径：**事件边界先规范后入参** ——
    /// `wt_canon` 由 shell 规范化后作参数传入，本方法只比不取。
    pub fn worktree_delete_blocked(&self, wt_canon: &Path) -> Option<String> {
        crate::domains::solution::worktree_gate(
            wt_canon,
            &self.gate_projects,
            &self.gate_sessions,
        )
        .map(|(owner, busy)| format!("{owner} 下有 agent 会话 ({busy})"))
    }

    /// 切换清场：关停本域投影内全部会话（change merge-workspace-domain
    /// 3.4, B2 **直调 agent-service**）。
    ///
    /// **只读 + 发信，零状态写入** —— 判决读 [`Self::sessions_view`]（3.3
    /// 双订阅后本域自持的那份，不跨 VM 拉取），close 经 `router` 直发：
    /// route 解析到当前 agent 实例，与旧 `ServiceLayer::close_all_sessions`
    /// 的 `manager.tell` 语义逐位相同。**不碰任何字段** —— 投影由服务回推
    /// `sessions_changed` 自然更新（shell 若直接改 VM 字段就成 GUI 操作了，
    /// 违 "写必须 tell 到 VM 自己的执行流"）。
    ///
    /// fire-and-forget（D6 静默）：不入 pending 台账、失败不红条 —— spec
    /// `confirmation … discarded`。`router`/`addr` 缺位（`Default` 构造、
    /// 未 bootstrap）→ no-op。
    pub fn clear_all_sessions(&self) {
        let Some(router) = self.router.as_ref() else {
            return;
        };
        let Some(addr) = self.addr.as_ref() else {
            return;
        };
        let Some(view) = self.sessions_view.as_ref() else {
            return;
        };
        for s in view.sessions.iter() {
            let _ = router.send(Envelope::new(
                Route::Service("agent".into()),
                addr.clone(),
                KIND_CLOSE,
                Payload::new(CloseReq(s.id)),
            ));
        }
    }

    /// 左槽树快照 (change merge-workspace-domain 3.3): **树 × 会话 ×
    /// 折叠态 × 徽标** 的 join 在本域完成 —— view 只读本快照, 不再自己
    /// 拼 (P1: view 不拉数据; 也消除 view 层的 join 逻辑)。
    ///
    /// 层级来自 `TreeSnapshot::hierarchy` (change solution-overview D1):
    /// solution 行 → 其 project 行 → agent 行。
    ///
    /// None = 未打开工作区 → 无行。
    pub fn ws_view(&self) -> Option<WsView> {
        let ws = self.workspace.as_ref()?;
        let sessions = self.sessions_view.as_ref();
        // 抗踩: 注入覆盖优先 (生产恒 None → 恒走真实镜像)。
        let tree = self.tree_view_override.as_ref().or(self.tree_view.as_ref());
        let solutions = tree
            .map(|t| {
                t.hierarchy
                    .iter()
                    .map(|node| {
                        let id = solution_node_id(node.item.path());
                        let collapsed = ws.collapsed_solutions.contains(&id);
                        // 折叠时 project 行也不入树 (与 project 折叠隐藏 agent 同构)
                        let projects = if collapsed {
                            Vec::new()
                        } else {
                            node.projects
                                .iter()
                                .map(|p| {
                                    let mut row = project_row(p, ws, sessions);
                                    // 行徽标回填: 读本域观测表, 快照刷新不丢
                                    row.badge = self.repo_status.get(&badge_key(&row.root)).copied();
                                    for wt in &mut row.worktrees {
                                        wt.badge = self.repo_status.get(&badge_key(&wt.path)).copied();
                                    }
                                    row
                                })
                                .collect::<Vec<_>>()
                        };
                        SolutionRow {
                            id,
                            label: format!("{} · {}", node_name(node.item.path()), node.item.type_name()),
                            tooltip: node.item.path().to_string_lossy().into_owned(),
                            collapsed,
                            actions: node.actions.to_vec(),
                            projects,
                        }
                    })
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default();
        // 空态条件 = 零 solution (project-model delta)
        let show_add_solution = solutions.is_empty();
        Some(WsView {
            solutions,
            show_add_solution,
        })
    }

    /// 本域入站分发（task 1.3；原 `SolutionVM::on_event` 随 3.1 平移）：
    /// 树镜像 / 操作回执（含打开链路回执队列与表单自关成功队列）/
    /// git 完成事件（行徽标 + notice）。
    pub fn on_event(&mut self, env: &Envelope, notices: &mut Vec<(Option<String>, String)>) {
        match env.kind {
            // 双订阅臂 (T2 甲): agent 投影镜像 —— 与 SessionsVM 各自收同一件,
            // 不经对方拉取 (P1)。控制回执不进本域。
            KIND_SESSIONS_CHANGED => {
                if let Ok(changed) = env.downcast::<SessionsChanged>() {
                    self.sessions_view = Some(changed.0.clone());
                }
            }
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
                Err(workspace_service::contract::OpError::Persist(format!(
                    "solution 服务请求失败: {msg}"
                ))),
            ));
            return crate::RouteErr::Claimed(None);
        }
        crate::RouteErr::Unclaimed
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

/// 打开编排状态机 (task 2.8, design D23 —— 业务归 WorkspaceVM; 历史上
/// 曾辨析"**不是** solution 域", 3.1 起两域已合并, 该辨析仅存档:
/// transport 走 workspace-service, 但"打开工作区走到哪一步"与
/// epoch/open_failure 同拍翻转, VM 边界不等于服务边界)。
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
mod ledger_tests {
    //! task 4.2 断言下移: 台账四臂 (load 队列 / 成功自关 /
    //! change merge-workspace-domain 3.1 自 solution.rs 随实现迁入:
    //! 失败按 id 路由 / git 徽标+文案) 的 VM 级权威钉。

    use super::*;
    use service_manager::{Address, InstanceId, Payload, Route, ServiceName};
    use workspace_service::contract::{OpError, RepoStatus, KIND_OP_REPLY};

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
        let mut vm = WorkspaceVM::default();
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
        let mut vm = WorkspaceVM::default();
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
        let mut vm = WorkspaceVM::default();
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
        let mut vm = WorkspaceVM::default();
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
        let mut vm = WorkspaceVM::default();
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

#[cfg(test)]
mod double_sub_tests {
    //! change merge-workspace-domain 3.3 / T2 甲 双订阅断言 (tasks 3.5 的
    //! "双订阅断言在位"): 同一 `sessions_changed` envelope 喂两个 VM,
    //! **各自持自己的副本** —— 不经对方拉取 (P1 禁长链)。

    use super::*;
    use agent_service::contract::{SessionId, SessionInfo, SessionStatus};
    use service_manager::{Address, InstanceId, Payload, Route, ServiceName};

    fn sessions_changed_env(view: SessionView) -> Envelope {
        Envelope::new(
            Route::Service(ServiceName::from("gui")),
            Address::instance(InstanceId(9)),
            KIND_SESSIONS_CHANGED,
            Payload::new(SessionsChanged(view)),
        )
    }

    fn mk_view(root: &str) -> SessionView {
        SessionView {
            sessions: std::sync::Arc::from(vec![SessionInfo {
                id: SessionId(7),
                name: "pi-1".into(),
                project_root: PathBuf::from(root),
                status: SessionStatus::Running,
            }]),
            active: None,
        }
    }

    /// 同一件喂两域 → 两份独立副本; 一份被清后另一份不受影响 (非共享引用)。
    #[test]
    fn one_projection_lands_in_both_vms_independently() {
        let env = sessions_changed_env(mk_view("/ws"));
        let mut ws = WorkspaceVM::default();
        let mut ses = crate::domains::sessions::SessionsVM::default();
        let mut n = Vec::new();

        ws.on_event(&env, &mut n);
        ses.on_event(&env, &mut n);

        let ws_root = ws
            .sessions_view
            .as_ref()
            .map(|v| v.sessions[0].project_root.clone())
            .expect("workspace 域收到投影");
        let ses_cnt = ses.sessions_view.as_ref().map(|v| v.sessions.len()).expect("sessions 域收到投影");
        assert_eq!(ws_root, PathBuf::from("/ws"), "workspace 副本独立在手");
        assert_eq!(ses_cnt, 1, "sessions 副本独立在手");

        // 清掉 workspace 侧 → sessions 侧不受影响 (各持一份, 非共享)
        ws.sessions_view = None;
        assert_eq!(
            ses.sessions_view.as_ref().map(|v| v.sessions.len()),
            Some(1),
            "两副本互不影响 (P1: 各自订阅, 非经对方拉取)"
        );
        assert!(n.is_empty(), "投影落地零 notice");
    }

    /// 控制回执不进 workspace 域 (双订阅只收投影, 控制台账归 sessions)。
    #[test]
    fn control_reply_does_not_enter_workspace_domain() {
        use agent_service::contract::{KIND_CONTROL_REPLY, SelectOk};
        let env = Envelope::new(
            Route::Service(ServiceName::from("gui")),
            Address::instance(InstanceId(9)),
            KIND_CONTROL_REPLY,
            Payload::new(SelectOk),
        );
        let mut ws = WorkspaceVM::default();
        let mut n = Vec::new();
        ws.on_event(&env, &mut n);
        assert!(ws.sessions_view.is_none(), "控制回执不落投影");
        assert!(n.is_empty(), "非本域件零 notice");
    }
}

#[cfg(test)]
mod join_tests {
    // change merge-workspace-domain 3.3: 自 `workspace_overview` 随 join
    // 迁入 (断言零改写; 仅 setup 路径适配)。
    use super::{Workspace, project_row};
    use agent_service::contract::{SessionId, SessionInfo, SessionStatus, SessionView};
    use workspace_service::contract::{ProjectDesc, ProjectNode, WorktreeNode};

    fn mk_session(id: u64, name: &str, root: &std::path::Path) -> SessionInfo {
        SessionInfo {
            id: SessionId(id),
            name: name.into(),
            project_root: root.to_path_buf(),
            status: SessionStatus::Running,
        }
    }

    /// change agent-worktree-sessions 1.2 (spec 场景: Worktree session
    /// renders under its worktree row): 会话按 root 分行 —— wt 会话落
    /// wt 行, project 会话留 project 行, 互不串行。
    #[test]
    fn worktree_sessions_group_under_their_worktree_row() {
        let proj = std::path::Path::new("/ws/foo");
        let wt = std::path::Path::new("/ws/.balabala.worktrees/feat");
        let ws = Workspace::new(std::path::PathBuf::from("/ws"));
        let p = ProjectNode {
            desc: ProjectDesc {
                name: "foo".into(),
                root: proj.to_path_buf(),
                is_git: true,
            },
            worktrees: std::sync::Arc::from(vec![WorktreeNode {
                path: wt.to_path_buf(),
                branch: Some("feat".into()),
                actions: workspace_service::contract::worktree_actions(),
            }]),
            actions: workspace_service::contract::project_actions(&[]),
        };
        let sessions = Some(&SessionView {
            sessions: std::sync::Arc::from(vec![
                mk_session(1, "foo/pi-1", proj),
                mk_session(2, "feat/pi-1", wt),
            ]),
            active: None,
        });

        let row = project_row(&p, &ws, sessions);
        assert_eq!(row.agents.len(), 1, "project 行只收 project 根会话");
        assert_eq!(row.agents[0].name, "foo/pi-1");
        assert_eq!(row.worktrees.len(), 1);
        let wtr = &row.worktrees[0];
        assert_eq!(wtr.agents.len(), 1, "wt 行只收 wt 根会话 (不串行)");
        assert_eq!(wtr.agents[0].name, "feat/pi-1");
        assert_eq!(wtr.agents[0].id, SessionId(2));

        // project 折叠 → 两层会话行都不入树 (既有折叠语义覆盖 wt 层)
        let mut ws_collapsed = Workspace::new(std::path::PathBuf::from("/ws"));
        ws_collapsed.collapsed_projects.insert(proj.to_path_buf());
        let row = project_row(&p, &ws_collapsed, sessions);
        assert!(row.agents.is_empty() && row.worktrees.is_empty());
    }
}

#[cfg(test)]
mod gate_method_tests {
    //! change merge-workspace-domain 3.2 方案 1: 门方法读**比较键字段**,
    //! 不读 raw —— raw 供渲染/行 id, 键供门; 两者并存是本方案的核心不变量。
    //! (判决本体 `worktree_gate` 的三面覆盖见 `solution::gate_tests`。)

    use super::*;
    use agent_service::contract::{SessionInfo, SessionStatus};

    /// 键在手 → 拦并点名; 即便 raw 树缺席、raw 投影与 incoming 不匹配。
    #[test]
    fn gate_reads_comparison_keys_not_raw_fields() {
        // raw 树缺席 (None) —— 若门读 raw, 必然放行。
        // raw 投影的 root 与 incoming 不同 —— 若门读 raw, 也放行。
        let mut vm = WorkspaceVM {
            sessions_view: Some(SessionView {
                sessions: std::sync::Arc::from(vec![SessionInfo {
                    id: SessionId(1),
                    name: "other".into(),
                    project_root: PathBuf::from("/other/proj"),
                    status: SessionStatus::Running,
                }]),
                active: None,
            }),
            gate_projects: vec![(
                "proj".into(),
                vec![PathBuf::from("/k/wt")],
                PathBuf::from("/k/proj"),
            )],
            gate_sessions: vec![("pi-1".into(), PathBuf::from("/k/proj"))],
            ..WorkspaceVM::default()
        };

        assert_eq!(
            vm.worktree_delete_blocked(Path::new("/k/wt")).as_deref(),
            Some("proj 下有 agent 会话 (pi-1)"),
            "门读比较键, 不读 raw 字段"
        );

        // 键清空 → 放行 (与旧 `tree_view()?` / `sessions_view()?` 早退语义等价)
        vm.gate_projects.clear();
        vm.gate_sessions.clear();
        assert_eq!(
            vm.worktree_delete_blocked(Path::new("/k/wt")),
            None,
            "无键 = 无属主 = 放行"
        );
    }
}
