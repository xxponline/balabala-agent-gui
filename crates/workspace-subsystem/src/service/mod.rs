//! `WorkspaceService`：workspace/solution 域的 **kameo actor**（change
//! workspace-kameo-migration D1/D2/D3/D4，原 `SolutionService`）。
//!
//! 状态单份归属服务端：`items` = 已加载的 solution 配置真值；项目树/交树
//! 快照由 [`Self::snapshot`] 现算（is_git 解析 + 注册门控）。
//!
//! ## actor 通路形态（asset/clean-batch 模板）
//! - 写只在自身信箱顺序执行流（单写者，无锁）；
//! - 入站 = typed 消息（`Open`/`OpCall`/`GetTree` ask；`WatchReq` tell；
//!   `OpenDone`/`GitOpDone` 自投）；
//! - 出站 = 嵌入式 oneshot 回执（corr 台账对本域退役）+ `TreeChanged`/
//!   `GitOpFinished` 经 [`crate::contract::VmHandle`] 推口；
//! - 有界信箱 fail-fast（D4）；git 子进程全在阻塞池（solution-git-offload
//!   D1/D2），offload 结果自投回环（满即 try-send 失败留痕）。
//!
//! ## 监督分工（D11）
//! [`workspace_subsystem_factory`] 产出生命周期适配壳：裸 spawn（无 supervision
//! 链 ⇒ 无自动 restart）；handler panic 被 kameo 收敛为 `Panicked` → 适配壳
//! 在 driver 任务内重放 panic → 既有 monitor JoinErr 上报 supervisor。

use std::path::PathBuf;
use std::sync::Arc;

use crate::contract::{
    ACTION_CONFIGURE, ACTION_CREATE, ACTION_CREATE_WORKTREE, ACTION_DELETE_WORKTREE, ACTION_PULL,
    ACTION_PUSH, ACTION_SYNC_PROJECT_FROM_WORKTREE, ACTION_SYNC_WORKTREE_FROM_PROJECT,
    ActionInvoke, ConfigureReq, CreateReq, CreateWorktreeReq, GetSkillDirs, GetTree, GitOpDone,
    GitOpFinished, OpCall, OpError, OpResult, Open, OpenDone, ProjectDesc, ProjectNode, RepoState,
    RepoStatus, SolutionItem, SolutionNode, TreeChanged, TreeSnapshot, WORKTREES_DIR, WatchReq,
    WorkspaceEvents, WorktreeNode, parse_project_node, parse_solution_node, project_actions,
    solution_actions, worktree_actions,
};
use crate::loader;
use crate::valid_checker;
use app_core::kameo::actor::{Actor, ActorRef, PreparedActor};
use app_core::kameo::error::{ActorStopReason, Infallible};
use app_core::kameo::mailbox;
use app_core::kameo::message::{Context, Message};
use app_core::tokio::sync::oneshot;

/// 未绑定工作区就发 create/configure 的回执文案（design D5）。
///
/// 正常链路（Launcher → load → 用户操作）走不到; 真到了就是调用顺序 bug —
/// 以红条暴露, 不 panic、不静默丢弃。
const NO_BOUND_WORKSPACE: &str = "no workspace bound — load the workspace first";

/// 属主查找（池内, change solution-git-sync D1/D2 与 delete 同款）：
/// 遍历 git 项目的 worktree 层, canonicalize 匹配 → 属主 project root;
/// 找不到 → `None`（无此 worktree, 或 solution 关了 git 管理）。
///
/// change solution-multi-project D3: 一个 item 解 N project, 展平后逐个查。
async fn find_worktree_owner(items: &[SolutionItem], path: &std::path::Path) -> Option<PathBuf> {
    for desc in loader::expand_items(items) {
        if !desc.is_git {
            continue;
        }
        let Ok(entries) = crate::git::worktree::list_async(&desc.root).await else {
            continue;
        };
        let canon =
            |p: &std::path::Path| std::fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf());
        if entries.iter().any(|e| canon(&e.path) == canon(path)) {
            return Some(desc.root.clone());
        }
    }
    None
}

/// project root → 其 [`ProjectDesc`]（含逐根 `is_git` 解析）。
///
/// 服务端的 pull/push/create-worktree 都以 `project://<root>` 为目标，
/// 1 item 解 N project 后不能再按 item 整体比 —— 按 root 反查（D3）。
fn desc_for_root(items: &[SolutionItem], root: &std::path::Path) -> Option<ProjectDesc> {
    loader::expand_items(items)
        .into_iter()
        .find(|d| d.root == root)
}

/// merge 成功摘要（进 notice detail）: 取带语义的摘要行 ——
/// `Fast-forward`（ff 时首行是 `Updating a..b`, 摘要在次行）/
/// `Merge made by ...` / `Already up to date.`；无匹配退首个非空行。
fn merge_summary(out: &crate::git::GitOutput) -> String {
    let lines: Vec<&str> = out
        .stdout
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .collect();
    lines
        .iter()
        .find(|l| {
            l.starts_with("Fast-forward")
                || l.starts_with("Merge made")
                || l.starts_with("Already up to date")
        })
        .or_else(|| lines.first())
        .copied()
        .unwrap_or("已合并")
        .to_string()
}

/// 冲突详情（进 notice detail）: 提取 `Merge conflict in <file>` 文件
/// 列表 + 未完成合并引导; 提取不到 → 退 git 原话尾部。
fn conflict_detail(out: &crate::git::GitOutput) -> String {
    let combined = format!("{}{}", out.stdout, out.stderr);
    let files: Vec<&str> = combined
        .lines()
        .filter_map(|l| l.split("Merge conflict in ").nth(1))
        .map(|s| s.trim())
        .filter(|s| !s.is_empty())
        .collect();
    if files.is_empty() {
        let tail = crate::git::GitError::Failed {
            code: out.code,
            stderr: out.stderr.clone(),
        }
        .to_string();
        format!("合并冲突, 仓库处于未完成合并状态, 请解决后提交: {tail}")
    } else {
        format!(
            "合并冲突 — {}, 仓库处于未完成合并状态, 请解决后提交",
            files.join(", ")
        )
    }
}

/// 由 items 现算快照（自由函数：`snapshot` 与 `open_core` 共用）。
/// hierarchy 是唯一展开数据（solution-overview D1）；git worktree 列举
/// 经异步出口落阻塞池（spec: Git work does not delay other services）。
///
/// change solution-multi-project D3: 一个 item → N 个 project 行（顺序 =
/// `paths` 列表序）, 每行各自带 worktree 层。
async fn assemble_snapshot(items: &[SolutionItem]) -> TreeSnapshot {
    let mut nodes = Vec::with_capacity(items.len());
    for item in items {
        let mut projects = Vec::new();
        for desc in loader::expand_item(item) {
            let worktrees = WorkspaceService::worktree_layer(&desc).await;
            let actions = project_actions(&worktrees);
            projects.push(ProjectNode {
                desc,
                worktrees,
                actions,
            });
        }
        nodes.push(SolutionNode {
            item: item.clone(),
            projects: projects.into(),
            actions: solution_actions(item),
        });
    }
    let hierarchy: Arc<[SolutionNode]> = nodes.into();
    TreeSnapshot {
        solutions: items.to_vec().into(),
        hierarchy,
    }
}

/// 打开核（design D2）：marker 校验（probe）+ solutions 加载 + 快照装配
/// 串成一段。同步 fs 经 `spawn_blocking` 离载（不占 actor 执行流）；git
/// 列举在 `assemble_snapshot` 内已离载。失败只有结构化 reason，不携带
/// 部分树（spec）。probe 文案逐字对齐旧 `probe_open`。
async fn open_core(path: PathBuf) -> Result<(Vec<SolutionItem>, TreeSnapshot), OpError> {
    use crate::lifecycle::{MarkerStatus, marker_status};
    let p = path.clone();
    let probed = app_core::tokio::task::spawn_blocking(move || {
        if !p.is_dir() {
            return Err(format!("{} does not exist", p.display()));
        }
        match marker_status(&p) {
            MarkerStatus::Missing => Err(format!("{} has no workspace marker", p.display())),
            MarkerStatus::Corrupt(msg) => Err(msg),
            MarkerStatus::Valid(_) => Ok(()),
        }
    })
    .await
    .map_err(|e| OpError::Persist(format!("probe task failed: {e}")))?;
    if let Err(msg) = probed {
        return Err(OpError::Persist(msg));
    }
    let p = path.clone();
    let loaded = app_core::tokio::task::spawn_blocking(move || loader::load_items(&p))
        .await
        .map_err(|e| OpError::Persist(format!("load task failed: {e}")))?;
    let items = loaded.map_err(OpError::Load)?;
    let snap = assemble_snapshot(&items).await;
    Ok((items, snap))
}

/// 完成事件自投（create/delete 回环）：有 actor 信箱 → typed tell
/// （fail-fast 留痕）；纯核模式（测试）→ 落 `done_sink` 队列供测试喂
/// `on_git_op_done`。生产恒走前者（工厂注入 self_ref）。
fn deliver_self(
    me: Option<ActorRef<WorkspaceService>>,
    sink: Option<Arc<std::sync::Mutex<Vec<GitOpFinished>>>>,
    done: GitOpFinished,
) {
    if let Some(me) = me {
        // 满即短延时重投（asset 自投同款; git 完成是落地事实, 不可静默丢）
        if me.tell(GitOpDone(done.clone())).try_send().is_err() {
            app_core::log::warn!("workspace self-mailbox full; git completion retry in 5ms");
            app_core::tokio::spawn(async move {
                app_core::tokio::time::sleep(std::time::Duration::from_millis(5)).await;
                if me.tell(GitOpDone(done)).try_send().is_err() {
                    app_core::log::warn!(
                        "workspace self-mailbox still full; git completion dropped"
                    );
                }
            });
        }
    } else if let Some(sink) = sink {
        sink.lock().expect("done sink poisoned").push(done);
    }
}

/// 后台任务句柄（git offload 投放口；change `retire-router-vml` 5.1
/// 形状逐字保留）。
pub(crate) type TaskFuture =
    std::pin::Pin<Box<dyn std::future::Future<Output = ()> + Send + 'static>>;

/// workspace/solution 域服务 actor（信箱顺序执行流 = 唯一写者；同步簿记 +
/// 嵌入式回执）。
pub struct WorkspaceService {
    /// 状态单份（design D7）：solution items 的真值（视图经快照镜像读取）。
    items: Vec<SolutionItem>,
    /// 已绑定工作区的目录 — create/configure 落盘目标（design D5）。
    /// 由 `Open` **成功**时写入；失败不碰（spec: 失败不覆盖既有状态）。
    workspace_dir: Option<PathBuf>,
    /// 树变更/git 完成推口（watch 握手记录；单订阅者，对齐 AgentService）。
    subscriber: Option<Arc<dyn WorkspaceEvents>>,
    /// 自身强引用（offload 结果 fail-fast 自投回环用）。缺位 = 无 runtime
    /// 的纯核驱动（状态机测试）：offload 只起计数/捕获、不起任务。
    self_ref: Option<ActorRef<Self>>,
    /// 打开代际令牌（design D2）：`Open` 自增，`OpenDone` 比对——陈旧结果
    /// 不覆盖新状态，但仍回信调用方（VM 侧 gen 守卫丢弃）。
    open_seq: u64,
    /// 后台任务投放口（生产 = app_core::tokio::spawn；测试 = 捕获供 drive）。
    spawn: Arc<dyn Fn(TaskFuture) + Send + Sync>,
    /// 自投回环的测试缝（生产恒 `None`）：纯核模式（无 actor 信箱）下，
    /// create/delete 完成事件落此队列，测试取出喂 `on_git_op_done`。
    done_sink: Option<Arc<std::sync::Mutex<Vec<GitOpFinished>>>>,
    /// 观测计数：offload 起动次数（纯核模式下可见的"交接后台"证据）。
    #[cfg(test)]
    pub(crate) offload_spawned: std::sync::atomic::AtomicUsize,
    /// 测试门闩（确定性超时/积压用例）。
    #[cfg(test)]
    pub(crate) gate_rx: Option<oneshot::Receiver<()>>,
}

impl Default for WorkspaceService {
    fn default() -> Self {
        Self::new()
    }
}

impl WorkspaceService {
    /// 生产构造（app_core::tokio::spawn 投放口；self_ref 由工厂/裸起注入）。
    pub fn new() -> Self {
        Self {
            items: Vec::new(),
            workspace_dir: None,
            subscriber: None,
            self_ref: None,
            open_seq: 0,
            spawn: Arc::new(|fut| {
                app_core::tokio::spawn(fut);
            }),
            done_sink: None,
            #[cfg(test)]
            offload_spawned: std::sync::atomic::AtomicUsize::new(0),
            #[cfg(test)]
            gate_rx: None,
        }
    }

    /// 投放后台任务（git offload）。
    fn spawn_task(&self, fut: TaskFuture) {
        #[cfg(test)]
        {
            self.offload_spawned
                .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        }
        (self.spawn)(fut);
    }

    /// 推树变更（事件自带快照；无订阅者 = 无人收，不阻断 git）。
    fn emit(&self, snap: TreeSnapshot) {
        if let Some(vm) = &self.subscriber {
            vm.push_tree(TreeChanged(snap));
        }
    }

    /// 推 git 完成事件（notice 链路，无 corr）。
    fn emit_git(&self, done: GitOpFinished) {
        if let Some(vm) = &self.subscriber {
            vm.push_git(done);
        }
    }

    /// 由当前状态现算快照（spec: Asset registration flag gates project
    /// handoff —— `handoff` 只含注册开关开启的 solution 的 project;
    /// `tree` 为全量集, 注册关闭的项目仍属于 solution 的 project 集）。
    ///
    /// **`hierarchy` 是唯一展开数据**（change solution-overview D1）: 这里
    /// 只算嵌套结构, 平表与交树由 `TreeSnapshot::tree()` /
    /// `handoff()` 派生 — 不再在构造点手工维护两份投影。
    ///
    /// 节点上的 `actions` 由服务按 item 当前配置现算（design D3）—
    /// 描述符搭快照的车下传, 右键菜单因此零往返。
    pub async fn snapshot(&self) -> TreeSnapshot {
        assemble_snapshot(&self.items).await
    }

    /// 一个 project 的 worktree 层（hierarchy 第三层）：真源 = git
    /// `worktree list --porcelain`（spec: Worktree list comes from git
    /// metadata）。主仓自身条目（path == project root）滤掉；非 git
    /// 项目或 git 调用失败 → 空层（不阻断快照）。子进程走异步出口
    /// （阻塞池）—— 列表不占单 worker（change solution-git-offload D1）。
    ///
    /// change solution-multi-project D3: 入参改为**单个 project 描述**
    /// （一个 item 解 N project, 每根各查各的 worktree 层）。
    async fn worktree_layer(desc: &ProjectDesc) -> Arc<[WorktreeNode]> {
        if !desc.is_git {
            return Arc::from([]);
        }
        let Ok(entries) = crate::git::worktree::list_async(&desc.root).await else {
            return Arc::from([]);
        };
        let canon =
            |p: &std::path::Path| std::fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf());
        let root = canon(&desc.root);
        entries
            .into_iter()
            .filter(|e| canon(&e.path) != root) // 滤主仓自身
            .map(|e| WorktreeNode {
                path: e.path,
                branch: e.branch,
                actions: worktree_actions(),
            })
            .collect::<Vec<_>>()
            .into()
    }

    /// `Open`（design D2）：probe + load 合一。handler 不 await 阻塞活——
    /// offload 任务跑 [`open_core`]（marker 校验 + 加载 + 快照装配），完成
    /// 自投 [`OpenDone`]，在 [`Self::land_open`] 落地并回信。
    fn on_open(&mut self, path: PathBuf, reply: oneshot::Sender<OpResult>) {
        self.open_seq += 1;
        let seq = self.open_seq;
        let Some(me) = self.self_ref.clone() else {
            // 纯核模式（无 runtime/信箱，仅测试）：同步跑核 + 落地。
            #[cfg(test)]
            {
                let result = crate::testkit::block_on(open_core(path.clone()));
                self.land_open(seq, path, result, reply);
                return;
            }
            #[cfg(not(test))]
            panic!("workspace open without actor (factory must inject self_ref)");
        };
        let fut: TaskFuture = Box::pin(async move {
            let result = open_core(path.clone()).await;
            if me
                .tell(OpenDone {
                    seq,
                    path,
                    result,
                    reply,
                })
                .try_send()
                .is_err()
            {
                // 满即 fail-fast 留痕（落地事实不可静默丢；caller 死线点名）。
                app_core::log::warn!("workspace open-done mailbox full; dropped");
            }
        });
        self.spawn_task(fut);
    }

    /// `OpenDone` 落地（design D2 代际守卫）：陈旧 seq 不覆盖新状态，但仍
    /// 回信调用方（VM 侧 gen 守卫丢弃）。成功支绑定 + 状态更新同支，失败
    /// 支不碰（spec: 失败不覆盖既有状态、不缓存部分树）。
    fn land_open(
        &mut self,
        seq: u64,
        path: PathBuf,
        result: Result<(Vec<SolutionItem>, TreeSnapshot), OpError>,
        reply: oneshot::Sender<OpResult>,
    ) {
        match result {
            Err(e) => {
                let _ = reply.send(Err(e));
            }
            Ok((items, snap)) => {
                if seq == self.open_seq {
                    self.workspace_dir = Some(path);
                    let changed = items != self.items;
                    self.items = items;
                    if changed {
                        self.emit(snap.clone());
                    }
                }
                let _ = reply.send(Ok(snap));
            }
        }
    }

    /// `get_tree`：镜像补拉（无状态变更）。
    async fn on_get_tree(&self) -> TreeSnapshot {
        self.snapshot().await
    }

    /// 工作区级 skill 目录（change add-workspace-skills-injection D2）：
    /// 读已绑定工作区根，保留 `is_dir()` 且文件名忽略 ASCII 大小写等于
    /// `skills` 的条目，按文件名排序（argv 稳定）；未绑定/无命中/读失败
    /// 一律空列表不报错。fs 走阻塞池（与 `open_core` 同纪律）。
    async fn on_get_skill_dirs(&self) -> Vec<PathBuf> {
        let Some(root) = self.workspace_dir.clone() else {
            return Vec::new();
        };
        app_core::tokio::task::spawn_blocking(move || {
            let Ok(entries) = std::fs::read_dir(&root) else {
                return Vec::new();
            };
            let mut dirs: Vec<PathBuf> = entries
                .flatten()
                .filter(|e| {
                    e.file_name()
                        .to_str()
                        .is_some_and(|n| n.eq_ignore_ascii_case("skills"))
                })
                .filter(|e| e.path().is_dir())
                .map(|e| e.path())
                .collect();
            dirs.sort();
            dirs
        })
        .await
        .unwrap_or_default()
    }

    /// 操作 — **写入口单点**（design D6；OpCall 嵌入式回执 D3）。
    /// action_id 服务未声明 → 立即回 `UnknownAction`；node 格式坏 →
    /// 契约 bug（typed 通路以 `NoSuch`/`Git` 点名）。
    async fn on_op(&mut self, invoke: ActionInvoke, reply: oneshot::Sender<OpResult>) {
        match invoke.action_id.as_str() {
            ACTION_CREATE => self.on_create(&invoke, reply).await,
            ACTION_CONFIGURE => self.on_configure(&invoke, reply).await,
            ACTION_PULL | ACTION_PUSH => self.on_git_pull_push(&invoke, reply).await,
            ACTION_CREATE_WORKTREE => self.on_create_worktree(&invoke, reply).await,
            ACTION_DELETE_WORKTREE => self.on_delete_worktree(&invoke, reply).await,
            ACTION_SYNC_WORKTREE_FROM_PROJECT => {
                self.on_worktree_sync_from_project(&invoke, reply).await
            }
            ACTION_SYNC_PROJECT_FROM_WORKTREE => {
                self.on_project_sync_from_worktree(&invoke, reply).await
            }
            other => {
                let _ = reply.send(Err(OpError::UnknownAction(other.to_string())));
            }
        }
    }

    /// pull/push 门控（change solution-git-worktree 3.1, design D2）：
    /// 双门 —— is_git（解析产出, 同 snapshot 口径）留 handle 秒判
    /// （`.git` 探测 = fs metadata）；tracked-clean（大仓 `git status`
    /// 可达秒级）与执行一起挪进后台阻塞池（change solution-git-offload
    /// D2）：秒回 accepted（纯传输应答, 5s 内销账）, **拒绝与执行结果
    /// 走完成事件 notice** —— 执行好后再反馈, 仓库始终零改动。
    async fn on_git_pull_push(&mut self, invoke: &ActionInvoke, reply: oneshot::Sender<OpResult>) {
        // 目标单源 = node (project://<root>); 格式坏 = 契约 bug → reject
        let Some(root) = parse_project_node(invoke.node.as_deref()) else {
            return; // reply 丢弃 = typed 通路的 reject 等价 (调用方点名超时)
        };
        // 1 item 解 N project (change solution-multi-project D3): 按 root
        // 反查描述 (含逐根 is_git 解析), 不再拿 item 整体比
        let Some(desc) = desc_for_root(&self.items, root.as_path()) else {
            let _ = reply.send(Err(OpError::NoSuch(root)));
            return;
        };
        // 门1: is_git (非 git 项目 / solution 关了 git 管理 → 拒)
        if !desc.is_git {
            let _ = reply.send(Err(OpError::Git(format!(
                "{} 不是 git 管理的项目",
                root.display()
            ))));
            return;
        }
        // 门2 + 执行全在后台 (design D4 门到执行背靠背); 回执在 spawn
        // 之前同步发出, 顺序有保证 (design D1: 5s 内销账, 无死信)。
        let snap = self.snapshot().await;
        let _ = reply.send(Ok(snap));
        self.spawn_git_op(&root, invoke.action_id.as_str());
    }

    /// 后台跑「tracked-clean 门控 + pull/push」，完成发**无 corr** 的
    /// `KIND_GIT_OP_FINISHED`（design D1）：原 corr 已在 accepted 回执
    /// 销账, 带 corr 迟到 = 死信；事件直发 watch 订阅者（GUI pump 按
    /// action_id 出 notice）。
    ///
    /// **git 子进程全在阻塞池**（change solution-git-offload D1/D2）：
    /// 大仓 status 门控与网络 pull/push 都不得占单 worker —— 门控拒绝
    /// 与执行失败走同一条完成事件链路（spec: outcome SHALL surface as
    /// a notice）。**操作总是执行** —— 无订阅者只是事件无人收, 不得
    /// 反向阻断 git 本身。
    fn spawn_git_op(&self, root: &std::path::Path, action_id: &str) {
        let subscriber = self.subscriber.clone();
        let action_id = action_id.to_string();
        let target = root.display().to_string();
        let root = root.to_path_buf();
        let fut: TaskFuture = Box::pin(async move {
            // 门控 + 执行 = 同一后台任务背靠背 (design D4), 子进程各自
            // 经异步出口落阻塞池 —— 大仓 status 与网络 pull/push 都不占
            // 单 worker (D1/D2)
            // 门2: tracked-clean (脏 → 拒, 仓库零改动); 状态随事件回传
            // (solution-git-sync D4: 门判出/执行后的仓 → 行徽标)
            let clean = || {
                vec![RepoStatus {
                    path: target.clone(),
                    state: RepoState::Clean,
                }]
            };
            let (ok, detail, statuses) = match crate::git::is_tracked_clean_async(&root).await {
                Ok(false) => (
                    false,
                    format!("{target} 有未提交的 tracked 改动, 先提交再拉取/推送"),
                    vec![RepoStatus {
                        path: target.clone(),
                        state: RepoState::Dirty,
                    }],
                ),
                Err(e) => (false, e.to_string(), Vec::new()),
                Ok(true) => {
                    let args: &[&str] = if action_id == ACTION_PULL {
                        &["pull"]
                    } else {
                        &["push"]
                    };
                    match crate::git::run_ok_async(args, &root).await {
                        Ok(_) => (true, String::new(), clean()),
                        Err(e) => {
                            // pull 合并冲突 → Conflict（区别于门判的 Clean）
                            let st = if e.to_string().contains("CONFLICT") {
                                vec![RepoStatus {
                                    path: target.clone(),
                                    state: RepoState::Conflict,
                                }]
                            } else {
                                clean()
                            };
                            (false, e.to_string(), st) // stderr 尾部摘要 (design D6)
                        }
                    }
                }
            };
            let Some(vm) = subscriber else {
                return; // 无订阅者: 操作已完, 事件无人收
            };
            vm.push_git(GitOpFinished {
                action_id,
                target,
                ok,
                detail,
                statuses,
            });
        });
        self.spawn_task(fut);
    }

    /// `worktree.create`（4.1）：目标 = `project://<root>`，参数 =
    /// `CreateWorktreeReq{name}`；目录落**已绑定**工作区的
    /// `.balabala.worktrees/`（design D5 绑定复用 + D4 点前缀）。
    /// **真异步**（change solution-git-offload D3）：廉价校验（node/
    /// is_git/args/名字消毒/建目录）留 handle 秒拒；秒回 accepted
    /// （操作前快照），`worktree add` 在阻塞池跑，成功 → 完成事件回投
    /// 自己 → `TreeChanged`；失败 → 完成事件 notice（同 pull/push 链路）。
    async fn on_create_worktree(
        &mut self,
        invoke: &ActionInvoke,
        reply: oneshot::Sender<OpResult>,
    ) {
        let Some(root) = parse_project_node(invoke.node.as_deref()) else {
            return; // reply 丢弃 = typed 通路的 reject 等价 (调用方点名超时)
        };
        let Some(desc) = desc_for_root(&self.items, root.as_path()) else {
            let _ = reply.send(Err(OpError::NoSuch(root)));
            return;
        };
        if !desc.is_git {
            let _ = reply.send(Err(OpError::Git(format!(
                "{} 不是 git 管理的项目",
                root.display()
            ))));
            return;
        }
        // 参数: 缺失/类型不对 = 契约 bug → reject (同 on_create)
        let Some(req) = invoke
            .args
            .as_ref()
            .and_then(|a| a.downcast::<CreateWorktreeReq>())
        else {
            return; // reply 丢弃 = typed 通路的 reject 等价 (调用方点名超时)
        };
        // 名字消毒 = 纯 CPU → 留 handle 秒拒 (`..` 等非法名不等后台);
        // bg 的 `add` 会再消毒一次 (幂等, 同一份实现)。
        let sanitized = match crate::git::worktree::sanitize_name(&req.name) {
            Ok(s) => s,
            Err(e) => {
                let _ = reply.send(Err(OpError::Git(e.to_string())));
                return;
            }
        };
        // 目标目录单源 = 绑定工作区 (design D5, 同 create/configure)
        let Some(ws_dir) = self.workspace_dir.clone() else {
            let _ = reply.send(Err(OpError::Persist(NO_BOUND_WORKSPACE.into())));
            return;
        };
        let parent = ws_dir.join(WORKTREES_DIR);
        if let Err(e) = std::fs::create_dir_all(&parent) {
            let _ = reply.send(Err(OpError::Git(format!(
                "无法创建 {}: {e}",
                parent.display()
            ))));
            return;
        }
        // 归一到与 git 枚举同口径 (design D1): 树里 worktree 行的路径来自
        // git 自己的枚举 (realpath), 绑定 ws_dir 可能含 symlink — 不归一则
        // 新行徽标键与行路径对不上, 绿标永远落不到行上; Windows 的
        // canonicalize 带 `\\?\` 前缀, 过 strip_verbatim_prefix 与 on_create
        // 同款。归一失败兜底原文 (不劣于现状)。
        let parent = std::fs::canonicalize(&parent)
            .map(|p| loader::strip_verbatim_prefix(&p))
            .unwrap_or(parent);
        // 秒回 accepted = 操作前快照 (层级真变由完成后的 TreeChanged 送达)
        let snap = self.snapshot().await;
        let _ = reply.send(Ok(snap));
        let target = parent.join(&sanitized).display().to_string();
        let name = req.name.clone();
        let self_ref = self.self_ref.clone();
        let done_sink = self.done_sink.clone();
        let fut: TaskFuture = Box::pin(async move {
            // `worktree add` 经异步出口落阻塞池 (D1), 完成回投自己
            let outcome = crate::git::worktree::add_async(&root, &parent, &name).await;
            // 成功 → 新 worktree 检出即净, 回传其状态（徽标新行）; 失败 → 未定
            let (ok, detail, statuses) = match outcome {
                Ok(_) => (
                    true,
                    String::new(),
                    vec![RepoStatus {
                        path: target.clone(),
                        state: RepoState::Clean,
                    }],
                ),
                Err(e) => (false, e.to_string(), Vec::new()),
            };
            let done = GitOpFinished {
                action_id: ACTION_CREATE_WORKTREE.to_string(),
                target,
                ok,
                detail,
                statuses,
            };
            deliver_self(self_ref, done_sink, done);
        });
        self.spawn_task(fut);
    }

    /// `worktree.delete`（4.2）：node = worktree 裸路径（workspace-overview
    /// D2: worktree 行用裸路径）。**服务端只跑 git 自己的门** ——
    /// `worktree remove` 无 `--force`，git 内置 `check_clean_worktree`
    /// 当裁判（design D2：先查后删原子, 脏则零字节不动）。会话门在校验1
    /// 归 view（design D3 路线 A）。**真异步**（change
    /// solution-git-offload D3）：秒回 accepted（操作前快照），属主查找
    /// 与 remove 都在阻塞池；成功 → `TreeChanged`，失败/无此 worktree →
    /// 完成事件 notice。
    async fn on_delete_worktree(
        &mut self,
        invoke: &ActionInvoke,
        reply: oneshot::Sender<OpResult>,
    ) {
        // 裸路径节点 (无前缀): 缺失 = 契约 bug → reject
        let Some(path) = invoke.node.as_deref().map(std::path::PathBuf::from) else {
            return; // reply 丢弃 = typed 通路的 reject 等价 (调用方点名超时)
        };
        // 秒回 accepted = 操作前快照 (删除成功由 TreeChanged 送达)
        let snap = self.snapshot().await;
        let _ = reply.send(Ok(snap));
        // 属主查找 = `git worktree list` 子进程 → 经异步出口落阻塞池
        // (D1); items 克隆随任务走 (单线程状态纪律: 快照仍在 handle
        // 重建)。
        let items = self.items.clone();
        let self_ref = self.self_ref.clone();
        let done_sink = self.done_sink.clone();
        let fut: TaskFuture = Box::pin(async move {
            let mut owner: Option<std::path::PathBuf> = None;
            for desc in loader::expand_items(&items) {
                if !desc.is_git {
                    continue;
                }
                let Ok(entries) = crate::git::worktree::list_async(&desc.root).await else {
                    continue;
                };
                let canon = |p: &std::path::Path| {
                    std::fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf())
                };
                if entries.iter().any(|e| canon(&e.path) == canon(&path)) {
                    owner = Some(desc.root.clone());
                    break;
                }
            }
            let outcome = match owner {
                Some(repo_root) => crate::git::worktree::remove_async(&repo_root, &path).await,
                None => Err(crate::git::GitError::Failed {
                    code: -1,
                    stderr: format!("no such worktree: {}", path.display()),
                }),
            };
            let (ok, detail, statuses) = match outcome {
                // 仓已删 → 无处徽标; 拒 → **不回传状态** —— git 删除门
                // 计 untracked, 与 tracked-clean 口径不一致, 重推导会错判
                // （拒绝原话已直达 notice, 徽标非 spec 要求）
                Ok(()) => (true, String::new(), Vec::new()),
                Err(e) => (false, e.to_string(), Vec::new()),
            };
            let done = GitOpFinished {
                action_id: ACTION_DELETE_WORKTREE.to_string(),
                target: path.display().to_string(),
                ok,
                detail,
                statuses,
            };
            deliver_self(self_ref, done_sink, done);
        });
        self.spawn_task(fut);
    }

    /// `worktree.sync_from_project`（change solution-git-sync D1）：node =
    /// worktree 裸路径。把 project 当前 HEAD 合入该 worktree —— **真合并**
    /// （可冲突）。门只看 worktree 侧 tracked-clean（合并动的是 worktree
    /// 的树, project 工作树不被改写 → 不门）。形态同 offload 后的 delete：
    /// handle 仅节点格式检查 → 秒回 accepted → 池内属主查找/门/merge →
    /// `KIND_GIT_OP_FINISHED` 直发订阅者（层级不变, 无 TreeChanged）。
    async fn on_worktree_sync_from_project(
        &mut self,
        invoke: &ActionInvoke,
        reply: oneshot::Sender<OpResult>,
    ) {
        let Some(path) = invoke.node.as_deref().map(PathBuf::from) else {
            return; // reply 丢弃 = typed 通路的 reject 等价 (调用方点名超时)
        };
        let snap = self.snapshot().await;
        let _ = reply.send(Ok(snap));
        let items = self.items.clone();
        let subscriber = self.subscriber.clone();
        let target = path.display().to_string();
        let fut: TaskFuture = Box::pin(async move {
            let (ok, detail, statuses): (bool, String, Vec<RepoStatus>) = async {
                let Some(repo_root) = find_worktree_owner(&items, &path).await else {
                    return (false, format!("no such worktree: {target}"), Vec::new());
                };
                // 门: worktree tracked-clean（拒绝 → 该行徽标 Dirty）
                match crate::git::is_tracked_clean_async(&path).await {
                    Ok(false) => {
                        return (
                            false,
                            format!("{target} 有未提交的 tracked 改动, 先提交再同步"),
                            vec![RepoStatus {
                                path: target.clone(),
                                state: RepoState::Dirty,
                            }],
                        );
                    }
                    Err(e) => return (false, e.to_string(), Vec::new()),
                    Ok(true) => {}
                }
                // project HEAD → merge 入 worktree（真合并, 可冲突）
                let sha = match crate::git::head_sha(&repo_root).await {
                    Ok(sha) => sha,
                    Err(e) => return (false, e.to_string(), Vec::new()),
                };
                let out = match crate::git::merge(&path, &sha, false).await {
                    Ok(out) => out,
                    Err(e) => return (false, e.to_string(), Vec::new()),
                };
                if out.code == 0 {
                    (
                        true,
                        merge_summary(&out),
                        vec![RepoStatus {
                            path: target.clone(),
                            state: RepoState::Clean,
                        }],
                    )
                } else if format!("{}{}", out.stdout, out.stderr).contains("CONFLICT") {
                    (
                        false,
                        conflict_detail(&out),
                        vec![RepoStatus {
                            path: target.clone(),
                            state: RepoState::Conflict,
                        }],
                    )
                } else {
                    (
                        false,
                        crate::git::GitError::Failed {
                            code: out.code,
                            stderr: out.stderr,
                        }
                        .to_string(),
                        Vec::new(),
                    )
                }
            }
            .await;
            let Some(vm) = subscriber else {
                return; // 无订阅者: 操作已完, 事件无人收
            };
            vm.push_git(GitOpFinished {
                action_id: ACTION_SYNC_WORKTREE_FROM_PROJECT.to_string(),
                target,
                ok,
                detail,
                statuses,
            });
        });
        self.spawn_task(fut);
    }

    /// `project.sync_from_worktree`（change solution-git-sync D2）：node =
    /// worktree 裸路径（子菜单 child 回传）。把 worktree HEAD **快进**回
    /// project —— 四门定序（design D1）：project 脏 → wt 脏 → 不含 →
    /// 领先=0，全过才 `merge --ff-only`（contains+ahead 已保证快进,
    /// `--ff-only` 防 HEAD 竞动时静默造 merge commit）。两仓状态随完成
    /// 事件回传（design D4）；层级不变 → 直发订阅者, 无 TreeChanged。
    async fn on_project_sync_from_worktree(
        &mut self,
        invoke: &ActionInvoke,
        reply: oneshot::Sender<OpResult>,
    ) {
        let Some(path) = invoke.node.as_deref().map(PathBuf::from) else {
            return; // reply 丢弃 = typed 通路的 reject 等价 (调用方点名超时)
        };
        let snap = self.snapshot().await;
        let _ = reply.send(Ok(snap));
        let items = self.items.clone();
        let subscriber = self.subscriber.clone();
        let action_id = ACTION_SYNC_PROJECT_FROM_WORKTREE.to_string();
        let fut: TaskFuture = Box::pin(async move {
            let owner = find_worktree_owner(&items, &path).await;
            // notice 展示目标: 属主 project root; 无属主 → 退 worktree 路径
            let target = owner
                .as_ref()
                .map(|r| r.display().to_string())
                .unwrap_or_else(|| path.display().to_string());
            let (ok, detail, statuses): (bool, String, Vec<RepoStatus>) = async {
                let Some(repo_root) = owner else {
                    return (
                        false,
                        format!("no such worktree: {}", path.display()),
                        Vec::new(),
                    );
                };
                // 门1: project tracked-clean（拒绝 → project 行徽标 Dirty）
                match crate::git::is_tracked_clean_async(&repo_root).await {
                    Ok(false) => {
                        let msg = format!(
                            "{} 有未提交的 tracked 改动, 先提交再同步",
                            repo_root.display()
                        );
                        return (
                            false,
                            msg,
                            vec![RepoStatus {
                                path: repo_root.display().to_string(),
                                state: RepoState::Dirty,
                            }],
                        );
                    }
                    Err(e) => return (false, e.to_string(), Vec::new()),
                    Ok(true) => {}
                }
                // 门2: worktree tracked-clean（拒绝 → wt 行徽标 Dirty）
                match crate::git::is_tracked_clean_async(&path).await {
                    Ok(false) => {
                        let msg =
                            format!("{} 有未提交的 tracked 改动, 先提交再同步", path.display());
                        return (
                            false,
                            msg,
                            vec![
                                RepoStatus {
                                    path: repo_root.display().to_string(),
                                    state: RepoState::Clean,
                                },
                                RepoStatus {
                                    path: path.display().to_string(),
                                    state: RepoState::Dirty,
                                },
                            ],
                        );
                    }
                    Err(e) => return (false, e.to_string(), Vec::new()),
                    Ok(true) => {}
                }
                // 双门已过: 后续逻辑类拒绝也回传这对 Clean 状态
                let clean_both = vec![
                    RepoStatus {
                        path: repo_root.display().to_string(),
                        state: RepoState::Clean,
                    },
                    RepoStatus {
                        path: path.display().to_string(),
                        state: RepoState::Clean,
                    },
                ];
                // 两侧 HEAD
                let p_head = match crate::git::head_sha(&repo_root).await {
                    Ok(s) => s,
                    Err(e) => return (false, e.to_string(), clean_both),
                };
                let w_head = match crate::git::head_sha(&path).await {
                    Ok(s) => s,
                    Err(e) => return (false, e.to_string(), clean_both),
                };
                // 门3: wt 包含 project HEAD（不分叉/未落后 → 指回 D1）
                match crate::git::is_ancestor(&p_head, &w_head, &repo_root).await {
                    Ok(false) => {
                        return (
                            false,
                            "worktree 未包含 Project 最新提交, 先在 worktree 同步 Project 代码"
                                .to_string(),
                            clean_both,
                        );
                    }
                    Err(e) => return (false, e.to_string(), clean_both),
                    Ok(true) => {}
                }
                // 门4: 领先 >=1（相等 = 无操作）
                match crate::git::ahead_count(&p_head, &w_head, &repo_root).await {
                    Ok(0) => {
                        return (
                            false,
                            "worktree 与 Project 同步点一致, 无可同步的新提交".to_string(),
                            clean_both,
                        );
                    }
                    Ok(_) => {}
                    Err(e) => return (false, e.to_string(), clean_both),
                }
                // 执行: ff-only 快进
                match crate::git::merge(&repo_root, &w_head, true).await {
                    Err(e) => (false, e.to_string(), clean_both),
                    Ok(out) if out.code == 0 => (true, merge_summary(&out), clean_both),
                    Ok(out) => (
                        false,
                        crate::git::GitError::Failed {
                            code: out.code,
                            stderr: out.stderr,
                        }
                        .to_string(),
                        clean_both,
                    ),
                }
            }
            .await;
            let Some(vm) = subscriber else {
                return; // 无订阅者: 操作已完, 事件无人收
            };
            vm.push_git(GitOpFinished {
                action_id,
                target,
                ok,
                detail,
                statuses,
            });
        });
        self.spawn_task(fut);
    }

    /// 后台完成事件回投自己后的落地（create/delete 专用；pull/push 直发
    /// 推口不经此路）：成功 → 重建快照发 `TreeChanged`（层级真变），
    /// 然后把完成事件转发推口（notice 链路, 无 corr）。
    async fn on_git_op_done(&mut self, done: GitOpFinished) {
        let stateful = done.ok
            && (done.action_id == ACTION_CREATE_WORKTREE
                || done.action_id == ACTION_DELETE_WORKTREE);
        if stateful && self.subscriber.is_some() {
            // 层级真变 → TreeChanged（快照现算在 handler 内 await，
            // git 列举已离载阻塞池，不阻塞其他消息）。
            let snap = self.snapshot().await;
            self.emit(snap);
        }
        self.emit_git(done);
    }

    /// `create`：append simple item + 落盘。幂等（spec: Create idempotent）：
    /// 同 `name` 已存在 → 原样回执、不重复（change solution-multi-project
    /// D2: 身份键 = name）。写失败 → `Persist` 红条回执 + **内存变更保留**
    /// + 树变更照发（workspace-management 契约）。
    async fn on_create(&mut self, invoke: &ActionInvoke, reply: oneshot::Sender<OpResult>) {
        // 参数在 `args` 里 — 视图构造 typed args (design D6, 与 2.5 同形);
        // 缺失或类型不对 = 契约 bug → reject (`TypeMismatch` 同类)。
        let Some(create_req) = invoke.args.as_ref().and_then(|a| a.downcast::<CreateReq>()) else {
            return; // reply 丢弃 = typed 通路的 reject 等价 (调用方点名超时)
        };
        // 路径归一 (fix-windows-test-baseline C): canonicalize 的 `\\?\`
        // 前缀不进 no-op 比对、不落盘 —— 与 load 侧同一 helper, 两侧同形
        // （旧带前缀条目归一后与 plain 入参比对相等 → 不重复）。
        // **逐元素**（D1: 一个 item N 个 path）。
        let paths: Vec<PathBuf> = create_req
            .paths
            .iter()
            .map(|p| loader::strip_verbatim_prefix(p))
            .collect();
        if valid_checker::create_is_noop(&self.items, &create_req.name) {
            // 幂等 no-op (spec: Re-adding an existing solution changes
            // nothing): 不写盘、不发树变更、原样回执
            let snap = self.snapshot().await;
            let _ = reply.send(Ok(snap));
            return;
        }
        // 写入前自检: 新文件必须能通过下次载入的梯子 (否则 create 完
        // 下次开区就败) —— 非空 / 列表内无重 / 不与既有成员撞。
        if let Err(e) = loader::check_new_paths(&self.items, &paths) {
            let _ = reply.send(Err(OpError::Load(e)));
            return;
        }
        // 未绑定工作区 (load 从未成功) → 无处落盘; **先查再改内存**,
        // 不留“内存已改但没落盘”的半吊子状态 (design D5)。
        let Some(ws_dir) = self.workspace_dir.clone() else {
            let _ = reply.send(Err(OpError::Persist(NO_BOUND_WORKSPACE.into())));
            return;
        };
        self.items.push(SolutionItem::Simple {
            name: create_req.name.clone(),
            paths,
            // 请求值原样落地, `None` = 未指定 → enabled (design D1, 与
            // 文件缺省口径一致)
            register_to_asset_manager: create_req.register_to_asset_manager.unwrap_or(true),
            git_enabled: create_req.git_enabled.unwrap_or(true),
        });
        let snap = self.snapshot().await;
        match loader::save_items(&ws_dir, &self.items) {
            Ok(()) => {
                let _ = reply.send(Ok(snap.clone()));
                self.emit(snap);
            }
            Err(e) => {
                let _ = reply.send(Err(OpError::Persist(e)));
                self.emit(snap);
            }
        }
    }

    /// `configure`：改配置项（None = 不改）。同值重放 = no-op（spec:
    /// Configure idempotent —— 无写盘、无树变更、不 re-trigger handoff）。
    /// 写失败语义同 create（内存保留 + 红条）。
    async fn on_configure(&mut self, invoke: &ActionInvoke, reply: oneshot::Sender<OpResult>) {
        // 目标单源 = `node` (design D4): 格式坏 = 契约 bug → reject;
        // 前缀对但无此 solution → 用户可见红条 `NoSuch`。
        let Some(target) = parse_solution_node(invoke.node.as_deref()) else {
            return; // reply 丢弃 = typed 通路的 reject 等价 (调用方点名超时)
        };
        if !self.items.iter().any(|i| i.name() == target) {
            let _ = reply.send(Err(OpError::NoSuch(PathBuf::from(&target))));
            return;
        }
        let Some(cfg) = invoke
            .args
            .as_ref()
            .and_then(|a| a.downcast::<ConfigureReq>())
        else {
            return; // reply 丢弃 = typed 通路的 reject 等价 (调用方点名超时)
        };
        // 三面值直读 payload（change solution-config-panel D4）: `None` =
        // 未指定 → 该字段不改; 服务端不再按 action_id 挑字段。
        // `paths: Some(list)` = 成员整表按值替换 (change solution-multi-project D5)。
        let (register, git, paths) = (
            cfg.register_to_asset_manager,
            cfg.git_enabled,
            cfg.paths.as_deref().map(|list| {
                list.iter()
                    .map(|p| loader::strip_verbatim_prefix(p))
                    .collect::<Vec<_>>()
            }),
        );
        let paths = paths.as_deref();
        if valid_checker::configure_is_noop(&self.items, &target, register, git, paths) {
            // 幂等 no-op: 状态/文件/交树均不变 (spec), 不发树变更
            let snap = self.snapshot().await;
            let _ = reply.send(Ok(snap));
            return;
        }
        // 未绑定 → 无处落盘; **先查再改内存** (同 on_create)。
        let Some(ws_dir) = self.workspace_dir.clone() else {
            let _ = reply.send(Err(OpError::Persist(NO_BOUND_WORKSPACE.into())));
            return;
        };
        // 成员整表替换的写入前自检 (同 create): 非空 / 列表内无重 /
        // 不与**其他** solution 的成员撞 (自己保留的成员不计 —— 它们本
        // 就在既有表里, 换序/删行不误报)。不过 → 不改内存不落盘。
        if let Some(list) = paths {
            let others: Vec<SolutionItem> = self
                .items
                .iter()
                .filter(|i| i.name() != target)
                .cloned()
                .collect();
            if let Err(e) = loader::check_new_paths(&others, list) {
                let _ = reply.send(Err(OpError::Load(e)));
                return;
            }
        }
        for item in &mut self.items {
            if item.name() != target {
                continue;
            }
            if let Some(v) = register {
                item.set_register_to_asset_manager(v);
            }
            if let Some(v) = git {
                item.set_git_enabled(v);
            }
            if let Some(list) = paths {
                // 整表按值替换, 顺序即请求顺序 (D5)
                item.set_paths(list.to_vec());
            }
        }
        let snap = self.snapshot().await;
        match loader::save_items(&ws_dir, &self.items) {
            Ok(()) => {
                let _ = reply.send(Ok(snap.clone()));
                self.emit(snap);
            }
            Err(e) => {
                let _ = reply.send(Err(OpError::Persist(e)));
                self.emit(snap);
            }
        }
    }

    /// `watch`：树变更订阅握手（typed 推口取代信封 `from` 身份）；首次
    /// 订阅即推全量快照（GUI 镜像冷启动零回程，对齐 `AgentService`）。
    async fn on_watch(&mut self, vm: Arc<dyn WorkspaceEvents>) {
        self.subscriber = Some(vm);
        let snap = self.snapshot().await;
        self.emit(snap);
    }
}

// ---------------- Actor + typed 消息（design D1/D4） ----------------

impl Actor for WorkspaceService {
    type Args = Self;
    type Error = Infallible;

    // 无外部依赖要拉起；裸 on_start 直通（无 supervision 链, D11）
    async fn on_start(args: Self::Args, me: ActorRef<Self>) -> Result<Self, Self::Error> {
        let mut args = args;
        args.self_ref = Some(me);
        Ok(args)
    }
}

impl Message<Open> for WorkspaceService {
    type Reply = ();
    async fn handle(&mut self, msg: Open, _ctx: &mut Context<Self, Self::Reply>) -> Self::Reply {
        self.on_open(msg.path, msg.reply);
    }
}

impl Message<OpenDone> for WorkspaceService {
    type Reply = ();
    async fn handle(
        &mut self,
        msg: OpenDone,
        _ctx: &mut Context<Self, Self::Reply>,
    ) -> Self::Reply {
        self.land_open(msg.seq, msg.path, msg.result, msg.reply);
    }
}

impl Message<OpCall> for WorkspaceService {
    type Reply = ();
    async fn handle(&mut self, msg: OpCall, _ctx: &mut Context<Self, Self::Reply>) -> Self::Reply {
        self.on_op(msg.invoke, msg.reply).await;
    }
}

impl Message<GetTree> for WorkspaceService {
    type Reply = OpResult;
    async fn handle(
        &mut self,
        _msg: GetTree,
        _ctx: &mut Context<Self, Self::Reply>,
    ) -> Self::Reply {
        Ok(self.on_get_tree().await)
    }
}

impl Message<GetSkillDirs> for WorkspaceService {
    type Reply = Vec<PathBuf>;
    async fn handle(
        &mut self,
        _msg: GetSkillDirs,
        _ctx: &mut Context<Self, Self::Reply>,
    ) -> Self::Reply {
        self.on_get_skill_dirs().await
    }
}

impl Message<WatchReq> for WorkspaceService {
    type Reply = ();
    async fn handle(
        &mut self,
        msg: WatchReq,
        _ctx: &mut Context<Self, Self::Reply>,
    ) -> Self::Reply {
        self.on_watch(msg.vm).await;
    }
}

impl Message<GitOpDone> for WorkspaceService {
    type Reply = ();
    async fn handle(
        &mut self,
        msg: GitOpDone,
        _ctx: &mut Context<Self, Self::Reply>,
    ) -> Self::Reply {
        self.on_git_op_done(msg.0).await;
    }
}

#[cfg(test)]
#[derive(Clone)]
pub(crate) struct Gate;

#[cfg(test)]
impl Message<Gate> for WorkspaceService {
    type Reply = ();
    async fn handle(&mut self, _msg: Gate, _ctx: &mut Context<Self, Self::Reply>) -> Self::Reply {
        if let Some(rx) = self.gate_rx.take() {
            let _ = rx.await; // park 住执行流, 制造真实积压
        }
    }
}

/// 直起（change `retire-router-vml` design D2）：唯一起动面。
///
/// - 有界信箱 `PreparedActor` + 裸 `handle.spawn`（无 supervision 链 ⇒
///   自动 restart 结构上不存在 —— 与工厂同款纪律, D3）；
/// - **crash 监视随 spawn 走**：`Panicked`/任务级 panic → `app_core::log::error`
///   留痕 + `on_crash()` 回调（登记件落 `error` —— **只上报不拉起**, D4）；
///   正常停止（kill/stop）与运行时取消（关窗）零动作；
/// - 装载期句柄登记（`messaging.attach_actor`）随装配换代退役（D5）——
///   调用方（bootstrap）直持返回的 `ActorRef` 注入 VM。
pub fn spawn_service(
    handle: &app_core::tokio::runtime::Handle,
    on_crash: impl FnOnce() + Send + 'static,
) -> Result<ActorRef<WorkspaceService>, String> {
    let pair = mailbox::bounded::<WorkspaceService>(SERVICE_MAILBOX_BOUND);
    let prepared = PreparedActor::new(pair);
    let actor_ref = prepared.actor_ref().clone();
    let actor = WorkspaceService {
        self_ref: Some(actor_ref.clone()),
        ..WorkspaceService::new()
    };
    handle.spawn(async move {
        let outcome = match prepared.run(actor).await {
            Ok((_, ActorStopReason::Panicked(err))) => Some(err),
            Err(err) if err.is_panic() => Some(err),
            _ => None, // 正常停 (kill/stop) / 运行时取消 (关窗) —— 零动作
        };
        if let Some(err) = outcome {
            let detail = err
                .with_str(str::to_string)
                .unwrap_or_else(|| format!("actor stopped: {:?}", err.reason()));
            app_core::log::error!("workspace actor 异常终止: {detail}"); // 日志留痕 (spec: Crash)
            on_crash(); // 登记件落 error —— 只上报不拉起 (D4)
        }
    });
    Ok(actor_ref)
}

/// 操作 ask 截止（对齐旧 `DEFAULT_CALL_TIMEOUT = 5s` —— 调用方持死线，
/// 超时点名回显）。
pub const OP_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(5);

/// actor 信箱容量（design D4：容量即失败边界 —— 满即 fail-fast, 不背压）。
pub const SERVICE_MAILBOX_BOUND: usize = 64;

/// 裸起已接线自身引用的服务 actor（`vm` 侧集成用例专用 —— asset
/// `spawn_bridged` 同款；须在 tokio 上下文内调用）。
#[cfg(test)]
pub(crate) fn spawn_bridged_service() -> ActorRef<WorkspaceService> {
    let pair = mailbox::bounded::<WorkspaceService>(SERVICE_MAILBOX_BOUND);
    let prepared = PreparedActor::new(pair);
    let me = prepared.actor_ref().clone();
    let svc = WorkspaceService {
        self_ref: Some(me.clone()),
        ..WorkspaceService::new()
    };
    let _join = prepared.spawn(svc);
    me
}

/// 门闩 + 自选信箱容量的裸起（自投重投用例: 首条 `Gate` park 住执行流,
/// 制造真实积压 —— asset `spawn_bridged_gated` 同款）。
#[cfg(test)]
pub(crate) fn spawn_bridged_gated(
    bound: usize,
) -> (ActorRef<WorkspaceService>, oneshot::Sender<()>) {
    let (tx, rx) = oneshot::channel();
    let pair = mailbox::bounded::<WorkspaceService>(bound);
    let prepared = PreparedActor::new(pair);
    let me = prepared.actor_ref().clone();
    let svc = WorkspaceService {
        self_ref: Some(me.clone()),
        gate_rx: Some(rx),
        ..WorkspaceService::new()
    };
    let _join = prepared.spawn(svc);
    (me, tx)
}

#[cfg(test)]
mod skills_tests;
#[cfg(test)]
mod tests;

/// `WorkspaceServicePort` 适配器（core 端口 trait ← kameo actor 句柄）。
#[derive(Clone)]
pub struct WorkspaceServiceAdapter(pub ActorRef<WorkspaceService>);

impl app_core::contract::workspace::WorkspaceServicePort for WorkspaceServiceAdapter {
    fn open(
        &self,
        path: PathBuf,
    ) -> app_core::contract::PortFuture<app_core::contract::workspace::OpResult> {
        let svc = self.0.clone();
        Box::pin(async move {
            let (tx, rx) = app_core::tokio::sync::oneshot::channel();
            if svc.tell(Open { path, reply: tx }).try_send().is_err() {
                return Err(app_core::contract::workspace::OpError::Persist(
                    "workspace service unreachable".into(),
                ));
            }
            rx.await.unwrap_or_else(|_| {
                Err(app_core::contract::workspace::OpError::Persist(
                    "open reply channel closed".into(),
                ))
            })
        })
    }
    fn call(
        &self,
        invoke: app_core::contract::workspace::ActionInvoke,
    ) -> app_core::contract::PortFuture<app_core::contract::workspace::OpResult> {
        let svc = self.0.clone();
        Box::pin(async move {
            let (tx, rx) = app_core::tokio::sync::oneshot::channel();
            if svc.tell(OpCall { invoke, reply: tx }).try_send().is_err() {
                return Err(app_core::contract::workspace::OpError::Persist(
                    "workspace service unreachable".into(),
                ));
            }
            rx.await.unwrap_or_else(|_| {
                Err(app_core::contract::workspace::OpError::Persist(
                    "op reply channel closed".into(),
                ))
            })
        })
    }
    fn get_tree(&self) -> app_core::contract::PortFuture<app_core::contract::workspace::OpResult> {
        let svc = self.0.clone();
        Box::pin(async move {
            match svc.ask(GetTree).await {
                Ok(result) => Ok(result),
                Err(err) => Err(app_core::contract::workspace::OpError::Persist(format!(
                    "ask failed: {err}"
                ))),
            }
        })
    }
}

/// `WorkspaceSkillsPort` 适配器（change add-workspace-skills-injection D2）：
/// 不可达/回执丢失折为空列表（skill 注入失败不得阻断建会话）。
#[derive(Clone)]
pub struct WorkspaceSkillsAdapter(pub ActorRef<WorkspaceService>);

impl app_core::contract::workspace::WorkspaceSkillsPort for WorkspaceSkillsAdapter {
    fn skill_dirs(&self) -> app_core::contract::PortFuture<Vec<PathBuf>> {
        let svc = self.0.clone();
        Box::pin(async move {
            match svc.ask(GetSkillDirs).await {
                Ok(dirs) => dirs,
                Err(err) => {
                    app_core::log::warn!("workspace skills: 查询失败（本次不注入 skill）: {err}");
                    Vec::new()
                }
            }
        })
    }
}
