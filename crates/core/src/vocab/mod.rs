//! 跨域共享词汇与类型化载荷（并入 `app_core::vocab`；原 shared-vocab crate）。
//!
//! 归属规则：**单向消息归调用方**（每个子系统 crate 自带自己的 `contract`
//! 块）；只有被两个及以上子系统共享、无法住在任何一方而不形成编译期互依的
//! 类型才落到本 crate。
//!
//! 内容两块：
//! - 根模块：跨域共享词汇（动作描述符 `ActionDesc` / `ActionChild` /
//!   `ExecutedBy`、会话词汇 `SessionId` / `SessionInfo` / `SessionView`、
//!   id 约定 `composite_id` / `project_node_id` …）
//! - [`payload`]：类型化载荷（change retire-router-vml design D1）
//!
//! 本 crate **零运行时依赖**（允许 `serde` 派生以承载可序列化的共享数据词汇）。

// 类型化载荷 (change retire-router-vml design D1): typed 通路的
// 零拷贝载体。
pub mod panel;
pub mod payload;

pub use panel::{AssetKind, OpenObject, PanelKey, PanelKind, Slot};

// ---- 跨域共享词汇 ----

/// 节点动作由哪一层执行（change asset-subsystem design D6）。
///
/// **必须显式标注，不提供缺省值** —— 缺省会让「忘标」静默降级：
/// 若缺省为 [`ExecutedBy::Service`]，asset 侧忘标会把剪贴板动作送进总线，
/// 而服务在后台线程够不着 GPUI 剪贴板，只能静默失败；若缺省为
/// [`ExecutedBy::View`]，solution 侧忘标会让配置动作绕过服务、
/// **绕过写入口单点**（design D6：这是最坏失败模式）。显式标注 ⇒ 编译期漏标即报错。
///
/// 判据：**执行归属跟着状态走** —— 能力在视图（剪贴板 / OS 集成）就归视图，
/// 状态在服务（solution 配置）就归服务（design D5）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExecutedBy {
    /// 服务执行 —— 视图发 invoke，服务处理并回执。
    Service,
    /// 视图执行 —— 视图直接执行，**不发任何消息**给声明服务。
    View,
}

/// 节点上声明的可用操作（change solution-overview design D3；
/// change asset-subsystem D6 迁入本中立命名空间）。
///
/// **描述符随快照下传** — 右键菜单闭包是同步的, 等不了 ask; 而视图同步读
/// 镜像, 描述符搭快照的车 ⇒ 菜单构建零往返。**label 归服务所有**（契约
/// 从此携带 UI 文案 — 否则视图必须认识每个 id 才能显示, 又耦合回服务）。
///
/// **无缺省值**：漏标 `execution` 的构造无法通过编译 —— 这是本字段
/// 存在的核心保障（design D6）。下列编译失败样例由 doctest 执行，一旦
/// 将来给 `ActionDesc` 加了 `Default` 或缺省分支，它会变绿并报警：
///
/// ```compile_fail
/// use app_core::vocab::ActionDesc;
/// use std::sync::Arc;
/// let _ = ActionDesc {
///     id: "x".into(),
///     label: "y".into(),
///     checked: None,
///     children: Arc::from([]),
/// };
/// ```
///
/// **为何在本 crate**：多个服务都会发布带动作的节点（solution 行、
/// asset 行），共享类型必须落在服务之间，否则 asset 服务会形成对
/// solution 服务的编译期依赖 — 违反本模块文档的「双向共享归本命名空间」。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ActionDesc {
    /// 稳定动作 id — 回执路由键（design D7: 路由按 id 不按文案）。
    pub id: String,
    /// 显示文案 — 服务拥有（design D3）。
    pub label: String,
    /// 开关项当前值; `None` = 非开关。当前值只有服务知道。
    pub checked: Option<bool>,
    /// 由哪一层执行 — **无缺省值**，构造点必须显式给出（design D6）。
    pub execution: ExecutedBy,
    /// 子菜单子项（change solution-git-sync design D3）：非空 ⇒ 视图把该
    /// 动作渲染为子菜单，每项 `node` = 点击时回传的目标节点 id；空 ⇒
    /// 既有平铺项。子项由服务随快照声明（同 label 归服务）。
    pub children: std::sync::Arc<[ActionChild]>,
}

/// [`ActionDesc`] 的子菜单子项 — 点击发 `(node = child.node,
/// action_id = 父动作 id)`，目标寻址与裸路径节点同款（change
/// solution-git-sync design D3）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ActionChild {
    /// 子项显示文案 — 服务拥有（同 ActionDesc::label）。
    pub label: String,
    /// 点击时作为 invoke 的 node 回传（如 worktree 裸路径）。
    pub node: String,
}

// ---------- 会话投影与关闭动词（change workspace-kameo-migration D7） ----------
//
// **为何在本 crate**：workspace 域 VM（双订阅 agent 投影、B2 清场直调）
// 搬进 workspace-subsystem crate 后需要这组词汇；共享类型不住单一服务
// （ActionDesc 同款原则），否则 workspace-subsystem 会对 agent-subsystem 形成
// 编译期依赖。agent-subsystem `contract.rs` 原路径 re-export，既有 use
// 路径零改写。全部 std-only 自包含，守本 crate 零依赖纪律。

/// 会话稳定身份（服务分配；`gpui EntityId` 消亡后的替代，design D4）。
#[derive(
    Clone, Copy, PartialEq, Eq, Hash, Debug, PartialOrd, Ord, serde::Serialize, serde::Deserialize,
)]
pub struct SessionId(pub u64);

impl std::fmt::Display for SessionId {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.0)
    }
}

/// 会话语义状态（与旧 GUI `SessionStatus` 同义，随 change 移入服务侧）：
/// `Starting`（已创建无输出）→ `Running`（已有输出）→ `Exited`（io 终止）。
#[derive(Clone, Copy, PartialEq, Eq, Debug, serde::Serialize, serde::Deserialize)]
pub enum SessionStatus {
    Starting,
    Running,
    Exited,
}

/// 会话复合身份的单元分隔符（U+001F, UNIT SEPARATOR）—— 路径与会话名
/// 理论可含任意字符, 路由不依赖它可分；展示取**最后**一段（`name` 不含它）。
///
/// change `add-handoff-to-implement` design D4：复合身份从宿主词汇升为
/// 跨域共享词汇 —— `agent-subsystem` 的 `QueryAgents` 也必须产出与书信
/// `from.id` **同串**的复合标识, 构造点只能有一个。
pub const ID_SEPARATOR: char = '\u{1f}';

/// 构造会话复合身份 `<project_root><SEP><name>`（唯一构造点, design D4）。
///
/// **宿主/服务自造、对方不解析**：路由一律**重建比较** —— 用
/// `SessionInfo` 重建同一串再 `==`, 分隔符内容不参与判定；只有展示
/// （红条点名会话）才在最后一处分段取 `name`。
///
/// 输入: root — 会话容器根; name — 容器内会话名
/// 输出: 复合串（消费方视为不透明）
pub fn composite_id(root: &std::path::Path, name: &str) -> String {
    format!("{}{}{}", root.to_string_lossy(), ID_SEPARATOR, name)
}

/// project 层节点 id 前缀 — 与 asset 树 `project_id()` 同构
/// （change solution-overview D2: 复用 `project://<path>`）。
///
/// change `add-handoff-to-implement` design D4：project 节点 id 从
/// workspace-subsystem 单侧词汇升为跨域共享词汇 —— `agent-subsystem` 的
/// `QueryAgents` 按它**重建比较**会话归属，构造点只能有一个
/// （`workspace-subsystem` 原路径 re-export，既有 use 零改写）。
pub const PROJECT_NODE_PREFIX: &str = "project://";

/// 构造 project 节点 id（视图渲染与服务回指同一函数）。
pub fn project_node_id(root: &std::path::Path) -> String {
    format!("{PROJECT_NODE_PREFIX}{}", root.display())
}

/// 解析 project 节点 id → 目标 root；语义同 workspace 侧
/// `parse_solution_node`（None = 契约 bug → reject；前缀对但无此 project
/// → `OpError::NoSuch`）。
pub fn parse_project_node(node: Option<&str>) -> Option<std::path::PathBuf> {
    node?
        .strip_prefix(PROJECT_NODE_PREFIX)
        .map(std::path::PathBuf::from)
}

/// 会话归属位置（change `iterate-handoff-forward-dialog` D1）：创建时由
/// 拥有工作区树的一方确定，随会话生命周期存在、随投影送达，字段可序列化
/// （为后续会话持久化做准备）。**不参与复合身份**：路由仍是
/// `composite_id(working_dir, name)`。
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct SessionLocation {
    /// 所属 solution 节点 id（`solution://<name>`；非工作区上下文创建 = `None`）。
    pub solution: Option<String>,
    /// 归属的 project 节点 id（`project://<root>`；未提供时回落工作目录推导）。
    pub project: String,
    /// 创建所在 worktree 路径（project 根创建 = `None`）。
    pub worktree: Option<std::path::PathBuf>,
    /// 工作目录（= 原 `root`；复合身份与容器计数的键）。
    pub working_dir: std::path::PathBuf,
}

impl SessionLocation {
    /// 仅知工作目录时的最小归属：project 由工作目录推导，solution/worktree 缺省。
    pub fn from_working_dir(working_dir: std::path::PathBuf) -> Self {
        Self {
            solution: None,
            project: project_node_id(&working_dir),
            worktree: None,
            working_dir,
        }
    }
}

/// 单会话清单项（列表/徽章/状态栏渲染源）。
///
/// 两轴语义（change `activity-badge-and-quit-intent` design D1）：
/// [`SessionInfo::status`] 是**生命周期**（单调，关闭判决/占位/删除门消费）；
/// [`SessionInfo::busy`] 是**活动位**（非单调，徽章黄/绿专用）——
/// `status == Exited` 时 busy 保留关闭前值，徽章 MUST 先判 status 再看 busy
/// （上游活动观察口同款约束）。
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct SessionInfo {
    pub id: SessionId,
    pub name: String,
    /// 自定义显示名（纯展示，不参与复合身份 `id` 也不改变 `name`）；
    /// `None` = 未设置（展示回落 [`SessionInfo::label`] 的自动名）。
    pub display_name: Option<String>,
    /// 会话归属位置与工作目录（change `iterate-handoff-forward-dialog` D1：
    /// 原 `project_root` 统一为 `location.working_dir`）。
    pub location: SessionLocation,
    pub status: SessionStatus,
    /// 忙闲位：`true` = agent 执行中（流式/工具/压缩），`false` = 等待用户输入。
    pub busy: bool,
}

impl SessionInfo {
    /// 有效展示名（change `add-agent-rename` D1）：`display_name` trim 后非空则
    /// 优先，否则回落自动名 `name`（如 `foo/pi-1`）。展示面与点名文案均匀用它，
    /// 路由永远走 `id`。
    pub fn label(&self) -> &str {
        display_label(self.display_name.as_deref(), &self.name)
    }

    /// 工作目录（= 原 `project_root`；复合身份重建与容器归属用）。
    pub fn working_dir(&self) -> &std::path::Path {
        &self.location.working_dir
    }
}

/// 有效展示名纯函数：`display_name` trim 后非空优先，否则回落 `name`。
pub fn display_label<'a>(display_name: Option<&'a str>, name: &'a str) -> &'a str {
    match display_name.map(str::trim) {
        Some(trimmed) if !trimmed.is_empty() => trimmed,
        _ => name,
    }
}

#[cfg(test)]
mod display_label_tests {
    use super::*;

    #[test]
    fn label_prefers_non_empty_display_name() {
        assert_eq!(display_label(Some("后端重构"), "foo/pi-1"), "后端重构");
    }

    #[test]
    fn label_trims_and_falls_back_to_auto_name() {
        assert_eq!(display_label(None, "foo/pi-1"), "foo/pi-1");
        assert_eq!(display_label(Some(""), "foo/pi-1"), "foo/pi-1");
        assert_eq!(display_label(Some("   "), "foo/pi-1"), "foo/pi-1");
        assert_eq!(display_label(Some("  后端 "), "foo/pi-1"), "后端");
    }

    #[test]
    fn session_info_label_uses_display_name_else_name() {
        let base = SessionInfo {
            id: SessionId(1),
            name: "pi-1".into(),
            display_name: None,
            location: SessionLocation::from_working_dir("/p".into()),
            status: SessionStatus::Starting,
            busy: false,
        };
        assert_eq!(base.label(), "pi-1");
        let renamed = SessionInfo {
            display_name: Some("后端重构".into()),
            ..base.clone()
        };
        assert_eq!(renamed.label(), "后端重构");
        assert_eq!(renamed.id, base.id, "显示名不参与身份");
        assert_eq!(renamed.name, base.name, "显示名不改自动名");
    }
}

#[cfg(test)]
mod session_location_tests {
    use super::*;

    /// change iterate-handoff-forward-dialog 1.1：location 字段齐备且可序列化。
    #[test]
    fn session_location_carries_solution_project_worktree_and_working_dir() {
        fn assert_serde<T: serde::Serialize + for<'de> serde::Deserialize<'de>>() {}
        assert_serde::<SessionLocation>();
        assert_serde::<SessionInfo>();

        let loc = SessionLocation {
            solution: Some("solution://s".into()),
            project: "project:///p".into(),
            worktree: Some("/p/.balabala.worktrees/feat".into()),
            working_dir: "/p/.balabala.worktrees/feat".into(),
        };
        assert_eq!(loc.solution.as_deref(), Some("solution://s"));
        assert_eq!(loc.project, "project:///p");
        assert_eq!(
            loc.worktree.as_deref(),
            Some(std::path::Path::new("/p/.balabala.worktrees/feat"))
        );
        assert_eq!(
            loc.working_dir,
            std::path::PathBuf::from("/p/.balabala.worktrees/feat")
        );

        let info = SessionInfo {
            id: SessionId(1),
            name: "feat/pi-1".into(),
            display_name: None,
            location: loc,
            status: SessionStatus::Running,
            busy: false,
        };
        assert_eq!(
            info.working_dir(),
            std::path::Path::new("/p/.balabala.worktrees/feat")
        );
        assert_eq!(info.label(), "feat/pi-1", "location 不改变展示名");

        let bare = SessionLocation::from_working_dir("/p".into());
        assert_eq!(bare.project, "project:///p", "缺省回落 project_node_id");
        assert_eq!(bare.solution, None);
        assert_eq!(bare.worktree, None);
    }
}

/// 全量会话投影（`sessions_changed` 事件载荷 = 快照，零回程，D10）。
#[derive(Clone, Debug)]
pub struct SessionView {
    pub sessions: std::sync::Arc<[SessionInfo]>,
    pub active: Option<SessionId>,
}

/// 关闭单会话（控制动词；workspace 域 B2 清场跨域消费）。
pub struct CloseReq(pub SessionId);

/// 会话投影事件（事件自带快照）。
#[derive(Clone, Debug)]
pub struct SessionsChanged(pub SessionView);
