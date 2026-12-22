//! `workspace` 域契约（阶段 A 迁移）：solutions 配置/树/快照/错误词汇 +
//! 视图数据（`WsView`/`WorkspaceSnapshot`）+ 端口 trait + `Effect`。

use std::any::Any;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

use crate::vocab::payload::Payload;
use crate::vocab::{SessionId, SessionStatus, SessionView};
pub use crate::vocab::{
    ActionChild, ActionDesc, ExecutedBy, PROJECT_NODE_PREFIX, parse_project_node, project_node_id,
};

use super::PortFuture;

// ---------- 配置与数据出口 ----------

/// 配置项缺省 = enabled（spec: legacy item without flags loads with
/// unchanged behavior — 旧文件缺字段时行为与迁移前一致）。
/// `pub(crate)`：loader 的 raw DTO 同用一份缺省（两侧不漂移）。
pub fn enabled_by_default() -> bool {
    true
}

/// 配置中的一个 solution item（文件契约，serde；spec: Solution
/// configuration file）。
///
/// 未知 `type` 在解析阶段被拒（spec: Solution load failures —— 归
/// [`LoadError::UnknownType`]）。**legacy 形态不进本类型**：单值 `path`
/// 与缺 `name` 由 `loader::parse_item` 的 raw DTO 吸收（design D1），
/// 落盘一律写本形态（文件懒收敛）。
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(tag = "type", rename_all = "lowercase")]
pub enum SolutionItem {
    /// v1 唯一类型: 一个 `name`（solution 身份） + N 个目录路径（每路径
    /// 一个 Project，change solution-multi-project design D1）。
    Simple {
        /// solution 的身份键（唯一; 重复归 [`LoadError::DuplicateName`]）。
        name: String,
        /// project 根目录列表（顺序 = 树内 project 行顺序）。
        paths: Vec<PathBuf>,
        /// 是否把该 solution 的 project 注册到资产侧（缺失 = true）。
        #[serde(default = "enabled_by_default")]
        register_to_asset_manager: bool,
        /// 是否启用 git 管理（口子；参与 `is_git` 解析，缺失 = true）。
        #[serde(default = "enabled_by_default")]
        git_enabled: bool,
    },
}

impl SolutionItem {
    /// solution 的身份（文件键 + `solution://<name>` 节点 id 的源）——
    /// change solution-multi-project D2：path 退为成员资格, 不再是身份。
    pub fn name(&self) -> &str {
        match self {
            SolutionItem::Simple { name, .. } => name,
        }
    }

    /// 该 solution 的 project 根目录列表（顺序即树内顺序）。
    pub fn paths(&self) -> &[PathBuf] {
        match self {
            SolutionItem::Simple { paths, .. } => paths,
        }
    }

    /// 整表替换成员列表（configure 的 `Some(list)` 臂, design D5）。
    pub fn set_paths(&mut self, new_paths: Vec<PathBuf>) {
        match self {
            SolutionItem::Simple { paths, .. } => *paths = new_paths,
        }
    }

    /// 类型标记（serde `type` 字段同值）—— 视图用它区分 solution 行与
    /// 下方同名 project 行（change solution-overview D2: v1 两者 path
    /// 相同, label 会一模一样, 类型标记是唯一视觉区分）。
    pub fn type_name(&self) -> &'static str {
        match self {
            SolutionItem::Simple { .. } => "simple",
        }
    }

    /// 资产注册开关（spec: Asset registration flag gates project handoff）。
    pub fn register_to_asset_manager(&self) -> bool {
        match self {
            SolutionItem::Simple {
                register_to_asset_manager,
                ..
            } => *register_to_asset_manager,
        }
    }

    /// git 管理开关（spec: Git-managed resolution combines root and solution）。
    pub fn git_enabled(&self) -> bool {
        match self {
            SolutionItem::Simple { git_enabled, .. } => *git_enabled,
        }
    }

    /// 写入资产注册开关（configure 链路）。
    pub fn set_register_to_asset_manager(&mut self, v: bool) {
        match self {
            SolutionItem::Simple {
                register_to_asset_manager,
                ..
            } => *register_to_asset_manager = v,
        }
    }

    /// 写入 git 管理开关（configure 链路）。
    pub fn set_git_enabled(&mut self, v: bool) {
        match self {
            SolutionItem::Simple { git_enabled, .. } => *git_enabled = v,
        }
    }
}

/// Project 描述——**交树粒度 = Project 层**（design D2）：无 module/资产概念，
/// `is_git` 为解析产出（root 是 git 目录 AND solution.git_enabled，spec:
/// Git-managed resolution）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProjectDesc {
    pub name: String,
    pub root: PathBuf,
    pub is_git: bool,
}

/// 项目树快照（交树/镜像载荷；事件自带快照，对齐 `SessionView` 纪律）。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ProjectTree {
    pub projects: Arc<[ProjectDesc]>,
}

/// 视图点击时按 `action_id` 构造 invoke 的 typed args（change
/// solution-git-worktree design D6: 形状知识留在契约, 视图只管一行调用）：
/// - 创建 worktree → 默认名 `<project>-<epoch毫秒>`（change
///   solution-git-worktree OQ2: 表单未就绪的过渡, 见
///   [`default_create_worktree_args`]）；
/// - 其余（configure / 拉取/推送/删除 worktree）无 args —— configure 的
///   `ConfigureReq` 由 SolutionConfig 面板自带两值拼装（change
///   solution-config-panel design D4: 一次 invoke 携带两面值）。
pub fn action_args(action_id: &str, node: &str, _checked: Option<bool>) -> Option<Payload> {
    match action_id {
        ACTION_CREATE_WORKTREE => default_create_worktree_args(node).map(Payload::new),
        _ => None,
    }
}

/// 创建 worktree 的默认 args（change solution-git-worktree OQ2 过渡）：
/// `<project目录名>-<epoch毫秒>`，project 段过滤成**分支名安全**字符集。
///
/// `git worktree add <path>` 按目录 basename 自建分支 —— 空格、`..`、
/// 前导 `-`/`.` 等「目录名合法但分支名非法」的字符会让 git 直接 fatal
/// （6.2 冒烟前置实测；服务端 `sanitize_name` 只管目录安全, 这里补分支
/// 名面）。project 段取 `project://` 节点的 `file_name()`（路径可能无
/// file_name → 兜底 `worktree`）。节点非 `project://` → `None`
/// （服务端 parse 同样会拒, 名字用不上）。
pub fn default_create_worktree_args(node: &str) -> Option<CreateWorktreeReq> {
    let root = parse_project_node(Some(node))?;
    let project = root
        .file_name()
        .map(|s| s.to_string_lossy())
        .unwrap_or_default();
    let ts = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis();
    Some(CreateWorktreeReq {
        name: format!("{}-{ts}", branch_safe_segment(&project)),
    })
}

/// project 段 → 分支名安全片段：保留字母数字（含中文等 Unicode 项目名）
/// 与 `_`、`-`、`.`；其余（空格、`:*?"<>|`、控制符…）折 `-`；折叠连续
/// `-` 与 `..`；不以 `-`/`.` 开头；修剪尾部 `-`/`.`；全被滤掉 → `worktree`。
/// 合法性以真 `git check-ref-format` 为准（契约测试裁决, 不自写规则）。
fn branch_safe_segment(raw: &str) -> String {
    let mut out = String::new();
    let mut last_dash = false;
    let mut last_dot = false;
    for c in raw.chars() {
        if c.is_alphanumeric() || c == '_' {
            out.push(c);
            last_dash = false;
            last_dot = false;
        } else if c == '-' {
            if last_dash || out.is_empty() {
                continue;
            }
            out.push('-');
            last_dash = true;
            last_dot = false;
        } else if c == '.' {
            if last_dot || out.is_empty() {
                continue;
            }
            out.push('.');
            last_dot = true;
            last_dash = false;
        } else {
            // 非法字符 → 折 `-`（首字符非法时直接丢, 不产出前导 `-`）
            if last_dash || out.is_empty() {
                continue;
            }
            out.push('-');
            last_dash = true;
            last_dot = false;
        }
    }
    let trimmed = out.trim_end_matches(['-', '.']);
    if trimmed.is_empty() {
        "worktree".into()
    } else {
        trimmed.into()
    }
}

/// 动作 id 常量 — 描述符声明与服务端 `match` 分派共用同一词汇
/// （change solution-overview design D6）。
pub const ACTION_CREATE: &str = "create";
/// 配置 solution 的服务执行动作 id（change solution-config-panel D4）：
/// 一次 invoke 携带 `ConfigureReq` 两面值, 服务端不再按 id 挑字段。
pub const ACTION_CONFIGURE: &str = "configure";
/// solution 行「配置…」菜单项的视图执行动作 id（同 change D3）：
/// 点击开 tab、零 invoke —— 不进服务端 `match` 分派。
pub const ACTION_CONFIGURE_OPEN: &str = "configure.open";
/// git 操作四个动作 id（change solution-git-worktree, design D5）：
/// 描述符声明与服务端 `match` 分派共用同一词汇。
pub const ACTION_PULL: &str = "git.pull";
pub const ACTION_PUSH: &str = "git.push";
pub const ACTION_CREATE_WORKTREE: &str = "worktree.create";
pub const ACTION_DELETE_WORKTREE: &str = "worktree.delete";
/// 双向同步两个动作 id（change solution-git-sync design D1）：前者挂
/// worktree 行（project HEAD 合入 worktree）, 后者挂 project 行子菜单
/// （worktree HEAD 快进 project）。
pub const ACTION_SYNC_WORKTREE_FROM_PROJECT: &str = "worktree.sync_from_project";
pub const ACTION_SYNC_PROJECT_FROM_WORKTREE: &str = "project.sync_from_worktree";
/// 会话启动单入口 id（change `add-agent-templates` D4；原 `agent.create_trusted`
/// 已退役）：领域前缀与 `git.*` / `worktree.*` 同词汇。**本服务不执行它**
/// （`ExecutedBy::View`，见下方 `agent_launch_actions`），故 `on_op` 无对应
/// 分派臂 —— invoke 即 `UnknownAction`（spec: invoking a session entry
/// changes nothing）。激活打开模板选择器，信任由模板决定。
pub const ACTION_AGENT_CREATE: &str = "agent.create";
// change add-agent-templates D4: `agent.create_trusted` 退役 —— project/worktree
// 只留单个视图执行入口（打开模板选择器，信任由模板决定）。
/// agent 行右键「重命名…」（change `add-agent-rename` D4）：`ExecutedBy::View`
/// —— 点击发 `WorkspaceOverviewEvent::RenameAgent(id)`，本服务零 invoke。
pub const ACTION_AGENT_RENAME: &str = "agent.rename";

/// solution 节点声明的可用操作（change solution-config-panel D3）：
/// 唯一一条「配置…」, `ExecutedBy::View` —— 点击开 SolutionConfig tab、
/// 零 invoke; 两个开关的当前值住在 tab 里（镜像预填）, 不再是菜单勾选态。
pub fn solution_actions(_item: &SolutionItem) -> Arc<[ActionDesc]> {
    Arc::from(vec![ActionDesc {
        id: ACTION_CONFIGURE_OPEN.to_string(),
        label: "配置…".to_string(),
        checked: None,
        execution: ExecutedBy::View,
        children: Arc::from([]),
    }])
}

/// 会话启动单入口描述符（change `add-agent-templates` D4）：project 行与
/// worktree 行同声明；`ExecutedBy::View`，激活打开模板选择器，`checked`
/// 恒 `None`（非开关）。
fn agent_launch_actions() -> Vec<ActionDesc> {
    vec![ActionDesc {
        id: ACTION_AGENT_CREATE.to_string(),
        label: "+ agent".to_string(),
        checked: None,
        execution: ExecutedBy::View,
        children: Arc::from([]),
    }]
}

/// agent 行声明的可用操作（change `add-agent-rename` D4）：唯一一条
/// 「重命名…」，`ExecutedBy::View` —— 视图把激活折成
/// `WorkspaceOverviewEvent::RenameAgent(id)`，零 invoke。
pub fn agent_actions() -> Arc<[ActionDesc]> {
    Arc::from(vec![ActionDesc {
        id: ACTION_AGENT_RENAME.to_string(),
        label: "重命名…".to_string(),
        checked: None,
        execution: ExecutedBy::View,
        children: Arc::from([]),
    }])
}

/// project 节点声明的可用操作（恒声明, design D5 方案 b）：
/// **不**按 is_git/干净态过滤 —— 快照现算拦不住 invoke 前的状态变化
/// （陈旧），门控在服务端 invoke 时做, 不过 → `OpError` → 既有 notice。
///
/// change solution-git-sync (design D3): worktree 层**非空**时追加
/// "从 worktree 同步" 父描述符, children = 每 worktree 一条 —— 与
/// 下方 worktree 行同源同涨落（层空 = 无目标, 不声明）。
///
/// change `add-node-path-actions` D1: 尾部再追加资产树那一对视图执行路径
/// 动作（「复制路径」/「在 Finder 显示」）。
pub fn project_actions(worktrees: &[WorktreeNode]) -> Arc<[ActionDesc]> {
    const OPS: [(&str, &str); 3] = [
        (ACTION_PULL, "拉取"),
        (ACTION_PUSH, "推送"),
        (ACTION_CREATE_WORKTREE, "创建 worktree"),
    ];
    let mut acts: Vec<ActionDesc> = OPS
        .into_iter()
        .map(|(id, label)| ActionDesc {
            id: id.to_string(),
            label: label.to_string(),
            checked: None, // 非开关
            execution: ExecutedBy::Service,
            children: Arc::from([]),
        })
        .collect();
    if !worktrees.is_empty() {
        acts.push(ActionDesc {
            id: ACTION_SYNC_PROJECT_FROM_WORKTREE.to_string(),
            label: "从 worktree 同步".to_string(),
            checked: None,
            execution: ExecutedBy::Service,
            children: worktrees
                .iter()
                .map(|w| ActionChild {
                    label: worktree_display_name(w),
                    node: w.path.to_string_lossy().into_owned(),
                })
                .collect::<Vec<_>>()
                .into(),
        });
    }
    // 会话启动两入口尾随 git 动作之后（change `agent-launch-trust-menu` 2.1）。
    acts.extend(agent_launch_actions());
    // 路径动作尾随其后（change `add-node-path-actions` D1）：直接复用资产树
    // 那一对描述符（id / 文案 / View 执行同源，零往返）。
    acts.extend(crate::contract::asset::view_row_actions().iter().cloned());
    acts.into()
}

/// worktree 显示名：分支名, detached → 目录末段（与视图行推导同规则 ——
/// 子项 label 必须与行一致, change solution-git-sync design D3）。
pub fn worktree_display_name(w: &WorktreeNode) -> String {
    w.branch.clone().unwrap_or_else(|| {
        w.path
            .file_name()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_default()
    })
}

/// worktree 节点声明的可用操作（恒声明, 同 `project_actions` 立场）。
/// 尾部同样携带会话启动两入口（change `agent-launch-trust-menu` 2.1）与
/// 路径动作两项（change `add-node-path-actions` D1）。
pub fn worktree_actions() -> Arc<[ActionDesc]> {
    let mut acts = vec![
        ActionDesc {
            id: ACTION_DELETE_WORKTREE.to_string(),
            label: "删除 worktree".to_string(),
            checked: None,
            execution: ExecutedBy::Service,
            children: Arc::from([]),
        },
        ActionDesc {
            id: ACTION_SYNC_WORKTREE_FROM_PROJECT.to_string(),
            label: "同步 Project 代码".to_string(),
            checked: None,
            execution: ExecutedBy::Service,
            children: Arc::from([]),
        },
    ];
    acts.extend(agent_launch_actions());
    // 路径动作尾随其后（change `add-node-path-actions` D1，同 project 行）。
    acts.extend(crate::contract::asset::view_row_actions().iter().cloned());
    acts.into()
}

/// 徽标键归一（change solution-git-sync design D4）：Windows 上 create
/// 的 target 是 `parent.join` 拼的反斜杠, 快照行路径来自 git porcelain
/// 的正斜杠 —— 同一仓两种写法必须落同一徽标键。
pub fn badge_key(path: &str) -> String {
    path.replace('\\', "/")
}

/// 动作 id → 显示文案的静态表（change solution-git-sync design D5）：
/// `KIND_GIT_OP_FINISHED` 的 notice 用它把裸 id 换成人话, 未知 id
/// 返回 `None` → 调用方回退裸 id。文案与各声明处同源, 测试钉住一致。
pub fn action_label(action_id: &str) -> Option<&'static str> {
    match action_id {
        ACTION_CREATE => Some("添加 solution"), // 文案源头在视图提交处
        ACTION_CONFIGURE => Some("配置 solution"),
        ACTION_PULL => Some("拉取"),
        ACTION_PUSH => Some("推送"),
        ACTION_CREATE_WORKTREE => Some("创建 worktree"),
        ACTION_DELETE_WORKTREE => Some("删除 worktree"),
        ACTION_SYNC_WORKTREE_FROM_PROJECT => Some("同步 Project 代码"),
        ACTION_SYNC_PROJECT_FROM_WORKTREE => Some("从 worktree 同步"),
        // change `agent-launch-trust-menu` 2.2: 视图执行的动作同样要能被
        // id 点名（node-actions: view-executed 失败按 id 路由）。
        ACTION_AGENT_CREATE => Some("+ agent"),
        ACTION_AGENT_RENAME => Some("重命名…"),
        _ => None,
    }
}

/// solution 节点 id 前缀 — 与 asset 树 `project_id()` 同构的命名空间方案
/// （change solution-overview D2）：solution 行的身份是 `name`, project
/// 行的身份是 root 全路径 —— 两者天然不同名, 同名显示也不撞 id
/// （change solution-multi-project D2）。
pub const SOLUTION_NODE_PREFIX: &str = "solution://";

/// 构造 solution 节点 id（视图渲染与服务回指同一函数, 保证往返一致）。
///
/// 键 = solution 的 `name`（change solution-multi-project D2: 原
/// `solution://<path>` 退役 —— path 是成员资格, 不是身份）。
pub fn solution_node_id(name: &str) -> String {
    format!("{SOLUTION_NODE_PREFIX}{name}")
}

/// 解析 solution 节点 id → 目标 solution 名。
///
/// `None` = id 缺失或前缀不对 → **接收方契约 bug**, 调用方 `reject` 落
/// 死信（design D4; 与 `Payload::downcast` 失败的 `TypeMismatch` 同类）。
/// 前缀对但 solution 不存在, 由调用方转 `OpError::NoSuch`（用户可见红条）。
pub fn parse_solution_node(node: Option<&str>) -> Option<String> {
    node?.strip_prefix(SOLUTION_NODE_PREFIX).map(str::to_string)
}

/// project 层节点 id 前缀与构造/解析（change add-handoff-to-implement
/// design D4：agent-subsystem 的 `QueryAgents` 也要按它重建比较会话归属
/// ⇒ 构造点迁中立命名空间, 本路径 re-export 保既有 use 零改写）。

/// project 层节点（hierarchy 第二层）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProjectNode {
    pub desc: ProjectDesc,
    /// 该 project 注册的 worktree 层（hierarchy 第三层；无 → 空层，
    /// change solution-git-worktree design D4：真源 = git 元数据）。
    pub worktrees: Arc<[WorktreeNode]>,
    /// 服务为该节点声明的操作（design D3）。
    pub actions: Arc<[ActionDesc]>,
}

/// worktree 层节点（hierarchy 第三层，change solution-git-worktree）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WorktreeNode {
    /// working copy 绝对路径（身份锚点；视图右键回指它）。
    pub path: PathBuf,
    /// 当前分支（detached → `None`）。
    pub branch: Option<String>,
    /// 服务为该节点声明的操作（恒声明 delete，design D5）。
    pub actions: Arc<[ActionDesc]>,
}

/// solution 层节点（hierarchy 根层）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SolutionNode {
    /// 该 solution 的配置项（文件 DTO 原样 — 视图读 solution 状态）。
    pub item: SolutionItem,
    /// 该 solution 解析出的 project 节点。
    pub projects: Arc<[ProjectNode]>,
    /// 服务为该节点声明的操作（design D3）。
    pub actions: Arc<[ActionDesc]>,
}

/// 加载失败的结构化 reason（spec: Solution load failures surface as
/// structured errors——失败绝不携带部分树）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LoadError {
    /// solutions 文件读/解析失败（结构错误）。
    Parse(String),
    /// 未知 SolutionType（registry 中无此类型）。
    UnknownType(String),
    /// item 的 path 在磁盘上不存在。
    MissingPath(PathBuf),
    /// 两个 item 共用一个 `name`（spec: Duplicate solution names rejected）——
    /// 携带重复值, 回复与对话框点名（design D4）。
    DuplicateName(String),
    /// 项目 path 重复（同一 item 的列表内 / 跨 item; spec: Duplicate
    /// project paths rejected）—— 携带重复值。
    DuplicatePath(PathBuf),
    /// 项目依赖 / 模块引用成环（spec: DAG constraint；v1 展开无边，骨架在位）。
    Cycle(String),
}

impl std::fmt::Display for LoadError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            LoadError::Parse(m) => write!(f, "solution configuration invalid: {m}"),
            LoadError::UnknownType(t) => write!(f, "unknown solution type: {t}"),
            LoadError::MissingPath(p) => {
                write!(f, "solution path does not exist: {}", p.display())
            }
            LoadError::DuplicateName(n) => write!(f, "duplicate solution name: {n}"),
            LoadError::DuplicatePath(p) => {
                write!(f, "duplicate project path: {}", p.display())
            }
            LoadError::Cycle(m) => write!(f, "dependency cycle: {m}"),
        }
    }
}

impl std::error::Error for LoadError {}

// ---------- 控制（GUI → 服务，一律 ask） ----------

/// 加载工作区的 solutions（打开工作区的唯一入口；同时**绑定**该工作区的
/// 目录 — 之后的 create/configure 落盘都用它，design D5）。
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct LoadReq {
    pub workspace_dir: PathBuf,
}

/// 取当前项目树快照（镜像补拉；无状态变更）。
pub struct GetTreeReq;

/// 创建 solution（append 一个 simple item 并落盘；幂等——同 `name` 已存在
/// 则原样返回，spec: Create and configure operations are idempotent）。
///
/// 不带 `workspace_dir` — 落盘目标由服务持有的绑定决定（design D5），
/// 而非每个请求重申一遍。
///
/// `name` + `paths`（change solution-multi-project D1）：一个 item 解出
/// 每 path 一个 project。两个 `Option<bool>` 与 [`ConfigureReq`] 同形
/// （change solution-create-flags design D1）：`None` = 未指定 → 服务端按
/// enabled 落地（与文件缺省口径一致），显式值原样写入 item。
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct CreateReq {
    pub name: String,
    pub paths: Vec<PathBuf>,
    pub register_to_asset_manager: Option<bool>,
    pub git_enabled: Option<bool>,
}

/// 配置 solution（`None` 字段 = 不改；同值重放 = no-op，spec: idempotent）。
///
/// 不带 `workspace_dir` — 同 [`CreateReq`]，目标目录单源在服务侧（D5）。
///
/// `paths: Some(list)` = **整表按值替换**（listed order; `None` = 成员
/// 不动，change solution-multi-project design D5）—— 一次 invoke 携带
/// 全部成员增删。
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct ConfigureReq {
    pub register_to_asset_manager: Option<bool>,
    pub git_enabled: Option<bool>,
    pub paths: Option<Vec<PathBuf>>,
}

/// 创建 worktree 的参数（change solution-git-worktree 4.1）：`name` =
/// 期望的分支/目录名（同名 —— `git worktree add` 按 basename 自建分支），
/// 经消毒后落盘；表单 UI 属后续（design OQ2）。
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct CreateWorktreeReq {
    pub name: String,
}

/// worktree 物理目录（workspace 下, design D4 —— 点前缀让资产枚举默认
/// 隐藏；与 tracked-clean 门（D2）互为双解药, 缺一不可）。
pub const WORKTREES_DIR: &str = ".balabala.worktrees";

/// 通用动作调用 — **写入口单点**（change solution-overview design D6）。
///
/// `KIND_CREATE` / `KIND_CONFIGURE` 退场后, 所有用户动作都经此进服务,
/// 由服务按 `action_id` 内部分派。代价是边界上放弃 per-action 类型安全 —
/// 类型安全移到服务内部 `match`; 未知 id 走 `reject` 落死信, 与
/// `Payload::downcast` 失败的 `TypeMismatch` 同语义。
#[derive(Debug, Clone)]
pub struct ActionInvoke {
    /// 目标节点 id（`solution://<name>`）; `None` = workspace 级动作
    /// （如 create — 无目标节点, 且服务已持有绑定目录, design D4）。
    pub node: Option<String>,
    /// 动作 id — 服务端 `match` 的分派键, 同时是回执路由键（design D7）。
    pub action_id: String,
    /// 动作参数; 无参动作为 `None`。
    ///
    /// **不进描述符** — `Payload` 无 `PartialEq`/`Default`, 挂进
    /// `TreeSnapshot` 会连带断掉三个 derive（design D3）; 描述符只携带
    /// 渲染所需的 `id`/`label`/`checked`。
    pub args: Option<Payload>,
}

// ---------- 回执（服务 → GUI） ----------

/// 树快照（ask 回执与 tell 事件的统一载荷）—— **`hierarchy` 是唯一
/// 展开数据（view model）**，`tree` / `handoff` 由它派生（change
/// solution-overview design D1）：
/// - `solutions`: solution 配置全量（文件 DTO 原样；视图经合同读 solution
///   状态，spec: Solution and project state lives in the service）
/// - `hierarchy`: solution → project 的嵌套展开，每个节点携带服务声明的
///   `actions`
///
/// 派生方法 [`TreeSnapshot::tree`]（展平全量 project）与
/// [`TreeSnapshot::handoff`]（过滤注册开关）取代原先并列的两个字段 —
/// 并列字段意味着同一批数据有多个来源, 正是本 change 要拆的双源。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TreeSnapshot {
    pub solutions: Arc<[SolutionItem]>,
    pub hierarchy: Arc<[SolutionNode]>,
}

impl TreeSnapshot {
    /// 派生: 展平全部 project（含注册开关关闭的）— 视图读源。
    pub fn tree(&self) -> ProjectTree {
        ProjectTree {
            projects: self
                .hierarchy
                .iter()
                .flat_map(|s| s.projects.iter())
                .map(|p| p.desc.clone())
                .collect::<Vec<_>>()
                .into(),
        }
    }

    /// 派生: 交树（只含 `register_to_asset_manager` 开启的 solution 的
    /// project）— 资产注册的唯一来源（spec: Asset registration flag gates
    /// project handoff）。
    pub fn handoff(&self) -> ProjectTree {
        ProjectTree {
            projects: self
                .hierarchy
                .iter()
                .filter(|s| s.item.register_to_asset_manager())
                .flat_map(|s| s.projects.iter())
                .map(|p| p.desc.clone())
                .collect::<Vec<_>>()
                .into(),
        }
    }
}

/// project 归属范围（change add-handoff-to-implement design D10）：一个
/// 根路径所属的 project 节点 id + 该 project 注册的全部 worktree 路径。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProjectScope {
    /// 属主 project 节点 id（`project://<根路径>`）。
    pub project: String,
    /// 该 project 的全部 worktree 路径（入参是 wt 时含入参本身）。
    pub worktrees: Vec<PathBuf>,
}

/// 解析根路径 → 属主 project 归属范围（change add-handoff-to-implement
/// D10；`worktree_gate` 同纪律：**纯路径比较、零 IO**，比较键由调用方
/// 传入、不 canonicalize）。
///
/// 入参可以是 project 根路径，也可以是该 project 下某个 worktree 的
/// 路径（会话 root / `project://` 键解析结果）—— 两种都命中属主 project
/// （session 的所属是扁平路径归属, worktree↔project 的边只活在树里,
/// 本函数就是那条边的读口）。都命中不了（树里没有 / 游离 wt）→ `None`
/// （调用方退回现口径, 不静默扩范围）。
///
/// 输入: tree — 项目树快照; root — 待归属的根路径
/// 输出: `Some(scope)` 或 `None`
pub fn project_scope(tree: &TreeSnapshot, root: &Path) -> Option<ProjectScope> {
    for solution in tree.hierarchy.iter() {
        for project in solution.projects.iter() {
            let owned = project.desc.root == root
                || project.worktrees.iter().any(|w| w.path == root);
            if owned {
                return Some(ProjectScope {
                    project: project_node_id(&project.desc.root),
                    worktrees: project
                        .worktrees
                        .iter()
                        .map(|w| w.path.clone())
                        .collect(),
                });
            }
        }
    }
    None
}

/// 操作失败（统一回执的错误侧）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OpError {
    /// 加载失败的结构化 reason（spec: Solution load failures——失败绝不
    /// 携带/缓存部分树）。
    Load(LoadError),
    /// 目标 solution 不存在（configure 的幂等前置检失败）。
    NoSuch(PathBuf),
    /// 落盘失败（红条文案来源；内存变更已保留——workspace-management:
    /// Persistence write failure surfacing）。
    Persist(String),
    /// 调用方发了一个服务**未声明**的动作 id — 消息看得懂、只是操作不
    /// 支持。**立即回执**而非 `reject`（实施期定案 C, design D6）：
    /// reject 不回信封, 调用方要等 `DEFAULT_CALL_TIMEOUT = 5s` 才拿到
    /// `RouteError::Timeout`, notice 只写 "ask timeout" — 既慢又不点名。
    /// 与 node 格式坏的 `reject` 分流（那条是真的无法解释目标）。
    UnknownAction(String),
    /// git 域拒绝/失败的结构化原因（change solution-git-worktree,
    /// design D5）：非 git 项目、tracked 不净、git 子进程失败（stderr
    /// 尾部）都归这里 → 既有 notice 链路（按 action_id 命名）。
    Git(String),
}

impl std::fmt::Display for OpError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            OpError::Load(e) => write!(f, "{e}"),
            OpError::NoSuch(p) => write!(f, "no such solution: {}", p.display()),
            OpError::Persist(m) => write!(f, "{m}"),
            OpError::UnknownAction(a) => write!(f, "unknown action: {a}"),
            OpError::Git(m) => write!(f, "{m}"),
        }
    }
}

impl std::error::Error for OpError {}

/// 控制回执：`Result<TreeSnapshot, OpError>`（Load 失败只有 reason，spec:
/// 绝不返回部分树）。
pub type OpResult = Result<TreeSnapshot, OpError>;

/// 项目树变更事件（事件自带快照；载荷粒度 = 整树——Open Questions 留档）。
#[derive(Debug, Clone)]
pub struct TreeChanged(pub TreeSnapshot);


/// 仓库状态（change solution-git-sync design D4）——行内徽标语义。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RepoState {
    /// 干净（门禁通过或执行成功后的态）。
    Clean,
    /// 有未提交的 tracked 改动（tracked-clean 门禁判出）。
    Dirty,
    /// 存在未完成合并（merge 冲突后）——与 Dirty 刻意区分。
    Conflict,
}

/// 单个仓库的状态观测（随完成事件回传，path = project root 或
/// worktree 裸路径，与行身份锚点同键）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RepoStatus {
    /// 仓库路径（绝对）。
    pub path: String,
    /// 观测到的状态。
    pub state: RepoState,
}

/// `KIND_GIT_OP_FINISHED` 载荷：完成结果按 `action_id` 回到 notice 链路
/// （node-actions: 按 id 路由不按 label）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GitOpFinished {
    /// 发起时的动作 id（git.pull / git.push / …）—— notice 路由键。
    pub action_id: String,
    /// 操作目标（project root 或 worktree path, 展示用）。
    pub target: String,
    /// 成败。
    pub ok: bool,
    /// 失败原因（git stderr 尾部摘要）；成功 → 空串。
    pub detail: String,
    /// 本次运行检视过的每个仓库的状态（门禁判出/执行后, design D4）；
    /// 空 = 未检视任何仓库 → 视图保持原徽标。
    pub statuses: Vec<RepoStatus>,
}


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

/// 左槽侧栏快照（save_error + ws 两读合一，一帧一致取值）。
#[derive(Clone)]
pub struct SidebarSnapshot {
    pub save_error: Option<String>,
    pub ws: Option<WsView>,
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
pub fn project_row(p: &ProjectNode, ws: &Workspace, sessions: Option<&SessionView>) -> ProjectRow {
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

// ---------- 效果 ----------

/// 域侧需要界面做的动作（VM → 宿主）。
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Effect {
    /// 失败提示（(路由键, 文案)）→ notice 红条。
    Notice(Option<String>, String),
    /// 成功完成提示（(路由键, 文案)）。
    Completed(Option<String>, String),
    /// 打开落地 → shell 执行 IO 副作用。
    OpenLanded(PathBuf),
    /// 打开致命失败 → 阻塞弹框。
    Fatal(String),
}

// ---------- 端口 trait ----------

/// 服务 → VM 的推送口（命名 trait，取代 `PushPort`/`VmHandle`）。
pub trait WorkspaceEvents: Send + Sync + 'static {
    fn push_tree(&self, event: TreeChanged);
    fn push_git(&self, event: GitOpFinished);
}

/// Workspace 服务端口（请求-响应，`PortFuture`）。
pub trait WorkspaceServicePort: Send + Sync + Any + 'static {
    fn open(&self, path: PathBuf) -> PortFuture<OpResult>;
    fn call(&self, invoke: ActionInvoke) -> PortFuture<OpResult>;
    fn get_tree(&self) -> PortFuture<OpResult>;
}

/// Workspace 技能注入端口（change add-workspace-skills-injection D1）：
/// agent-subsystem 建会话时向 workspace 域请求"应注入哪些 skill 目录"。
/// 只回答路径（pi CLI 词汇 `--skill` 留在 agent 侧）；未绑定工作区 /
/// 无命中 = 空列表，不报错。
pub trait WorkspaceSkillsPort: Send + Sync + Any + 'static {
    fn skill_dirs(&self) -> PortFuture<Vec<PathBuf>>;
}

/// Workspace VM 端口（tell 命令 + 快照读口 + 效果取件）。
pub trait WorkspaceVm: Send + Sync + Any + 'static {
    fn snapshot(&self) -> Arc<WorkspaceSnapshot>;
    /// 侧栏快照（默认由 `snapshot()` 派生；测试桩可直供）。
    fn sidebar_snapshot(&self) -> Option<SidebarSnapshot> {
        let snap = self.snapshot();
        Some(SidebarSnapshot {
            save_error: snap.save_error.clone(),
            ws: snap.ws_view(),
        })
    }
    fn version(&self) -> u64;
    fn take_effects(&self) -> Vec<Effect>;
    fn open(&self, path: PathBuf) -> bool;
    fn op(&self, invoke: ActionInvoke, label: String) -> bool;
    fn sessions(&self, view: SessionView) -> bool;
    fn collapse_solution(&self, id: String, on: bool) -> bool;
    fn collapse_project(&self, root: PathBuf, on: bool) -> bool;
    fn form_start(&self) -> bool;
    fn form_fail(&self, text: String) -> bool;
    fn form_ok(&self) -> bool;
    fn form_clear_error(&self) -> bool;
    fn consume_successes(&self, ids: &[String]) -> bool;
    /// 视图侧网关拒绝等提示（入本域 Effect::Notice 队列；默认 no-op）。
    fn reject(&self, _text: String) -> bool {
        false
    }
}


/// workspace 服务端口键。
pub const WORKSPACE_SERVICE_KEY: crate::skeleton::PortKey<dyn WorkspaceServicePort> =
    crate::skeleton::PortKey::new("workspace.service");
/// workspace VM 端口键。
pub const WORKSPACE_VM_KEY: crate::skeleton::PortKey<dyn WorkspaceVm> =
    crate::skeleton::PortKey::new("workspace.vm");
/// workspace 技能注入端口键（change add-workspace-skills-injection D1）。
pub const WORKSPACE_SKILLS_KEY: crate::skeleton::PortKey<dyn WorkspaceSkillsPort> =
    crate::skeleton::PortKey::new("workspace.skills");

#[cfg(test)]
mod tests {
    use super::*;

    /// 单 path item（多数用例只需一个 project 的形态）。
    fn simple(name: &str, path: &str) -> SolutionItem {
        SolutionItem::Simple {
            name: name.to_string(),
            paths: vec![PathBuf::from(path)],
            register_to_asset_manager: true,
            git_enabled: true,
        }
    }

    /// DTO serde 往返（task 1.1）：带配置字段的 item 编解码不丢字段。
    #[test]
    fn solution_item_serde_round_trip() {
        let item = SolutionItem::Simple {
            name: "foo".into(),
            paths: vec![PathBuf::from("/a/foo"), PathBuf::from("/b/foo")],
            register_to_asset_manager: false,
            git_enabled: true,
        };
        let json = serde_json::to_string(&item).unwrap();
        let back: SolutionItem = serde_json::from_str(&json).unwrap();
        assert_eq!(back, item, "serde 往返等值");
        assert_eq!(back.name(), "foo", "name 是身份");
        assert_eq!(
            back.paths(),
            [Path::new("/a/foo"), Path::new("/b/foo")],
            "paths 保序"
        );
        assert!(!back.register_to_asset_manager());
        assert!(back.git_enabled());
        // 落盘形态 = name + paths（spec: Saves SHALL write the current shape）
        assert!(json.contains("\"name\":\"foo\""), "{json}");
        assert!(json.contains("\"paths\""), "{json}");
        assert!(!json.contains("\"path\":"), "不再写单值 path: {json}");
    }

    /// ProjectDesc/ProjectTree 快照克隆等值（交树载荷形态）。
    #[test]
    fn project_tree_snapshot_eq() {
        let tree = ProjectTree {
            projects: Arc::from(vec![ProjectDesc {
                name: "foo".into(),
                root: PathBuf::from("/a/foo"),
                is_git: true,
            }]),
        };
        assert_eq!(tree.clone(), tree);
        assert_eq!(tree.projects.len(), 1);
    }

    /// LoadError 文案（错误对话框文案来源）。
    #[test]
    fn load_error_display() {
        assert_eq!(
            LoadError::UnknownType("fancy".into()).to_string(),
            "unknown solution type: fancy"
        );
        assert_eq!(
            LoadError::MissingPath(PathBuf::from("/gone")).to_string(),
            "solution path does not exist: /gone"
        );
        // 重复项携带重复值（spec: the load reply carries the duplicate's
        // name or path）
        assert_eq!(
            LoadError::DuplicateName("foo".into()).to_string(),
            "duplicate solution name: foo"
        );
        assert_eq!(
            LoadError::DuplicatePath(PathBuf::from("/a/foo")).to_string(),
            "duplicate project path: /a/foo"
        );
    }

    /// 1.1: `tree()` 派生 = 原平表（展平全部 project，含注册关闭的）。
    ///
    /// 原 `snapshot()` 手工维护 `tree`/`handoff` 两份投影；改 hierarchy
    /// 单源后这两份必须由派生复现同一结果（change solution-overview D1）。
    #[test]
    fn tree_derives_the_old_flat_table() {
        let on = simple("on", "/a/on");
        let off = SolutionItem::Simple {
            name: "off".into(),
            paths: vec![PathBuf::from("/a/off")],
            register_to_asset_manager: false,
            git_enabled: true,
        };
        let snap = snapshot_of(vec![on.clone(), off.clone()]);

        let derived: Vec<PathBuf> = snap
            .tree()
            .projects
            .iter()
            .map(|p| p.root.clone())
            .collect();
        // 原平表语义: 每个 item 一个 project, 顺序 = items 顺序, 不论注册开关
        let old_flat: Vec<PathBuf> =
            vec![on.paths()[0].clone(), off.paths()[0].clone()];
        assert_eq!(derived, old_flat, "tree() 与原平表等价");
    }

    /// 1.1: `handoff()` 派生 = 注册门控后的交树（spec: Asset registration
    /// flag gates project handoff）；全量集仍保留注册关闭的 project。
    #[test]
    fn handoff_derives_the_gated_projection() {
        let snap = snapshot_of(vec![
            simple("on", "/a/on"),
            SolutionItem::Simple {
                name: "off".into(),
                paths: vec![PathBuf::from("/a/off")],
                register_to_asset_manager: false,
                git_enabled: true,
            },
        ]);

        let gated: Vec<PathBuf> = snap
            .handoff()
            .projects
            .iter()
            .map(|p| p.root.clone())
            .collect();
        assert_eq!(gated, vec![PathBuf::from("/a/on")], "交树只含注册开启的");
        assert_eq!(
            snap.tree().projects.len(),
            2,
            "全量集保留注册关闭的 project (spec)"
        );
    }

    /// change solution-config-panel 1.2: `solution_actions()` 只声明一条
    /// 「配置…」— `ExecutedBy::View`, 无 `checked`（当前值住在 tab 里）。
    #[test]
    fn solution_actions_describe_the_two_config_toggles() {
        let on = SolutionItem::Simple {
            name: "foo".into(),
            paths: vec![PathBuf::from("/a/foo")],
            register_to_asset_manager: true,
            git_enabled: false,
        };
        let acts = solution_actions(&on);
        assert_eq!(acts.len(), 1, "唯一一条配置入口");
        assert_eq!(acts[0].id, ACTION_CONFIGURE_OPEN);
        assert_eq!(acts[0].label, "配置…", "label 归服务所有");
        assert_eq!(acts[0].checked, None, "不再是开关: 当前值在 tab");
    }

    /// change asset-subsystem 1.3 / solution-config-panel D3: solution 动作
    /// 标 `ExecutedBy::View` —— 开 tab 是视图能力, 服务无事可执行。
    /// 缺省值不存在, 漏标是编译错（见 `app_core::vocab::ActionDesc`
    /// 的 `compile_fail` doctest）。
    #[test]
    fn solution_actions_declare_service_execution() {
        let item = simple("foo", "/a/foo");
        let acts = solution_actions(&item);
        assert_eq!(acts.len(), 1);
        for a in acts.iter() {
            assert_eq!(
                a.execution,
                ExecutedBy::View,
                "{} 必须标为视图执行 (无缺省值)",
                a.id
            );
        }
        assert_ne!(acts[0].execution, ExecutedBy::Service, "反例自检");
    }

    /// 2.2: 快照节点携带描述符（含 label）— 右键菜单零往返的来源。
    #[test]
    fn snapshot_nodes_carry_action_descriptors() {
        let snap = snapshot_of(vec![simple("foo", "/a/foo")]);
        let root = &snap.hierarchy[0];
        let ids: Vec<&str> = root.actions.iter().map(|a| a.id.as_str()).collect();
        assert_eq!(
            ids,
            vec![ACTION_CONFIGURE_OPEN],
            "solution 节点声明唯一一条配置入口"
        );
        let labels: Vec<&str> = root.actions.iter().map(|a| a.label.as_str()).collect();
        assert_eq!(labels, vec!["配置…"], "描述符携带 label");
        // change solution-git-worktree 2.1: project 节点从空 → 恒声明三个 git 动作
        // change agent-launch-trust-menu 2.1: 尾部再带会话启动两入口
        // change add-node-path-actions: 尾部再带两个路径动作
        let pids: Vec<&str> = root.projects[0]
            .actions
            .iter()
            .map(|a| a.id.as_str())
            .collect();
        assert_eq!(
            pids,
            vec![
                ACTION_PULL,
                ACTION_PUSH,
                ACTION_CREATE_WORKTREE,
                ACTION_AGENT_CREATE,
                crate::contract::asset::ACTION_COPY_PATH,
                crate::contract::asset::ACTION_REVEAL
            ],
            "project 节点恒声明 pull/push/create-worktree + 会话单入口 + 路径动作"
        );
        assert_eq!(
            root.item.name(),
            "foo",
            "item 原样保留在节点上"
        );
        assert_eq!(root.item.paths(), [Path::new("/a/foo")]);
    }

    /// change solution-git-sync (D5): 完成事件 notice 的 id → label 静态表 ——
    /// 7 个已声明 id 全命中、与声明处 label 逐字一致（防漂移）, 未知 id
    /// 返回 None（调用方回退裸 id）。
    #[test]
    fn action_label_covers_declared_ids() {
        let expected: [(&str, &str); 9] = [
            (ACTION_CREATE, "添加 solution"), // 文案源头在视图提交处
            (ACTION_CONFIGURE, "配置 solution"),
            (ACTION_PULL, "拉取"),
            (ACTION_PUSH, "推送"),
            (ACTION_CREATE_WORKTREE, "创建 worktree"),
            (ACTION_DELETE_WORKTREE, "删除 worktree"),
            (ACTION_SYNC_WORKTREE_FROM_PROJECT, "同步 Project 代码"),
            (ACTION_SYNC_PROJECT_FROM_WORKTREE, "从 worktree 同步"),
            (ACTION_AGENT_CREATE, "+ agent"),
        ];
        for (id, label) in expected {
            assert_eq!(action_label(id), Some(label), "{id}");
        }
        // 与参数化的声明处逐字一致（防两处文案漂移）—— 带一个 worktree
        // 让 project 侧也产出 sync 父描述符
        let wt = WorktreeNode {
            path: std::path::PathBuf::from("/ws/.balabala.worktrees/feat"),
            branch: Some("feat".into()),
            actions: worktree_actions(),
        };
        for desc in project_actions(&[wt.clone()])
            .iter()
            .chain(worktree_actions().iter())
        {
            if is_path_action(&desc.id) {
                continue; // 路径动作复用资产树描述符对, 不进本域静态表 (D4)
            }
            assert_eq!(
                action_label(&desc.id),
                Some(desc.label.as_str()),
                "{} 声明与表漂移",
                desc.id
            );
        }
        assert_eq!(action_label("git.nonexistent"), None, "未知 id 回退");
    }

    /// change solution-git-sync (D4): 徽标键归一 —— 反斜杠/正斜杠同键
    /// （create 的 target 与快照行路径在 Windows 上写法不同）。
    #[test]
    fn badge_key_normalizes_separators() {
        assert_eq!(badge_key(r"D:\ws\proj"), "D:/ws/proj");
        assert_eq!(badge_key("D:/ws/proj"), "D:/ws/proj");
        assert_eq!(badge_key(&badge_key(r"D:\ws")), badge_key("D:/ws"));
    }

    /// change `agent-launch-trust-menu` 2.1: git 类动作判定（这些必须标
    /// `ExecutedBy::Service`）—— 与会话两入口分流, 后者本服务不执行。
    fn is_git_action(id: &str) -> bool {
        matches!(
            id,
            ACTION_PULL
                | ACTION_PUSH
                | ACTION_CREATE_WORKTREE
                | ACTION_DELETE_WORKTREE
                | ACTION_SYNC_WORKTREE_FROM_PROJECT
                | ACTION_SYNC_PROJECT_FROM_WORKTREE
        )
    }

    /// change `add-node-path-actions` D1/D4: 路径动作（复用资产树描述符对）
    /// 判定。
    fn is_path_action(id: &str) -> bool {
        id == crate::contract::asset::ACTION_COPY_PATH
            || id == crate::contract::asset::ACTION_REVEAL
    }

    /// change `add-agent-templates` 4.1 验证: project 与 worktree 节点**尾部**
    /// 各带单会话入口 —— 视图执行、非开关、无 children；
    /// change `add-node-path-actions` 2.1: 路径动作两项紧随其后（仍为尾部）。
    #[test]
    fn project_and_worktree_nodes_declare_session_entries() {
        for (what, acts) in [
            ("project", project_actions(&[])),
            ("worktree", worktree_actions()),
        ] {
            let pair: Vec<&ActionDesc> = acts
                .iter()
                .filter(|a| !is_git_action(&a.id))
                .collect();
            assert_eq!(
                pair.iter().map(|a| a.id.as_str()).collect::<Vec<_>>(),
                vec![
                    ACTION_AGENT_CREATE,
                    crate::contract::asset::ACTION_COPY_PATH,
                    crate::contract::asset::ACTION_REVEAL
                ],
                "{what} 节点: 恒带单个会话入口 + 两个路径动作"
            );
            assert_eq!(
                pair.iter().map(|a| a.label.as_str()).collect::<Vec<_>>(),
                vec!["+ agent", "复制路径", "在 Finder 显示"],
                "{what}: label 归服务所有"
            );
            for a in pair.iter() {
                assert_eq!(a.execution, ExecutedBy::View, "{} 由视图执行", a.id);
                assert_eq!(a.checked, None, "{} 非开关", a.id);
                assert!(a.children.is_empty(), "{} 无子菜单", a.id);
            }
            assert_eq!(
                acts.last().map(|a| a.id.as_str()),
                Some(crate::contract::asset::ACTION_REVEAL),
                "{what}: 路径动作居尾"
            );
            let n = acts.len();
            assert_eq!(
                acts[n - 3].id,
                ACTION_AGENT_CREATE,
                "{what}: 会话入口紧随路径动作之前"
            );
        }
    }

    /// 任务 2.1 验证: 两类节点携带的 descriptor 集合与 label（对齐
    /// `solution_actions` 既有测试形态）；solution-git-sync D3: 层非空
    /// 追加 sync 父 + children, 层空不声明。
    #[test]
    fn project_and_worktree_nodes_declare_git_actions() {
        // worktree 层空 → project 三动作, 无 sync 父
        let p0 = project_actions(&[]);
        let p0ids: Vec<&str> = p0.iter().map(|a| a.id.as_str()).collect();
        assert_eq!(
            p0ids,
            vec![
                ACTION_PULL,
                ACTION_PUSH,
                ACTION_CREATE_WORKTREE,
                ACTION_AGENT_CREATE,
                crate::contract::asset::ACTION_COPY_PATH,
                crate::contract::asset::ACTION_REVEAL
            ]
        );

        // 有 worktree → 第四个 sync 父描述符, children = 每 worktree 一条
        let wt = WorktreeNode {
            path: std::path::PathBuf::from("/ws/.balabala.worktrees/feat"),
            branch: Some("feat".into()),
            actions: worktree_actions(),
        };
        let p = project_actions(&[wt.clone()]);
        let pids: Vec<&str> = p.iter().map(|a| a.id.as_str()).collect();
        assert_eq!(
            pids,
            vec![
                ACTION_PULL,
                ACTION_PUSH,
                ACTION_CREATE_WORKTREE,
                ACTION_SYNC_PROJECT_FROM_WORKTREE,
                ACTION_AGENT_CREATE,
                crate::contract::asset::ACTION_COPY_PATH,
                crate::contract::asset::ACTION_REVEAL
            ],
            "层非空 → 追加 sync 父描述符（路径动作恒在尾部）"
        );
        let plabels: Vec<&str> = p.iter().map(|a| a.label.as_str()).collect();
        assert_eq!(
            plabels,
            vec![
                "拉取",
                "推送",
                "创建 worktree",
                "从 worktree 同步",
                "+ agent",
                "复制路径",
                "在 Finder 显示",
            ],
            "label 归服务所有"
        );
        for a in p.iter().filter(|a| is_git_action(&a.id)) {
            assert_eq!(a.execution, ExecutedBy::Service, "{} 必须标 Service", a.id);
            assert_eq!(a.checked, None, "{} 非开关", a.id);
        }
        // children: label = 行同源显示名, node = 裸路径
        let sync = p
            .iter()
            .find(|a| a.id == ACTION_SYNC_PROJECT_FROM_WORKTREE)
            .expect("sync 父在场");
        assert_eq!(sync.children.len(), 1, "每 worktree 一条 child");
        assert_eq!(sync.children[0].label, "feat");
        assert_eq!(
            sync.children[0].node, "/ws/.balabala.worktrees/feat",
            "child node = 裸路径"
        );

        // 显示名规则: 分支优先, detached → 目录末段（与视图行同规则）
        assert_eq!(worktree_display_name(&wt), "feat", "分支名优先");
        let detached = WorktreeNode {
            path: std::path::PathBuf::from("/ws/.balabala.worktrees/det"),
            branch: None,
            actions: worktree_actions(),
        };
        assert_eq!(
            worktree_display_name(&detached),
            "det",
            "detached → 目录末段"
        );

        // worktree 节点: delete + sync 两动作 + 会话入口 + 两个路径动作
        let w = worktree_actions();
        assert_eq!(w.len(), 5);
        assert_eq!(w[0].id, ACTION_DELETE_WORKTREE);
        assert_eq!(w[0].label, "删除 worktree");
        assert_eq!(w[1].id, ACTION_SYNC_WORKTREE_FROM_PROJECT);
        assert_eq!(w[1].label, "同步 Project 代码");
        for a in w.iter().filter(|a| is_git_action(&a.id)) {
            assert_eq!(a.execution, ExecutedBy::Service);
            assert_eq!(a.checked, None);
        }
    }

    /// change `add-node-path-actions` 2.1 验证: project / worktree 尾部两项
    /// = 资产树描述符对（同 id / 同 label / View 执行）；solution 与 agent
    /// 行不带这两项。
    #[test]
    fn project_and_worktree_tail_carries_asset_path_actions() {
        let expected_ids = [
            crate::contract::asset::ACTION_COPY_PATH,
            crate::contract::asset::ACTION_REVEAL,
        ];
        let expected_labels = ["复制路径", "在 Finder 显示"];
        for (what, acts) in [
            ("project", project_actions(&[])),
            ("worktree", worktree_actions()),
        ] {
            let tail = &acts[acts.len() - 2..];
            assert_eq!(
                tail.iter().map(|a| a.id.as_str()).collect::<Vec<_>>(),
                expected_ids,
                "{what}: 尾部两项 = 资产树路径动作 id"
            );
            assert_eq!(
                tail.iter().map(|a| a.label.as_str()).collect::<Vec<_>>(),
                expected_labels,
                "{what}: 文案与资产树同源"
            );
            for a in tail {
                assert_eq!(a.execution, ExecutedBy::View, "{} 视图执行", a.id);
                assert_eq!(a.checked, None, "非开关");
                assert!(a.children.is_empty(), "无子菜单");
            }
        }
        // solution / agent 行不带路径动作
        let item = SolutionItem::Simple {
            name: "sol".into(),
            paths: vec![std::path::PathBuf::from("/ws/sol")],
            register_to_asset_manager: true,
            git_enabled: true,
        };
        for (what, acts) in [
            ("solution", solution_actions(&item)),
            ("agent", agent_actions()),
        ] {
            for a in acts.iter() {
                assert!(
                    !is_path_action(&a.id),
                    "{what} 行不得带路径动作: {}",
                    a.id
                );
            }
        }
    }

    /// 任务 2.2 验证: `WorktreeNode` 构造往返不丢字段（typed Payload
    /// 下转型, 非 serde —— 往返 = 构造后逐字段读回）。
    #[test]
    fn worktree_node_round_trips_fields() {
        let node = WorktreeNode {
            path: std::path::PathBuf::from("/ws/.balabala.worktrees/feature-x"),
            branch: Some("feature-x".into()),
            actions: worktree_actions(),
        };
        // 读回
        assert_eq!(node.path, std::path::PathBuf::from("/ws/.balabala.worktrees/feature-x"));
        assert_eq!(node.branch.as_deref(), Some("feature-x"));
        assert_eq!(node.actions[0].id, ACTION_DELETE_WORKTREE);

        // detached 分支 → None 不丢语义
        let detached = WorktreeNode {
            path: std::path::PathBuf::from("/ws/.balabala.worktrees/detached"),
            branch: None,
            actions: worktree_actions(),
        };
        assert_eq!(detached.branch, None);

        // 挂进 ProjectNode 层级后字段仍在 (第三层不掉)
        let proj = ProjectNode {
            desc: ProjectDesc {
                name: "foo".into(),
                root: std::path::PathBuf::from("/a/foo"),
                is_git: true,
            },
            worktrees: Arc::from(vec![node.clone()]),
            actions: project_actions(&[node.clone()]),
        };
        assert_eq!(proj.worktrees.len(), 1);
        assert_eq!(proj.worktrees[0], node, "层级挂载后逐字相等");
        assert_eq!(proj.worktrees[0].branch.as_deref(), Some("feature-x"));
    }

    /// 任务 2.3 验证: 完成事件载荷 typed-Payload 往返不丢字段, 且信封
    /// 形态为**无 corr 的 tell**（design D1: 原 corr 已销账, 带 corr
    /// 迟到 = 死信 "late or unknown reply"）。
    #[test]
    fn git_op_finished_payload_round_trips() {
        let done = GitOpFinished {
            action_id: ACTION_PUSH.to_string(),
            target: "/a/foo".into(),
            ok: false,
            detail: "remote rejected: non-fast-forward".into(),
            statuses: Vec::new(),
        };
        // 载荷往返 (typed Payload, 同 TreeSnapshot 传输形态)
        let payload = Payload::new(done.clone());
        let back: &GitOpFinished = payload.downcast().expect("类型对上应取回");
        assert_eq!(*back, done, "载荷往返逐字相等");
        // 信封形态随整对迁移退役 (change workspace-kameo-migration D4)：
        // 完成事件改 typed 推口直发, 无 corr 槽 —— "无 corr" 结构性成立。
        assert!(done.action_id == ACTION_PUSH && !done.ok);
        assert!(done.detail.contains("non-fast-forward"), "失败原因随载荷");
    }

    /// 默认名（6.2 冒烟前置, OQ2 表单未就绪的过渡）：`<project>-<毫秒>`，
    /// project 段过滤成分支名安全字符集 —— 用真 git `check-ref-format`
    /// 裁决合法性, 不自写规则。
    /// typed args 分派表 (design D6)：create → 默认名；configure → 开关
    /// 反值；其余动作（pull/push/delete）无 args。
    #[test]
    fn action_args_dispatches_per_action() {
        let node = "project:///ws/proj";
        let a = action_args(ACTION_CREATE_WORKTREE, node, None).expect("create 有 args");
        let req = a
            .downcast::<CreateWorktreeReq>()
            .expect("CreateWorktreeReq");
        assert!(req.name.starts_with("proj-"), "{}", req.name);

        let a = action_args(ACTION_CONFIGURE, node, Some(false));
        assert!(
            a.is_none(),
            "configure 无 args: ConfigureReq 由面板自带两值拼装 (D4)"
        );

        assert!(
            action_args(ACTION_PULL, node, None).is_none(),
            "pull 无 args"
        );
        assert!(
            action_args(ACTION_PUSH, node, None).is_none(),
            "push 无 args"
        );
        assert!(
            action_args(ACTION_DELETE_WORKTREE, node, None).is_none(),
            "delete 无 args"
        );
    }

    /// 由 item 列表搭一份 hierarchy（与 `snapshot()` 同构；每 path 一个
    /// project, 顺序 = paths 顺序 —— change solution-multi-project D3）。
    fn snapshot_of(items: Vec<SolutionItem>) -> TreeSnapshot {
        let hierarchy: Arc<[SolutionNode]> = items
            .iter()
            .map(|item| SolutionNode {
                item: item.clone(),
                projects: item
                    .paths()
                    .iter()
                    .map(|root| ProjectNode {
                        desc: ProjectDesc {
                            name: root
                                .file_name()
                                .map(|s| s.to_string_lossy().into_owned())
                                .unwrap_or_default(),
                            root: root.clone(),
                            is_git: false,
                        },
                        worktrees: Arc::from([]),
                        actions: project_actions(&[]),
                    })
                    .collect::<Vec<_>>()
                    .into(),
                actions: solution_actions(item),
            })
            .collect::<Vec<_>>()
            .into();
        TreeSnapshot {
            solutions: items.into(),
            hierarchy,
        }
    }

    /// change add-handoff-to-implement 3.3（design D10）：`project_scope`
    /// 纯函数四路 —— project 根路径、该 project 下的 wt 路径（两者同解到
    /// 属主）、无 wt 的另一个 project、未知键（→ None，调用方退回现口径）。
    #[test]
    fn project_scope_resolves_owner_from_root_or_worktree_path() {
        let p_root = std::path::PathBuf::from("/ws/proj");
        let wt = std::path::PathBuf::from("/ws/.balabala.worktrees/feat");
        let q_root = std::path::PathBuf::from("/ws/other");
        let item = SolutionItem::Simple {
            name: "sol".into(),
            paths: vec![std::path::PathBuf::from("/ws/sol")],
            register_to_asset_manager: true,
            git_enabled: true,
        };
        let tree = TreeSnapshot {
            solutions: Arc::from(vec![item.clone()]),
            hierarchy: Arc::from(vec![SolutionNode {
                item,
                projects: Arc::from(vec![
                    ProjectNode {
                        desc: ProjectDesc {
                            name: "proj".into(),
                            root: p_root.clone(),
                            is_git: true,
                        },
                        worktrees: Arc::from(vec![WorktreeNode {
                            path: wt.clone(),
                            branch: Some("feat".into()),
                            actions: worktree_actions(),
                        }]),
                        actions: project_actions(&[]),
                    },
                    ProjectNode {
                        desc: ProjectDesc {
                            name: "other".into(),
                            root: q_root.clone(),
                            is_git: false,
                        },
                        worktrees: Arc::from([]),
                        actions: project_actions(&[]),
                    },
                ]),
                actions: Arc::from([]),
            }]),
        };

        // project 根路径 → 自己 + 其 wt 集
        let scope = project_scope(&tree, &p_root).expect("根路径命中");
        assert_eq!(scope.project, project_node_id(&p_root));
        assert_eq!(scope.worktrees, vec![wt.clone()], "wt 集随属主带出");

        // wt 路径 → **属主** project（D10 核心：wt 会话归到属主）
        let scope = project_scope(&tree, &wt).expect("wt 路径命中");
        assert_eq!(scope.project, project_node_id(&p_root), "归到属主");
        assert_eq!(scope.worktrees, vec![wt.clone()]);

        // 无 wt 的另一个 project → 空集（不串门）
        let scope = project_scope(&tree, &q_root).expect("另一个 project");
        assert_eq!(scope.project, project_node_id(&q_root));
        assert!(scope.worktrees.is_empty(), "无 wt 集为空");

        // 未知键 → None（调用方退回现口径, 不静默扩范围）
        assert!(project_scope(&tree, std::path::Path::new("/stray")).is_none());
        // 空树 → None（工作区刚开、树未落地）
        assert!(project_scope(&TreeSnapshot::default(), &p_root).is_none());
    }
}
