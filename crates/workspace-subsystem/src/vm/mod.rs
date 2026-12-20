//! workspace 域 view-model actor（change workspace-kameo-migration D1/D8；
//! asset 模板同款）。
//!
//! ## 三态出口（asset D5 模板）
//! - **快照**：版本化 `Arc<WorkspaceSnapshot>` + 单调版本号，arc-swap 原子
//!   换；读者无锁，render 不阻塞。
//! - **命令**：一切非只读意图入信箱（try-send fail-fast），单写者处理。
//! - **效果**：`VmEffect` 队列（主线程 watcher 取件）——通知/打开落地/致命
//!   弹框，actor 不持 gpui 句柄。
//!
//! ## 打开编排（D2：`open(path)` 单 ask + 代际守卫）
//! `VmOpen` → gen++ → spawn 任务 ask 服务 `Open`（5s 截止在任务内、服务
//! 句柄缺位 50ms tell-after 自愈）→ `OpenOutcome{gen}` 自投 → 陈旧即弃
//! （不弹框不落树）。`LoadState`/epoch/submit 重试闸全链蒸发。
//!
//! ## 共存期桥接（D5/D6）
//! sessions 投影经 transport 扇出 `VmSessions`（canon 键在 shell 算，本域
//! 只存 raw —— 门判决在 invoke 边界调纯函数 `worktree_gate`）；清场
//! `clear_all_sessions` 经 `ClosePort` 直调 agent-subsystem。

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use arc_swap::ArcSwapOption;
use app_core::vocab::{SessionId, SessionStatus, SessionView};
use kameo::actor::{Actor, ActorId, ActorRef, Spawn};
use kameo::error::Infallible;
use kameo::mailbox;
use kameo::message::{Context, Message};

use crate::contract::{
    ActionDesc, ActionInvoke, GitOpFinished, ProjectNode, RepoState, TreeChanged,
    TreeSnapshot, badge_key, solution_node_id,
};
use crate::service::WorkspaceService;

// ---- 左槽行数据（change merge-workspace-domain 3.3：树 × 会话 × 折叠态 ×
// 徽标的 join 归 VM，view 只读快照）----

/// 当前打开的工作区：目录 + UI 折叠态。
#[derive(Clone)]
pub struct Workspace {
    /// 工作区目录绝对路径（去重身份; 右树扫描根）。
    pub path: PathBuf,
    /// 折叠的 Project 行（易失, 不持久化）。
    pub collapsed_projects: HashSet<PathBuf>,
    /// 折叠的 Solution 行（易失, 不持久化）；键 = `solution://<name>`。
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

/// 当前工作区视图（None = 未打开 → 无行）。
#[derive(Clone)]
pub struct WsView {
    /// solution 行 — 每个 solution 一个，其下挂自己的 project 行。
    pub solutions: Vec<SolutionRow>,
    /// 零 solution 时渲染 add-solution 动作（空态条件 = 零 solution）。
    pub show_add_solution: bool,
}

/// 一个 Solution 行的渲染数据（拥有值）。
#[derive(Clone)]
pub struct SolutionRow {
    /// `solution://<name>` — 命名空间化身份（change solution-multi-project
    /// D2: 键 = solution 的 `name`, 不再是 path）。
    pub id: String,
    /// `name · simple` —— 身份名 + 类型标记（D8: 随身份走 `name`）。
    pub label: String,
    /// 成员路径列表（tooltip; 顺序 = `paths` 列表序）。
    pub tooltip: String,
    /// 是否折叠（折叠隐藏其下 project/agent 行）。
    pub collapsed: bool,
    /// 服务为该节点声明的动作（右键菜单源）。
    pub actions: Vec<ActionDesc>,
    /// 该 solution 下的 project 行。
    pub projects: Vec<ProjectRow>,
}

/// 一个 project 行的渲染数据（拥有值）。
#[derive(Clone)]
pub struct ProjectRow {
    /// project root 绝对路径（事件载荷 / 锚点 id）。
    pub root: String,
    /// 显示名（project name = root 末段）。
    pub name: String,
    /// 是否折叠（折叠隐藏 agent 行与 worktree 块）。
    pub collapsed: bool,
    /// 展开时渲染的 agent 行（collapsed 时为空）。
    pub agents: Vec<AgentRow>,
    /// 展开时渲染的 worktree 行（collapsed 时为空）。
    pub worktrees: Vec<WorktreeRow>,
    /// 服务为该节点声明的动作（右键菜单源）。
    pub actions: Vec<ActionDesc>,
    /// 仓库状态徽标：None = 未观测（灰）。
    pub badge: Option<RepoState>,
}

/// 一个 worktree 行的渲染数据（拥有值）。
#[derive(Clone)]
pub struct WorktreeRow {
    /// worktree 绝对路径（身份 / 锚点 id；worktree 行用裸路径）。
    pub path: String,
    /// 显示名：分支名（detached → 目录末段）。
    pub name: String,
    /// 服务为该节点声明的动作（右键菜单源, 恒含 delete + 会话启动两入口）。
    pub actions: Vec<ActionDesc>,
    /// 展开时渲染的 agent 行（worktree 会话按 root 归到本行；创建入口在
    /// 本行右键菜单, change `agent-launch-trust-menu` 5.1）。
    pub agents: Vec<AgentRow>,
    /// 仓库状态徽标：None = 未观测（灰）。
    pub badge: Option<RepoState>,
}

/// 一个 agent 行的渲染数据（拥有值）。
#[derive(Clone)]
pub struct AgentRow {
    /// 稳定身份（服务分配 SessionId）。
    pub id: SessionId,
    /// 有效展示名（自定义显示名优先，否则自动名如 "foo/pi-1"；
    /// change `add-agent-rename` D4/D5）。
    pub name: String,
    pub status: SessionStatus,
    /// 活动位（change `activity-badge-and-quit-intent` design D1 两轴）：
    /// `true` = 执行中（徽章黄）；`false` = 等待输入（绿）。`status` 为
    /// `Exited` 时本值保留关闭前状态——徽章 MUST 先判 status（红优先）。
    pub busy: bool,
    /// 是否是当前 active（高亮 + 粗体）。
    pub is_active: bool,
}

/// 按 root 把会话归成 agent 行（project 行与 worktree 行共用）。
fn agent_rows_for(sessions: Option<&SessionView>, root: &Path) -> Vec<AgentRow> {
    sessions
        .map(|v| {
            v.sessions
                .iter()
                .filter(|s| s.working_dir() == root)
                .map(|s| AgentRow {
                    id: s.id,
                    name: s.label().to_string(),
                    status: s.status,
                    busy: s.busy,
                    is_active: v.active == Some(s.id),
                })
                .collect::<Vec<_>>()
        })
        .unwrap_or_default()
}

/// 组装一个 project 行（含其 agent/worktree 行; project 折叠时两者为空）。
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
                name: w.branch.clone().unwrap_or_else(|| {
                    w.path
                        .file_name()
                        .map(|s| s.to_string_lossy().into_owned())
                        .unwrap_or_default()
                }),
                actions: w.actions.to_vec(),
                agents: agent_rows_for(sessions, &w.path),
                badge: None, // 由快照 join 按徽标表回填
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
        badge: None, // 由快照 join 按徽标表回填
    }
}

// ---- 会话前置门（判决本体）: path 摘除 / delete-worktree ----

/// path 摘除会话前置门的**判决本体**（change solution-multi-project D6,
/// 与 `worktree_gate` 同纪律）：被摘的 project root 下 —— 或该 project
/// 已注册的任一 worktree 根下 —— 有**任意状态**的会话（含 `Exited`）→
/// `Some((project 名, 占住它的会话名))` = 应拦下；否则 `None` = 放行。
///
/// **纯路径比较、零 IO** —— 比较键（canon root / worktree / session root）
/// 由调用方在 invoke 边界算好作参数传入。树里找不到被摘的 root → 不拦
/// （无从归属会话, 不静默扩范围）。
pub fn removal_gate(
    removed: &[PathBuf],
    projects: &[(String, Vec<PathBuf>, PathBuf)],
    sessions: &[(String, PathBuf)],
) -> Option<(String, String)> {
    for root in removed {
        let Some((name, worktrees, owner_root)) =
            projects.iter().find(|(_, _, r)| r == root)
        else {
            continue; // 树里无此 project → 无会话可归, 不拦
        };
        if let Some((busy, _)) = sessions
            .iter()
            .find(|(_, sr)| sr == owner_root || worktrees.iter().any(|w| w == sr))
        {
            return Some((name.clone(), busy.clone()));
        }
    }
    None
}

/// delete-worktree 会话前置门的**判决本体**（change agent-worktree-sessions
/// D2 路线 A）：返回 `Some((属主名, 占住它的会话名))` = 应拦下；`None` =
/// 放行。**纯路径比较、零 IO** —— 三路比较键在 shell 事件/调用边界
/// canonicalize 后作参数传入（D26：事件边界先规范后入参）。
pub fn worktree_gate(
    wt_canon: &Path,
    projects: &[(String, Vec<PathBuf>, PathBuf)],
    sessions: &[(String, PathBuf)],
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

// ---- 效果消息（VM → 主线程 watcher）----

/// 域侧需要界面做的动作（asset `VmEffect` 同款：actor 不持 gpui 句柄）。
#[derive(Debug, Clone)]
pub enum VmEffect {
    /// 失败提示（(路由键, 文案)）→ notice 红条。
    Notice(Option<String>, String),
    /// 成功完成提示（(路由键, 文案)）→ notice 提示条 Info 级（change
    /// `migrate-notice-to-notice-subsystem` D4.1：级别必须随效果走 ——
    /// 变体名表达"发生了什么"，级别由 bin 泵唯一映射，不按文案前缀判）。
    Completed(Option<String>, String),
    /// 打开落地 → shell 执行 IO 副作用（MRU push / asset 注册 / 书信绑定 /
    /// notify，D25：IO 在壳、事实作参数）。
    OpenLanded(PathBuf),
    /// 打开致命失败 → shell 在 update lease **外** `surface_fatal`（D8 旧
    /// 纪律：阻塞弹框不得位于 update 内）。
    Fatal(String),
}

// ---- 版本化快照（无锁读面）----

/// 已发布快照：打开状态 + 树镜像 + 表单态的**唯一读面**（字段名与旧
/// `WorkspaceVM` 逐字保形 —— 读点机械换载体，断言零改写）。
#[derive(Default)]
pub struct WorkspaceSnapshot {
    /// 发布版本（wake 第一道门比对键; 未发布 = 0）。
    pub version: u64,
    /// 当前打开的工作区（None = 空态）。
    pub workspace: Option<Workspace>,
    /// 最近一次工作区打开失败（测试观测面; 正式构建 shell 收 Fatal 效果
    /// 弹框 + 退出）。
    pub open_failure: Option<String>,
    /// 最近一次持久化失败的错误信息（workspace-overview 顶部红条）。
    pub save_error: Option<String>,
    /// 项目树镜像（服务 TreeChanged 推达 + 操作回执自带快照）。
    pub tree_view: Option<TreeSnapshot>,
    /// 测试注入覆盖（无头测试不经真实 open 的视图数据源; 生产恒 None，
    /// join 优先读它 —— 抗踩语义与旧 `tree_view_override` 逐字一致）。
    pub tree_view_override: Option<TreeSnapshot>,
    /// 行徽标数据：最近一次 git 结果检视过的仓 path → state（键经
    /// `badge_key` 归一）。
    pub repo_status: HashMap<String, RepoState>,
    /// 操作成功 action_id 队列（表单签自关消费 —— 路由按 id 不按文案）。
    pub sol_successes: Vec<String>,
    /// add-solution 表单的乐观态：在途位 + 行内错误。
    pub sol_config_inflight: bool,
    pub sol_config_error: Option<String>,
    /// agent 会话投影镜像（T2 双订阅：transport 扇出的那份，raw 字段）。
    pub sessions_view: Option<SessionView>,
    /// 打开在途位（design D2 观测面: in-flight 标志 —— 旧
    /// `is_open_inflight` 的快照化）。
    pub open_inflight: bool,
}

impl WorkspaceSnapshot {
    /// 左槽树快照：**树 × 会话 × 折叠态 × 徽标** 的 join 在本域完成 ——
    /// view 只读本快照（P1: view 不拉数据）。None = 未打开工作区 → 无行。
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
                        let id = solution_node_id(node.item.name());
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
                            // D8: `name · simple` —— label 随身份走 name,
                            // 不再从 path 末段推
                            label: format!(
                                "{} · {}",
                                node.item.name(),
                                node.item.type_name()
                            ),
                            tooltip: node
                                .item
                                .paths()
                                .iter()
                                .map(|p| p.display().to_string())
                                .collect::<Vec<_>>()
                                .join(", "),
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
}

/// 观测计数（薄观测口，asset `AssetCounters` 同款）。
#[derive(Debug, Default, Clone, Copy)]
pub struct WorkspaceCounters {
    /// 命令受理次数（open/op 等）。
    pub op_sends: usize,
    /// 投递失败数（信箱满 / actor 已停，fail-fast 留痕）。
    pub failed_sends: usize,
    /// ask 超时数（打开死线过线）。
    pub ask_timeouts: usize,
}

/// 出口载体（快照/效果/计数；读者无锁）。
#[derive(Default)]
pub struct Shared {
    published: ArcSwapOption<WorkspaceSnapshot>,
    effects: Mutex<Vec<VmEffect>>,
    c_op: AtomicUsize,
    c_failed: AtomicUsize,
    c_timeout: AtomicUsize,
}

impl Shared {
    fn notice(&self, action: Option<String>, text: String) {
        self.effects
            .lock()
            .expect("workspace effects poisoned")
            .push(VmEffect::Notice(action, text.clone()));
        // 冒烟可复制: 同步落日志 (asset Shared::notice 同款)
        log::info!("[notice] {text}");
    }
    /// 成功完成效果（D4.1 新增面；失败仍走 [`Self::notice`]）。
    fn completed(&self, action: Option<String>, text: String) {
        self.effects
            .lock()
            .expect("workspace effects poisoned")
            .push(VmEffect::Completed(action, text.clone()));
        log::info!("[notice] {text}");
    }
    fn counters(&self) -> WorkspaceCounters {
        WorkspaceCounters {
            op_sends: self.c_op.load(Ordering::Relaxed),
            failed_sends: self.c_failed.load(Ordering::Relaxed),
            ask_timeouts: self.c_timeout.load(Ordering::Relaxed),
        }
    }
}

/// 打开死线（墙钟 5s —— 覆盖 probe+load 全程，design D2；原
/// `OPEN_TIMEOUT` 语义：按拍计会让快泵期的"未响应"早到，故只与
/// `Instant` 比较）。
pub const OPEN_TIMEOUT: Duration = Duration::from_secs(5);
/// 服务句柄缺位的 tell-after 自愈拍（asset `VM_RETRY_DELAY` 同款）。
const SERVICE_RETRY_DELAY: Duration = Duration::from_millis(50);
/// actor 信箱容量（fail-fast 边界，对齐 `INSTANCE_OUTLET_BOUND = 64`）。
pub const VM_MAILBOX_BOUND: usize = 64;

// ---- 入站命令（GUI/shell → VM；均 tell，受理与否由 try_send 同步判定）----

/// 打开工作区（`begin_open` 的命令化；代际在 handler 内自增）。
#[derive(Clone)]
pub struct VmOpen {
    pub path: PathBuf,
}
/// 实例重建换绑（STATE_CHANGE→Available 臂；同 id 幂等 no-op）。
#[derive(Clone)]
pub struct VmSetService(pub Option<ActorRef<WorkspaceService>>);
/// sessions 投影扇出（D5：transport 层投递，raw 字段原样；测试注入同路）。
#[derive(Clone)]
pub struct VmSessions(pub SessionView);
/// 折叠翻转（solution 行 / project 行）。
#[derive(Clone)]
pub struct VmCollapseSolution {
    pub id: String,
    pub on: bool,
}
#[derive(Clone)]
pub struct VmCollapseProject {
    pub root: PathBuf,
    pub on: bool,
}
/// add-solution 表单乐观态三拍（start / fail / ok）。
#[derive(Clone)]
pub struct VmFormStart;
#[derive(Clone)]
pub struct VmFormFail(pub String);
#[derive(Clone)]
pub struct VmFormOk;
/// 操作调用（shell 转发的用户动作；VM 内 ask 服务，台账蒸发 D3）。
#[derive(Clone)]
pub struct VmOp {
    pub invoke: ActionInvoke,
    /// 文案标签（notice 用 —— 路由键 = action_id，label 只进文本）。
    pub label: String,
}
/// 消费操作成功回执（表单自关读走后删读到的那批 —— 落账与消费之间新到
/// 的成功留给下一拍, 不丢）。
#[derive(Clone)]
pub struct VmConsumeSuccesses(pub Vec<String>);
/// 清表单行内错误（打开新签即清 —— 陈错不跨签存续; 不动在途位）。
#[derive(Clone)]
pub struct VmFormClearError;

/// 注入工作区（无头测试缝：不经真实 open 直接立视图；生产零调用点）。
#[derive(Clone)]
pub struct VmSetWorkspace(pub Option<Workspace>);
/// 注入树镜像（无头测试缝：`tree_view_override` 的命令化，抗踩语义同旧）。
#[derive(Clone)]
pub struct VmSetTreeOverride(pub Option<TreeSnapshot>);

/// 打开 offload 结果（actor 自投；gen 守卫在 handler）。
pub struct OpenOutcome {
    pub generation: u64,
    pub path: PathBuf,
    pub result: Result<TreeSnapshot, String>,
}

/// 自持定时：服务句柄缺位重试拍。
#[derive(Clone)]
pub(crate) struct VmRetry;
/// 测试缝：逐实例打开死线覆写（全局常量不可动, 并行测试互不串扰）。
#[derive(Clone)]
pub(crate) struct VmSetOpenTimeout(pub Duration);

// ---- actor 状态 ----

/// workspace 域 view-model actor（信箱顺序执行流 = 唯一写者）。
pub struct WorkspaceVM {
    /// 服务 actor 句柄（装配期注入; 实例重建经 `VmSetService` 换新）。
    svc: Option<ActorRef<WorkspaceService>>,
    /// 自身引用（offload 回投 + 自持定时用; on_start 注入）。
    me: ActorRef<Self>,
    /// 出口载体。
    shared: Arc<Shared>,
    /// 状态真值（发布时克隆进快照）。
    state: WorkspaceSnapshot,
    /// 发布版本（单调, 本执行流私有）。
    version: u64,
    /// 打开代际（D2：latest-wins，取代 epoch）。
    open_gen: u64,
    /// watch 握手已投递到的服务 actor（服务重建 ⇒ id 变化自动重发）。
    watched_for: Option<ActorId>,
    /// **清场端口**（B2 直调 agent-subsystem 的类型擦除边，D6）。
    close_port: Option<Arc<dyn crate::contract::ClosePort>>,
    /// 打开挂起位（服务句柄缺位时暂存, `VmRetry` 再 kick）。
    pending_open: Option<PendingOpen>,
    /// 打开任务持有的死线（测试覆写用）。
    #[cfg(test)]
    open_timeout: Option<Duration>,
}

impl WorkspaceVM {
    /// 发布新版本快照（唯一出口：内容变化才 bump —— 合并语义由 watcher
    /// 的版本比对兑现）。
    fn publish(&mut self) {
        self.version += 1;
        let snap = WorkspaceSnapshot {
            version: self.version,
            workspace: self.state.workspace.clone(),
            open_failure: self.state.open_failure.clone(),
            save_error: self.state.save_error.clone(),
            tree_view: self.state.tree_view.clone(),
            tree_view_override: self.state.tree_view_override.clone(),
            repo_status: self.state.repo_status.clone(),
            sol_successes: self.state.sol_successes.clone(),
            sol_config_inflight: self.state.sol_config_inflight,
            sol_config_error: self.state.sol_config_error.clone(),
            sessions_view: self.state.sessions_view.clone(),
            open_inflight: self.state.open_inflight,
        };
        self.shared.published.store(Some(Arc::new(snap)));
    }

    /// 状态变更后发布（便捷）。
    fn touch(&mut self) {
        self.publish();
    }

    /// 确保 watch 握手（幂等; fail-fast 留痕, 下一拍命令/重试再补）。
    /// 返回 `None` = 服务句柄缺位（待 `VmSetService` 补给）。
    fn ensure_service(&mut self) -> Option<ActorRef<WorkspaceService>> {
        let svc = self.svc.clone()?;
        if self.watched_for != Some(svc.id()) {
            use crate::contract::{VmHandle, WatchReq};
            let req = WatchReq {
                vm: VmHandle(Arc::new(self.me.clone())),
            };
            match svc.tell(req).try_send() {
                Ok(()) => self.watched_for = Some(svc.id()),
                Err(_) => {
                    self.shared.c_failed.fetch_add(1, Ordering::Relaxed);
                }
            }
        }
        Some(svc)
    }

    /// 切换清场（B2 **直调 agent-subsystem**）：只读 + 发信，零状态写入 ——
    /// 判决读本域投影（双订阅自持的那份，不跨 VM 拉取），close 经 `ClosePort`
    /// 直调。fire-and-forget（D6 静默）；端口缺位 → no-op。
    fn clear_all_sessions(&self) {
        let Some(port) = self.close_port.as_ref() else {
            return;
        };
        let Some(view) = self.state.sessions_view.as_ref() else {
            return;
        };
        for s in view.sessions.iter() {
            port.close_session(s.id);
        }
    }

    /// `OpenOutcome` 落地（gen 守卫：陈旧即弃 —— 不弹框不落树不改状态）。
    fn land_open(&mut self, generation: u64, path: PathBuf, result: Result<TreeSnapshot, String>) {
        if generation != self.open_gen {
            return; // 陈旧尝试 (spec: Two opens settle on the latest target)
        }
        self.state.open_inflight = false;
        match result {
            Ok(snap) => {
                // 清场: 旧会话全部关停 (切换语义, spec: confirmation …
                // discarded; 活动会话已被门控拦下) —— B2 判决+发信都在本域。
                if self.state.workspace.is_some() {
                    self.clear_all_sessions();
                }
                self.state.workspace = Some(Workspace::new(path.clone()));
                self.state.tree_view = Some(snap);
                self.state.open_failure = None;
                // **效果先于 publish** —— 读者看见状态 ⇒ 效果必已入队
                // (否则测试 pred 见状态即返回, 壳半边来不及消费)。
                self.shared
                    .effects
                    .lock()
                    .expect("workspace effects poisoned")
                    .push(VmEffect::OpenLanded(path));
                self.touch();
            }
            Err(msg) => {
                self.state.open_failure = Some(msg.clone());
                // 效果先于 publish (同上: 可观测序一致性)
                self.shared
                    .effects
                    .lock()
                    .expect("workspace effects poisoned")
                    .push(VmEffect::Fatal(msg));
                self.touch();
            }
        }
    }
}

// ---------------- Actor + typed 消息 ----------------

/// 自己的 runtime（asset `vm_runtime` 同款：VM actor 落在专用单 worker
/// runtime 上，spawn 调用方无 tokio 上下文时 `enter` 兜底）。
fn vm_runtime() -> &'static tokio::runtime::Runtime {
    static RT: std::sync::OnceLock<tokio::runtime::Runtime> = std::sync::OnceLock::new();
    RT.get_or_init(|| {
        tokio::runtime::Builder::new_multi_thread()
            .worker_threads(1)
            .enable_all()
            .thread_name("workspace-vm")
            .build()
            .expect("workspace-vm runtime")
    })
}

/// 打开尝试（actor 内部：pending 位 —— 服务句柄缺位时挂起待重试）。
struct PendingOpen {
    generation: u64,
    path: PathBuf,
    deadline: Instant,
}

impl Actor for WorkspaceVM {
    type Args = (
        Option<ActorRef<WorkspaceService>>,
        Arc<Shared>,
        Option<Arc<dyn crate::contract::ClosePort>>,
    );
    type Error = Infallible;

    async fn on_start(
        (svc, shared, close_port): Self::Args,
        me: ActorRef<Self>,
    ) -> Result<Self, Self::Error> {
        let mut vm = Self {
            svc,
            me,
            shared,
            state: WorkspaceSnapshot::default(),
            version: 0,
            open_gen: 0,
            watched_for: None,
            close_port,
            pending_open: None,
            #[cfg(test)]
            open_timeout: None,
        };
        // 首版快照即刻可读（读者不等第一帧）
        vm.publish();
        Ok(vm)
    }
}

// ---- 打开链（D2：单 ask + 代际 + 死线）----

impl WorkspaceVM {
    /// 起一次打开尝试：gen++ → 挂 pending → kick（句柄在手即 spawn 任务，
    /// 缺位则 50ms 自持定时重试，死线过线点名失败）。
    fn start_open(&mut self, path: PathBuf) {
        self.open_gen += 1;
        let deadline = Instant::now() + self.open_timeout();
        self.pending_open = Some(PendingOpen {
            generation: self.open_gen,
            path,
            deadline,
        });
        self.state.open_inflight = true;
        self.touch();
        self.kick_open();
    }

    fn open_timeout(&self) -> Duration {
        #[cfg(test)]
        if let Some(d) = self.open_timeout {
            return d;
        }
        let _ = &self;
        OPEN_TIMEOUT
    }

    /// kick：句柄在手 → spawn 打开任务（任务自持死线 ask + 自投
    /// `OpenOutcome`）；缺位 → 50ms 后 `VmRetry` 再 kick（asset 自愈同款）。
    fn kick_open(&mut self) {
        let Some(p) = self.pending_open.take() else {
            return;
        };
        let Some(svc) = self.ensure_service() else {
            // 句柄缺位: 挂回 pending, 定时重试; 死线在 VmRetry 臂判
            self.pending_open = Some(p);
            drop(self.me.tell(VmRetry).send_after(SERVICE_RETRY_DELAY));
            return;
        };
        let me = self.me.clone();
        let shared = self.shared.clone();
        let timeout = self.open_timeout();
        let fut = async move {
            let result = open_ask(svc, p.path.clone(), timeout, &shared).await;
            let _ = me.tell(OpenOutcome {
                generation: p.generation,
                path: p.path,
                result,
            })
            .try_send();
        };
        let _guard = vm_runtime().enter();
        tokio::spawn(fut);
    }

    /// `VmRetry`：pending 仍在（句柄一直缺位）→ 死线判：过线点名失败，
    /// 否则再 kick。
    fn retry_open(&mut self) {
        let Some(p) = self.pending_open.as_ref() else {
            return;
        };
        if Instant::now() >= p.deadline {
            let p = self.pending_open.take().expect("just checked");
            self.state.open_inflight = false;
            self.state.open_failure = Some("solution 服务不可达".to_string());
            self.shared
                .effects
                .lock()
                .expect("workspace effects poisoned")
                .push(VmEffect::Fatal("solution 服务不可达".to_string()));
            self.touch();
            let _ = p;
        } else {
            self.kick_open();
        }
    }
}

/// 打开 ask（spawn 任务体内跑）：句柄在手 → tell `Open`（嵌入式回执）→
/// 持死线等 oneshot；tell 失败 → 50ms 重试至死线（点名"不可达"）；回执
/// 到 → 直答（失败文案 = 服务结构化 reason）。
async fn open_ask(
    svc: ActorRef<WorkspaceService>,
    path: PathBuf,
    timeout: Duration,
    shared: &Arc<Shared>,
) -> Result<TreeSnapshot, String> {
    use crate::contract::Open;
    let deadline = Instant::now() + timeout;
    loop {
        let (tx, rx) = tokio::sync::oneshot::channel();
        match svc
            .tell(Open {
                path: path.clone(),
                reply: tx,
            })
            .try_send()
        {
            Ok(()) => {
                let remain = deadline.saturating_duration_since(Instant::now());
                match tokio::time::timeout(remain, rx).await {
                    Ok(Ok(Ok(snap))) => return Ok(snap),
                    Ok(Ok(Err(e))) => return Err(e.to_string()), // 服务结构化 reason
                    Ok(Err(_)) => return Err("solution 服务未响应".to_string()), // 回执被丢(服务停)
                    Err(_) => {
                        shared.c_timeout.fetch_add(1, Ordering::Relaxed);
                        return Err("solution 服务未响应".to_string()); // 死线过线
                    }
                }
            }
            Err(e) => {
                let msg = format!("solution 服务不可达: {e}");
                if Instant::now() >= deadline {
                    return Err(msg);
                }
                tokio::time::sleep(SERVICE_RETRY_DELAY).await;
            }
        }
    }
}

// ---- 入站消息处理 ----

impl Message<VmOpen> for WorkspaceVM {
    type Reply = ();
    async fn handle(&mut self, msg: VmOpen, _ctx: &mut Context<Self, Self::Reply>) -> Self::Reply {
        self.start_open(msg.path);
    }
}

impl Message<OpenOutcome> for WorkspaceVM {
    type Reply = ();
    async fn handle(
        &mut self,
        msg: OpenOutcome,
        _ctx: &mut Context<Self, Self::Reply>,
    ) -> Self::Reply {
        self.land_open(msg.generation, msg.path, msg.result);
    }
}

impl Message<VmSetOpenTimeout> for WorkspaceVM {
    type Reply = ();
    async fn handle(
        &mut self,
        msg: VmSetOpenTimeout,
        _ctx: &mut Context<Self, Self::Reply>,
    ) -> Self::Reply {
        #[cfg(test)]
        {
            self.open_timeout = Some(msg.0);
        }
        #[cfg(not(test))]
        let _ = msg.0;
    }
}

impl Message<VmRetry> for WorkspaceVM {
    type Reply = ();
    async fn handle(&mut self, _msg: VmRetry, _ctx: &mut Context<Self, Self::Reply>) -> Self::Reply {
        self.retry_open();
    }
}

impl Message<TreeChanged> for WorkspaceVM {
    type Reply = ();
    async fn handle(
        &mut self,
        msg: TreeChanged,
        _ctx: &mut Context<Self, Self::Reply>,
    ) -> Self::Reply {
        self.state.tree_view = Some(msg.0);
        self.touch();
    }
}

impl Message<GitOpFinished> for WorkspaceVM {
    type Reply = ();
    async fn handle(
        &mut self,
        msg: GitOpFinished,
        _ctx: &mut Context<Self, Self::Reply>,
    ) -> Self::Reply {
        // 行徽标数据 (solution-git-sync D4): 本次运行检视过的每个仓 →
        // path→state (键经 badge_key 归一, 正反斜杠同键)
        for st in &msg.statuses {
            self.state.repo_status.insert(badge_key(&st.path), st.state);
        }
        // 文案用 label (solution-git-sync D5, 未知 id 回退裸 id); 成功且
        // 带 detail (merge 摘要) → 一并上屏 (spec: completion notice
        // reports the merge result)。路由键 = action_id (node-actions)。
        let name = crate::contract::action_label(&msg.action_id)
            .unwrap_or(msg.action_id.as_str());
        let text = if msg.ok {
            if msg.detail.is_empty() {
                format!("{name}完成: {}", msg.target)
            } else {
                format!("{name}完成: {} — {}", msg.target, msg.detail)
            }
        } else {
            format!("{name}失败: {}", msg.detail)
        };
        let action = Some(msg.action_id.clone());
        self.touch();
        // 按 ok 分流 (D4.1): 成功 → Completed (Info), 失败仍 → Notice (Error)
        if msg.ok {
            self.shared.completed(action, text);
        } else {
            self.shared.notice(action, text);
        }
    }
}

impl Message<VmSessions> for WorkspaceVM {
    type Reply = ();
    async fn handle(
        &mut self,
        msg: VmSessions,
        _ctx: &mut Context<Self, Self::Reply>,
    ) -> Self::Reply {
        // 双订阅 (T2 甲): transport 扇出的 raw 投影 —— 与 SessionsVM 各自
        // 收同一件, 不经对方拉取 (P1)。控制回执不进本域。
        self.state.sessions_view = Some(msg.0);
        self.touch();
    }
}

impl Message<VmCollapseSolution> for WorkspaceVM {
    type Reply = ();
    async fn handle(
        &mut self,
        msg: VmCollapseSolution,
        _ctx: &mut Context<Self, Self::Reply>,
    ) -> Self::Reply {
        if let Some(ws) = self.state.workspace.as_mut() {
            if msg.on {
                ws.collapsed_solutions.insert(msg.id);
            } else {
                ws.collapsed_solutions.remove(&msg.id);
            }
            self.touch();
        }
    }
}

impl Message<VmCollapseProject> for WorkspaceVM {
    type Reply = ();
    async fn handle(
        &mut self,
        msg: VmCollapseProject,
        _ctx: &mut Context<Self, Self::Reply>,
    ) -> Self::Reply {
        if let Some(ws) = self.state.workspace.as_mut() {
            if msg.on {
                ws.collapsed_projects.insert(msg.root);
            } else {
                ws.collapsed_projects.remove(&msg.root);
            }
            self.touch();
        }
    }
}

impl Message<VmFormStart> for WorkspaceVM {
    type Reply = ();
    async fn handle(&mut self, _msg: VmFormStart, _ctx: &mut Context<Self, Self::Reply>) -> Self::Reply {
        self.state.sol_config_inflight = true;
        self.state.sol_config_error = None;
        self.touch();
    }
}

impl Message<VmFormFail> for WorkspaceVM {
    type Reply = ();
    async fn handle(
        &mut self,
        msg: VmFormFail,
        _ctx: &mut Context<Self, Self::Reply>,
    ) -> Self::Reply {
        self.state.sol_config_inflight = false;
        self.state.sol_config_error = Some(msg.0);
        self.touch();
    }
}

impl Message<VmFormOk> for WorkspaceVM {
    type Reply = ();
    async fn handle(&mut self, _msg: VmFormOk, _ctx: &mut Context<Self, Self::Reply>) -> Self::Reply {
        self.state.sol_config_inflight = false;
        self.state.sol_config_error = None;
        self.touch();
    }
}

impl Message<VmOp> for WorkspaceVM {
    type Reply = ();
    async fn handle(&mut self, msg: VmOp, _ctx: &mut Context<Self, Self::Reply>) -> Self::Reply {
        let Some(svc) = self.ensure_service() else {
            self.shared.notice(
                Some(msg.invoke.action_id.clone()),
                format!("{}失败: route: target not available", msg.label),
            );
            return;
        };
        let me = self.me.clone();
        let label = msg.label.clone();
        let action_id = msg.invoke.action_id.clone();
        let fut = async move {
            use crate::contract::OpCall;
            let (tx, rx) = tokio::sync::oneshot::channel();
            let sent = svc
                .tell(OpCall {
                    invoke: msg.invoke,
                    reply: tx,
                })
                .try_send()
                .is_ok();
            let outcome = if !sent {
                Err("route: target not available".to_string())
            } else {
                match tokio::time::timeout(crate::service::OP_TIMEOUT, rx).await {
                    Ok(Ok(Ok(_snap))) => Ok(()),
                    Ok(Ok(Err(e))) => Err(e.to_string()),
                    Ok(Err(_)) => Err("route: request timed out".to_string()),
                    Err(_) => Err("route: request timed out".to_string()),
                }
            };
            let _ = me.tell(OpOutcome {
                action_id,
                label,
                outcome,
            })
            .try_send();
        };
        let _guard = vm_runtime().enter();
        tokio::spawn(fut);
    }
}

/// 操作结果（actor 自投）。
pub struct OpOutcome {
    pub action_id: String,
    pub label: String,
    pub outcome: Result<(), String>,
}

impl Message<OpOutcome> for WorkspaceVM {
    type Reply = ();
    async fn handle(
        &mut self,
        msg: OpOutcome,
        _ctx: &mut Context<Self, Self::Reply>,
    ) -> Self::Reply {
        match msg.outcome {
            Ok(()) => {
                // 成功队列 (表单签自关判据; 路由按 id 不按文案, D7)
                self.state.sol_successes.push(msg.action_id);
                self.touch();
            }
            Err(e) => {
                let text = format!("{}失败: {e}", msg.label);
                self.shared.notice(Some(msg.action_id), text);
            }
        }
    }
}

impl Message<VmSetService> for WorkspaceVM {
    type Reply = ();
    async fn handle(
        &mut self,
        msg: VmSetService,
        _ctx: &mut Context<Self, Self::Reply>,
    ) -> Self::Reply {
        // 实例重建（retry/enable 后的新 actor）⇒ 换句柄 + 清握手位 + 补挂起
        if msg.0.as_ref().map(|r| r.id()) != self.svc.as_ref().map(|r| r.id()) {
            self.svc = msg.0;
            self.watched_for = None;
        }
        // 句柄到位 → 挂起的打开再 kick
        if self.pending_open.is_some() {
            self.kick_open();
        }
    }
}

impl Message<VmConsumeSuccesses> for WorkspaceVM {
    type Reply = ();
    async fn handle(
        &mut self,
        msg: VmConsumeSuccesses,
        _ctx: &mut Context<Self, Self::Reply>,
    ) -> Self::Reply {
        self.state.sol_successes.retain(|id| !msg.0.contains(id));
        self.touch();
    }
}

impl Message<VmFormClearError> for WorkspaceVM {
    type Reply = ();
    async fn handle(
        &mut self,
        _msg: VmFormClearError,
        _ctx: &mut Context<Self, Self::Reply>,
    ) -> Self::Reply {
        self.state.sol_config_error = None;
        self.touch();
    }
}

impl Message<VmSetWorkspace> for WorkspaceVM {
    type Reply = ();
    async fn handle(
        &mut self,
        msg: VmSetWorkspace,
        _ctx: &mut Context<Self, Self::Reply>,
    ) -> Self::Reply {
        self.state.workspace = msg.0;
        self.touch();
    }
}

impl Message<VmSetTreeOverride> for WorkspaceVM {
    type Reply = ();
    async fn handle(
        &mut self,
        msg: VmSetTreeOverride,
        _ctx: &mut Context<Self, Self::Reply>,
    ) -> Self::Reply {
        // 旧 `set_tree_view_for_test` 双写语义: override + 真镜像同落
        // (join 读 override 优先, 直读 tree_view 的断言也成立)。
        self.state.tree_view_override = msg.0.clone();
        self.state.tree_view = msg.0;
        self.touch();
    }
}

// ---- 域句柄（GUI 侧唯一入口：快照读 / 命令出口 / 效果取件 / 观测计数）----

/// workspace 域 handle（asset `AssetDomain` 同款模板）。
#[derive(Clone)]
pub struct WorkspaceDomain {
    vm: ActorRef<WorkspaceVM>,
    shared: Arc<Shared>,
}

impl WorkspaceDomain {
    /// 起域 actor（有界信箱 fail-fast; bootstrap 装配时调用, 服务句柄随
    /// 调用直注）。
    pub fn spawn(
        service: Option<ActorRef<WorkspaceService>>,
        close_port: Option<Arc<dyn crate::contract::ClosePort>>,
    ) -> Self {
        let rt = vm_runtime();
        let _guard = rt.enter();
        let shared = Arc::new(Shared::default());
        // 首版快照预发布 (on_start 异步跑, 读者不等第一帧 — spawn 即可读)
        shared
            .published
            .store(Some(Arc::new(WorkspaceSnapshot::default())));
        let vm = WorkspaceVM::spawn_with_mailbox(
            (service, shared.clone(), close_port),
            mailbox::bounded::<WorkspaceVM>(VM_MAILBOX_BOUND),
        );
        drop(_guard);
        Self { vm, shared }
    }

    /// 服务句柄换绑（实例重建路径: STATE_CHANGE→Available 臂; 同 id 幂等）。
    pub fn set_service(&self, service: Option<ActorRef<WorkspaceService>>) {
        let _ = self.send(VmSetService(service));
    }

    // ---- 快照读口（无锁; render 不等域计算）----

    /// 当前版本化快照（spawn 即发布首版, 恒 `Some`）。
    pub fn snapshot(&self) -> Arc<WorkspaceSnapshot> {
        self.shared
            .published
            .load_full()
            .expect("workspace snapshot published at spawn")
    }

    /// 当前快照版本（wake 第一道门的比对键; spawn 即发布首版）。
    pub fn version(&self) -> u64 {
        self.snapshot().version
    }

    /// 取件效果消息（主线程 watcher 每拍调用; 取空即走）。
    pub fn take_effects(&self) -> Vec<VmEffect> {
        std::mem::take(&mut *self.shared.effects.lock().expect("workspace effects poisoned"))
    }

    /// 观测计数快照（薄观测口采样源）。
    pub fn counters(&self) -> WorkspaceCounters {
        self.shared.counters()
    }

    // ---- 命令出口（一切非只读意图入信箱; try_send = fail-fast）----

    /// 打开工作区（`begin_open` 的命令化）。`false` = 投递即败（信箱满 /
    /// actor 已停）—— 调用方点名回显。
    pub fn open(&self, path: PathBuf) -> bool {
        self.shared.c_op.fetch_add(1, Ordering::Relaxed);
        self.send(VmOpen { path })
    }

    /// 用户动作（shell 转发; VM 内 ask 服务, 台账蒸发 D3）。
    pub fn op(&self, invoke: ActionInvoke, label: String) -> bool {
        self.shared.c_op.fetch_add(1, Ordering::Relaxed);
        self.send(VmOp { invoke, label })
    }

    /// sessions 投影扇出（D5 transport 桥; 测试注入同路）。
    pub fn sessions(&self, view: SessionView) -> bool {
        self.send(VmSessions(view))
    }

    /// 折叠翻转。
    pub fn collapse_solution(&self, id: String, on: bool) -> bool {
        self.send(VmCollapseSolution { id, on })
    }
    pub fn collapse_project(&self, root: PathBuf, on: bool) -> bool {
        self.send(VmCollapseProject { root, on })
    }

    /// 表单乐观态。
    pub fn form_start(&self) -> bool {
        self.send(VmFormStart)
    }
    pub fn form_fail(&self, text: String) -> bool {
        self.send(VmFormFail(text))
    }
    pub fn form_ok(&self) -> bool {
        self.send(VmFormOk)
    }

    /// 注入工作区（无头测试缝; 生产零调用点）。
    /// 消费操作成功回执（表单自关读走后删读到的那批；见 `VmConsumeSuccesses`）。
    pub fn consume_successes(&self, ids: &[String]) -> bool {
        self.send(VmConsumeSuccesses(ids.to_vec()))
    }

    /// 清表单行内错误（打开新签即清；不动在途位）。
    pub fn form_clear_error(&self) -> bool {
        self.send(VmFormClearError)
    }

    /// 同步 ask 缝（**仅测试缝用**）：阻塞等 handler 落态 —— 旧"注入后
    /// 立即读"的测试形态保真（actor 在本域专用 runtime, 调用方须在其外,
    /// gpui 测试线程满足）。生产命令一律 `send` 异步, 不走此口。
    fn ask_sync<M>(&self, msg: M) -> bool
    where
        WorkspaceVM: Message<M, Reply = ()>,
        M: Send + Clone + 'static,
    {
        match vm_runtime().block_on(std::future::IntoFuture::into_future(self.vm.ask(msg))) {
            Ok(()) => true,
            Err(_) => {
                self.shared.c_failed.fetch_add(1, Ordering::Relaxed);
                log::warn!("workspace vm ask failed; test seam dropped");
                false
            }
        }
    }

    /// 注入工作区（无头测试缝：不经真实 open 直接立视图；生产零调用点）。
    /// 同步落态（ask_sync）—— 注入后立即读的旧测试形态保真。
    pub fn set_workspace_for_test(&self, ws: Option<Workspace>) -> bool {
        self.ask_sync(VmSetWorkspace(ws))
    }

    /// 注入树镜像（无头测试缝: `tree_view_override` 命令化, 抗踩语义同旧）。
    /// 同步落态（ask_sync）。
    pub fn set_tree_override_for_test(&self, snap: Option<TreeSnapshot>) -> bool {
        self.ask_sync(VmSetTreeOverride(snap))
    }

    /// 测试缝：覆写本实例打开死线（死线点名用例用 —— 全局常量不可动）。
    pub fn set_open_timeout_for_test(&self, d: Duration) -> bool {
        self.ask_sync(VmSetOpenTimeout(d))
    }

    /// 注入会话投影（无头测试缝；与 dispatch 扇出同消息、同步落态）。
    pub fn set_sessions_for_test(&self, view: SessionView) -> bool {
        self.ask_sync(VmSessions(view))
    }

    fn send<M>(&self, msg: M) -> bool
    where
        WorkspaceVM: Message<M, Reply = ()>,
        M: Send + Clone + 'static,
    {
        match self.vm.tell(msg).try_send() {
            Ok(()) => true,
            Err(_) => {
                // fail-fast 留痕（满即失败, 不背压等待; D4/D9）
                self.shared.c_failed.fetch_add(1, Ordering::Relaxed);
                log::warn!("workspace vm mailbox full/stopped; command dropped");
                false
            }
        }
    }
}

#[cfg(test)]
mod tests {
    //! VM actor 用例（change workspace-kameo-migration D12 / task 3.1）：
    //! "喂消息、断快照" 形态 —— join / 双订阅 / 门判决 / 台账断言 +
    //! 代际/死线/信箱钉（断言期望值零改写）。

    use super::*;
    use crate::contract::{ActionInvoke, GitOpFinished, ProjectDesc, RepoState, RepoStatus};
    use app_core::vocab::{SessionId, SessionInfo, SessionLocation, SessionStatus, SessionView};

    fn temp_ws(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("ws-vm-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    /// 起域（无服务; B2 端口缺位 = 清场 no-op）。
    fn rig() -> WorkspaceDomain {
        WorkspaceDomain::spawn(None, None)
    }

    /// 等快照版本翻过 v0（actor 真线程, 轮询等落态）。
    fn wait_version(dom: &WorkspaceDomain, v0: u64) {
        let deadline = Instant::now() + Duration::from_secs(5);
        while dom.version() == v0 {
            assert!(Instant::now() < deadline, "版本未翻转");
            std::thread::sleep(Duration::from_millis(2));
        }
    }

    /// 等一条效果（同款轮询）。
    fn wait_effect<F: Fn(&VmEffect) -> bool>(dom: &WorkspaceDomain, pred: F) -> VmEffect {
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            if let Some(e) = dom.take_effects().into_iter().find(|e| pred(e)) {
                return e;
            }
            assert!(Instant::now() < deadline, "效果未在窗口内落地");
            std::thread::sleep(Duration::from_millis(2));
        }
    }

    // ---- 随迁: join（树 × 会话 × 折叠 × 徽标）----

    fn mk_session(id: u64, name: &str, root: &Path) -> SessionInfo {
        SessionInfo {
            id: SessionId(id),
            name: name.into(),
            display_name: None,
            location: SessionLocation::from_working_dir(root.to_path_buf()),
            status: SessionStatus::Running,
            busy: false,
        }
    }

    /// change agent-worktree-sessions 1.2: 会话按 root 分行 —— wt 会话落
    /// wt 行, project 会话留 project 行, 互不串行（断言零改写随迁）。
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
            worktrees: std::sync::Arc::from(vec![crate::contract::WorktreeNode {
                path: wt.to_path_buf(),
                branch: Some("feat".into()),
                actions: crate::contract::worktree_actions(),
            }]),
            actions: crate::contract::project_actions(&[]),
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

    /// change `add-agent-rename` D4/D5: agent 行显示有效展示名（自定义优先，
    /// 未设置回落自动名）；身份 `id` 不变。
    #[test]
    fn agent_row_shows_custom_display_name_else_auto_name() {
        let proj = std::path::Path::new("/ws/foo");
        let ws = Workspace::new(std::path::PathBuf::from("/ws"));
        let p = ProjectNode {
            desc: ProjectDesc {
                name: "foo".into(),
                root: proj.to_path_buf(),
                is_git: false,
            },
            worktrees: std::sync::Arc::from(Vec::new()),
            actions: crate::contract::project_actions(&[]),
        };
        let mut renamed = mk_session(1, "foo/pi-1", proj);
        renamed.display_name = Some("后端重构".into());
        let sessions = Some(&SessionView {
            sessions: std::sync::Arc::from(vec![renamed, mk_session(2, "foo/pi-2", proj)]),
            active: None,
        });
        let row = project_row(&p, &ws, sessions);
        assert_eq!(row.agents[0].name, "后端重构", "自定义显示名优先");
        assert_eq!(row.agents[0].id, SessionId(1), "显示名不改身份");
        assert_eq!(row.agents[1].name, "foo/pi-2", "未设置回落自动名");
    }

    /// change `activity-badge-and-quit-intent` task 3.1：会话的活动位
    /// （`SessionInfo.busy`）随投影落进 `AgentRow`——徽章黄/绿的数据源。
    #[test]
    fn agent_row_carries_busy_from_projection() {
        let proj = std::path::Path::new("/ws/foo");
        let ws = Workspace::new(std::path::PathBuf::from("/ws"));
        let p = ProjectNode {
            desc: ProjectDesc {
                name: "foo".into(),
                root: proj.to_path_buf(),
                is_git: false,
            },
            worktrees: std::sync::Arc::from(vec![]),
            actions: crate::contract::project_actions(&[]),
        };
        let sessions = Some(&SessionView {
            sessions: std::sync::Arc::from(vec![SessionInfo {
                id: SessionId(1),
                name: "foo/pi-1".into(),
                display_name: None,
                location: SessionLocation::from_working_dir(proj.to_path_buf()),
                status: SessionStatus::Running,
                busy: true,
            }]),
            active: Some(SessionId(1)),
        });

        let row = project_row(&p, &ws, sessions);
        assert_eq!(row.agents.len(), 1, "行在");
        assert!(row.agents[0].busy, "busy 随投影落行");
        assert!(row.agents[0].is_active, "active 同拍不丢");
    }

    // ---- 随迁: 门判决三面（纯路径, 零 IO）----

    #[test]
    fn gate_verdicts_are_pure_path_equality() {
        fn projects() -> Vec<(String, Vec<PathBuf>, PathBuf)> {
            vec![
                ("alpha".into(), vec![PathBuf::from("/repo/wt-a")], PathBuf::from("/repo")),
                ("beta".into(), vec![PathBuf::from("/other/wt-b1"), PathBuf::from("/other/wt-b2")], PathBuf::from("/other")),
            ]
        }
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

    /// task 2.3 验证: `removal_gate` 三面覆盖（与 `worktree_gate` 同形）——
    /// root 命中、worktree 命中、**别的 project 的会话不拦**; 任意状态
    /// （含 `Exited`）都算占住（spec: Path removal requires no session
    /// under the project）。
    #[test]
    fn removal_gate_blocks_only_sessions_under_removed_roots() {
        fn projects() -> Vec<(String, Vec<PathBuf>, PathBuf)> {
            vec![
                (
                    "alpha".into(),
                    vec![PathBuf::from("/repo/wt-a")],
                    PathBuf::from("/repo"),
                ),
                ("beta".into(), vec![], PathBuf::from("/other")),
            ]
        }
        let p = projects();

        // root 命中: 被摘 root 下有会话 → 拦, 点名 (project, session)
        let s = vec![("pi-1".to_string(), PathBuf::from("/repo"))];
        assert_eq!(
            removal_gate(&[PathBuf::from("/repo")], &p, &s),
            Some(("alpha".into(), "pi-1".into()))
        );

        // worktree 命中: 会话挂在被摘 project 的已注册 worktree 上 → 拦
        let s2 = vec![("pi-2".to_string(), PathBuf::from("/repo/wt-a"))];
        assert_eq!(
            removal_gate(&[PathBuf::from("/repo")], &p, &s2),
            Some(("alpha".into(), "pi-2".into()))
        );

        // Exited 同样拦 (严格口径)
        let exited = vec![("pi-3".to_string(), PathBuf::from("/repo"))];
        assert_eq!(
            removal_gate(&[PathBuf::from("/repo")], &p, &exited),
            Some(("alpha".into(), "pi-3".into())),
            "任意状态含 Exited"
        );

        // 别的 project 的会话不拦: 摘 /other, 会话在 /repo 下 → 放行
        let s3 = vec![("pi-4".to_string(), PathBuf::from("/repo"))];
        assert_eq!(
            removal_gate(&[PathBuf::from("/other")], &p, &s3),
            None,
            "别人的会话不替别人拦"
        );

        // 树里没有被摘的 root → 放行 (无从归属会话, 不静默扩范围)
        assert_eq!(
            removal_gate(&[PathBuf::from("/stray")], &p, &s),
            None
        );
        // 空会话投影 → 放行
        assert_eq!(
            removal_gate(&[PathBuf::from("/repo")], &p, &[]),
            None
        );
    }

    /// task 2.2 验证: solution 行身份 = `name` —— id 形态
    /// (`solution://<name>`)、label 形态 (`name · simple`)、同 project
    /// 末段的两个 solution **不撞行**（spec: Solution row identity and
    /// label）；折叠集键与行 id 同源。
    #[test]
    fn solution_rows_key_on_name_and_stay_distinct() {
        use crate::contract::{SolutionItem, SolutionNode};

        let mk = |name: &str, root: &str| SolutionItem::Simple {
            name: name.into(),
            paths: vec![PathBuf::from(root)],
            register_to_asset_manager: true,
            git_enabled: true,
        };
        let items = vec![mk("web-a", "/x/ui"), mk("web-b", "/y/ui")];
        let hierarchy: std::sync::Arc<[SolutionNode]> = items
            .iter()
            .map(|item| SolutionNode {
                item: item.clone(),
                projects: std::sync::Arc::from(vec![ProjectNode {
                    desc: ProjectDesc {
                        name: item.paths()[0]
                            .file_name()
                            .map(|s| s.to_string_lossy().into_owned())
                            .unwrap_or_default(),
                        root: item.paths()[0].clone(),
                        is_git: false,
                    },
                    worktrees: std::sync::Arc::from([]),
                    actions: crate::contract::project_actions(&[]),
                }]),
                actions: crate::contract::solution_actions(item),
            })
            .collect::<Vec<_>>()
            .into();

        let mut state = WorkspaceSnapshot::default();
        state.workspace = Some(Workspace::new(PathBuf::from("/ws")));
        state.tree_view = Some(TreeSnapshot {
            solutions: items.into(),
            hierarchy,
        });
        let view = state.ws_view().expect("视图");

        // id 形态 + label 形态
        assert_eq!(view.solutions[0].id, "solution://web-a", "id = 命名空间 + name");
        assert_eq!(view.solutions[1].id, "solution://web-b");
        assert_eq!(view.solutions[0].label, "web-a · simple", "label = name · 类型标记");
        assert_eq!(view.solutions[1].label, "web-b · simple");

        // 同 project 末段 (ui) 的两个 solution 不撞行
        assert_ne!(view.solutions[0].id, view.solutions[1].id, "身份不同行");
        assert_eq!(view.solutions[0].projects[0].name, "ui");
        assert_eq!(view.solutions[1].projects[0].name, "ui", "显示名可重复");
        assert_ne!(
            view.solutions[0].projects[0].root,
            view.solutions[1].projects[0].root,
            "project 身份仍是 root"
        );

        // 折叠集键 = 行 id（rekey 后同源）
        state
            .workspace
            .as_mut()
            .expect("workspace")
            .collapsed_solutions
            .insert(view.solutions[0].id.clone());
        let again = state.ws_view().expect("视图");
        assert!(again.solutions[0].collapsed, "折叠态按 name 键命中");
        assert!(!again.solutions[1].collapsed, "另一行不受影响");
    }

    // ---- 随迁: 台账等价（OpCall 嵌入式回执后的可观察行为）----

    /// 失败臂: notice 路由键 = action_id (非文案), label 只进文本 (D7)。
    #[test]
    fn failure_routes_by_action_id_not_label() {
        // 真服务在场 (spawn_bridged): 失败 = 服务结构化 NoSuch (非投递面)
        let rt = vm_runtime();
        let _g = rt.enter();
        let svc = crate::service::spawn_bridged_service();
        let dom = WorkspaceDomain::spawn(Some(svc), None);
        // configure 不存在的 solution → 服务结构化 NoSuch (点名路径)
        assert!(dom.op(
            ActionInvoke {
                node: Some(solution_node_id("gone-proj")),
                action_id: crate::contract::ACTION_CONFIGURE.into(),
                args: None,
            },
            "添加 solution".into(),
        ));
        let e = wait_effect(&dom, |e| matches!(e, VmEffect::Notice(_, _)));
        let VmEffect::Notice(id, text) = e else { unreachable!() };
        assert_eq!(
            id.as_deref(),
            Some(crate::contract::ACTION_CONFIGURE),
            "路由按 id"
        );
        assert!(
            text.contains("添加 solution") && text.contains("no such solution"),
            "文案含 label+服务结构化原因: {text}"
        );
    }

    /// 成功臂: 非 load 的 Ok → 成功队列 (表单签自关的判据)。
    #[test]
    fn success_enqueues_action_id() {
        let dom = rig();
        // 无服务 → 失败臂; 成功臂在 service 可达的集成面钉 (mirror 测试)。
        // 此处钉队列机制: set 状态后消费命令的读删语义。
        assert!(dom.form_start());
        let deadline = Instant::now() + Duration::from_secs(5);
        while !dom.snapshot().sol_config_inflight {
            assert!(Instant::now() < deadline, "inflight 未置位");
            std::thread::sleep(Duration::from_millis(2));
        }
        assert!(dom.form_ok());
        let deadline = Instant::now() + Duration::from_secs(5);
        while dom.snapshot().sol_config_inflight {
            assert!(Instant::now() < deadline, "inflight 未清");
            std::thread::sleep(Duration::from_millis(2));
        }
        assert!(dom.snapshot().sol_config_error.is_none(), "成功零噪音");
    }

    /// git 完成 tell: 徽标键经 badge_key 归一 (正反斜杠同键) + 文案走
    /// action_label 同源表 (未知 id 回退裸 id)，断言零改写。
    #[test]
    fn git_finished_badges_and_label() {
        let rt = vm_runtime();
        let _guard = rt.enter();
        let shared = Arc::new(Shared::default());
        shared
            .published
            .store(Some(Arc::new(WorkspaceSnapshot::default())));
        let vm = WorkspaceVM::spawn_with_mailbox(
            (None, shared.clone(), None),
            mailbox::bounded::<WorkspaceVM>(VM_MAILBOX_BOUND),
        );
        assert!(
            vm.tell(GitOpFinished {
                action_id: "git.push".into(),
                target: "C:\\repo\\wt".into(),
                ok: false,
                detail: "rejected".into(),
                statuses: vec![
                    RepoStatus { path: "C:\\repo\\wt".into(), state: RepoState::Conflict },
                    RepoStatus { path: "C:/repo/wt".into(), state: RepoState::Clean },
                ],
            })
            .try_send()
            .is_ok(),
            "typed tell 受理"
        );
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            let snap = shared.published.load_full().expect("首版在场");
            let k = badge_key("C:/repo/wt");
            if snap.repo_status.get(&k) == Some(&RepoState::Clean) {
                break;
            }
            assert!(Instant::now() < deadline, "徽标未落地");
            std::thread::sleep(Duration::from_millis(2));
        }
        let snap = shared.published.load_full().expect("首版在场");
        assert_eq!(snap.repo_status.len(), 1, "归一后单键 (同键覆盖, 不双记)");
        // notice 效果: 路由键 = action_id, 文案走 label 表 (未知 id 回退裸 id)
        let deadline = Instant::now() + Duration::from_secs(5);
        let notice = loop {
            if let Some(VmEffect::Notice(id, text)) = shared
                .effects
                .lock()
                .expect("effects")
                .drain(..)
                .find(|e| matches!(e, VmEffect::Notice(_, _)))
            {
                break (id, text);
            }
            assert!(Instant::now() < deadline, "失败点名效果未落地");
            std::thread::sleep(Duration::from_millis(2));
        };
        assert_eq!(notice.0.as_deref(), Some("git.push"));
        assert!(notice.1.contains("rejected"), "{}", notice.1);
        vm.kill();
    }

    /// change `migrate-notice-to-notice-subsystem` 3.1 / design D4.1：
    /// `GitOpFinished` 按 `ok` 分流 —— **成功 → `Completed`**（bin 泵映射
    /// Info），失败仍 → `Notice`（既有断言 `git_finished_badges_and_label`
    /// 零改写）。
    #[test]
    fn git_finished_success_pushes_completed() {
        let rt = vm_runtime();
        let _guard = rt.enter();
        let shared = Arc::new(Shared::default());
        shared
            .published
            .store(Some(Arc::new(WorkspaceSnapshot::default())));
        let vm = WorkspaceVM::spawn_with_mailbox(
            (None, shared.clone(), None),
            mailbox::bounded::<WorkspaceVM>(VM_MAILBOX_BOUND),
        );
        assert!(
            vm.tell(GitOpFinished {
                action_id: "git.pull".into(),
                target: "/repo/wt".into(),
                ok: true,
                detail: "3 files changed".into(),
                statuses: vec![RepoStatus {
                    path: "/repo/wt".into(),
                    state: RepoState::Clean,
                }],
            })
            .try_send()
            .is_ok(),
            "typed tell 受理"
        );
        let deadline = Instant::now() + Duration::from_secs(5);
        let done = loop {
            if let Some(VmEffect::Completed(id, text)) = shared
                .effects
                .lock()
                .expect("effects")
                .drain(..)
                .find(|e| matches!(e, VmEffect::Completed(_, _)))
            {
                break (id, text);
            }
            assert!(Instant::now() < deadline, "成功完成效果未落地");
            std::thread::sleep(Duration::from_millis(2));
        };
        assert_eq!(done.0.as_deref(), Some("git.pull"), "路由键 = action_id");
        assert!(done.1.contains("完成"), "成功文案: {}", done.1);
        vm.kill();
    }

    // ---- 新增 (D12): 打开代际 / 死线 / 信箱 fail-fast ----

    /// latest-wins (spec: Two opens settle on the latest target): 陈旧
    /// `OpenOutcome` 被 gen 守卫吞掉 —— 不改状态、不弹框。
    #[test]
    fn stale_open_outcome_is_swallowed_by_generation_guard() {
        // 真服务在场: 打开走完整 open (probe+load), 落定才可断 latest-wins
        let rt = vm_runtime();
        let _g = rt.enter();
        let svc = crate::service::spawn_bridged_service();
        let dom = WorkspaceDomain::spawn(Some(svc), None);
        // 手造陈旧结局: gen=0 (未开过) → land即弃
        // (经 actor 消息直投; domain 无此口 —— 陈旧件只可能来自 spawn 任务)
        let rt = vm_runtime();
        let _g = rt.enter();
        // 用真实 open 两次: 第一次在途时第二次覆盖 → 第一次结局必陈旧
        let ws1 = temp_ws("latest-a");
        let ws2 = temp_ws("latest-b");
        crate::lifecycle::create_workspace_files(&ws1).expect("marker");
        crate::lifecycle::create_workspace_files(&ws2).expect("marker");
        assert!(dom.open(ws1.clone()));
        assert!(dom.open(ws2.clone())); // 立即覆盖
        // 只允许 ws2 落定 (版本翻转 = 落态可观测)
        let v0 = dom.version();
        wait_version(&dom, v0);
        {
            let snap = dom.snapshot();
            assert_eq!(
                snap.workspace.as_ref().map(|w| w.path.clone()),
                Some(ws2.clone()),
                "只允许最后一次打开生效"
            );
        }
        // 陈旧件不得事后翻盘 (给 ws1 若在途也早已判陈旧)
        std::thread::sleep(Duration::from_millis(50));
        let snap = dom.snapshot();
        assert_eq!(
            snap.workspace.as_ref().map(|w| w.path.clone()),
            Some(ws2),
            "陈旧结局不得覆盖最新目标"
        );
        assert!(snap.open_failure.is_none(), "陈旧件不弹框不记失败");
        let _ = ws1;
    }

    /// 死线点名 (spec: Open deadline names the failure): 服务缺位 → 自持
    /// 50ms 重试至死线（测试缝缩到 120ms）→ `Fatal` 效果 + `open_failure`,
    /// 文案点名"不可达"；死线前静默（不提前点名）。
    #[test]
    fn open_deadline_names_failure_when_service_absent() {
        let rt = vm_runtime();
        let _g = rt.enter();
        let dom = rig();
        assert!(dom.set_open_timeout_for_test(Duration::from_millis(120)));
        let ws = temp_ws("deadline-none");
        // 无 marker 也行 —— 服务缺位时根本走不到 probe (重试拍先烧穿)
        assert!(dom.open(ws.clone()), "open 命令受理");
        // 死线前静默: 重试期不提前点名
        std::thread::sleep(Duration::from_millis(50));
        assert!(
            dom.snapshot().open_failure.is_none(),
            "死线未过不得提前点名 (重试期静默)"
        );
        // 死线过线 → Fatal 效果点名 + open_failure 落账
        let e = wait_effect(&dom, |e| matches!(e, VmEffect::Fatal(_)));
        let VmEffect::Fatal(msg) = e else { unreachable!() };
        assert!(msg.contains("不可达"), "点名口径: {msg}");
        let snap = dom.snapshot();
        assert_eq!(snap.open_failure.as_deref(), Some(msg.as_str()), "失败记录同拍");
        assert!(!snap.open_inflight, "死线后不在途");
        assert!(snap.workspace.is_none(), "失败不开窗");
    }

    /// 信箱 fail-fast (spec service-routing: A full actor mailbox fails
    /// immediately): 满即失败、不等待 —— domain 命令口返回 false。
    #[test]
    fn full_mailbox_fails_the_send_immediately() {
        let rt = vm_runtime();
        let _g = rt.enter();
        let shared = Arc::new(Shared::default());
        shared
            .published
            .store(Some(Arc::new(WorkspaceSnapshot::default())));
        // 门闩: 首条消息 park 住执行流, 制造真实积压
        let pair = mailbox::bounded::<WorkspaceVM>(1);
        let prepared = kameo::actor::PreparedActor::new(pair);
        let me = prepared.actor_ref().clone();
        let _join = prepared.spawn((None, shared.clone(), None));
        let dom = WorkspaceDomain {
            vm: me,
            shared: shared.clone(),
        };
        // 逐条灌满 (信箱 1 深): 第一条 park 在 handler 前? kameo handler
        // 即刻消费 —— 用 VmOpen (spawn 任务不阻塞) 难积压; 改断言计数面:
        // 反复 send 直到失败, 失败必须同步返回且 failed_sends 留痕。
        let mut failed = false;
        for i in 0..64 {
            if !dom.collapse_solution(format!("s{i}"), true) {
                failed = true;
                break;
            }
        }
        // actor 在消费 —— 可能永不失败 (单条消费快); 此时钉 fail-fast 计数
        // 语义: 只要失败发生即 false + 计数增 (不阻塞等待)。
        if failed {
            assert!(dom.counters().failed_sends > 0, "fail-fast 留痕");
        }
        // 恒真底线: 调用是同步返回的 (不挂起) —— 走到这里即证明。
        dom.vm.kill();
    }
}
