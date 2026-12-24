//! solution-config-tab（change tasks 1.x/2.x）：中槽 SolutionConfig 表单签。
//!
//! **change workspace-view-crate-move 3.1 迁入本 crate**（design D2 窄缝
//! 形态对齐 `asset_subsystem::AssetHost`）：面板只表达语义，**不触
//! `宿主根实体` 类型** —— 树镜像预检、行内错误、提交全部经
//! `SolutionConfigHost` 窄缝，宿主实现由 `src/shell` 提供（持宿主
//! 弱引用 + `DomainHandles`）。观测面（字段/方法/
//! 常量/预检）随迁升 `pub`：驱动 `宿主根实体` 的集成测试留 bin 侧
//! （asset 5.5 先例，design D5）。
//!
//! **change solution-multi-project D7**：一份面板两态共用**同一个
//! path 列表编辑器** —— 每行一个输入 + browse + 移除 + 行内预检，外加
//! 加行入口；create 模式再带 name 输入（身份在 create 时填写），edit
//! 模式的 name 是只读行（身份不可编辑），提交携带**整表**成员。
//!
//! specs/center-tabs delta: SolutionConfig tab opens through the add-solution
//! entry — 左槽 add 入口开**应用内签**（不再弹系统 picker），dedup 身份 =
//! 固定 key，独立于文件 path 与 debug section id；specs/project-model delta:
//! Solution creation via the SolutionConfig tab — name 输入 + path 列表 +
//! 预检门控提交，提交成功自关、未提交关闭零写入。
//!
//! 提交仍走 workspace-subsystem invoke（app 缝 `request_create_solution` /
//! `request_configure_solution`，design D3）；成功回执由 `poll_sessions`
//! 消费并 **defer 关签** —— 直接嵌套 `remove_panel` 撞 gpui 租约纪律
//! （`double_lease_panic`），defer 纪律保留；`App::defer` 效果只在外层
//! update 结束后 flush，届时租约已释放。

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use gpui::gpui_kit::base::TestTextExt;
use gpui::gpui_kit::base::dock::{PanelEvent, PanelId};
use gpui::gpui_kit::component::ActiveTheme;
use gpui::gpui_kit::component::dock::{BasePanel, Panel as ComponentPanel};
use gpui::gpui_kit::component::input::{Input, InputState};
use gpui::gpui_kit::prelude::FluentBuilder;
use gpui::gpui_kit::{
    App, AppContext, AsyncApp, ClickEvent, Context, Entity, EventEmitter, FocusHandle, Focusable,
    InteractiveElement, IntoElement, ParentElement, Render, SharedString,
    StatefulInteractiveElement, Styled, Subscription, Task, TestSupportExt, Window, div, px,
};

use crate::contract::{SolutionItem, TreeSnapshot, parse_solution_node, solution_node_id};
use crate::valid_checker::{norm_path, path_taken_excluding};

type ClickListener = Box<dyn Fn(&ClickEvent, &mut Window, &mut App)>;

fn canon_path(p: &Path) -> PathBuf {
    std::fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf())
}

fn gate_projects_of(snap: &TreeSnapshot) -> Vec<(String, Vec<PathBuf>, PathBuf)> {
    snap.hierarchy
        .iter()
        .flat_map(|s| s.projects.iter())
        .map(|p| {
            (
                p.desc.name.clone(),
                p.worktrees.iter().map(|w| canon_path(&w.path)).collect(),
                canon_path(&p.desc.root),
            )
        })
        .collect()
}

fn gate_sessions_of(view: &app_core::vocab::SessionView) -> Vec<(String, PathBuf)> {
    view.sessions
        .iter()
        .map(|s| (s.name.clone(), canon_path(s.working_dir())))
        .collect()
}

/// dedup key（固定身份 — 与文件 path / section id 双双独立;
/// specs/center-tabs: Re-entry selects the single tab）。
pub const SOLUTION_CONFIG_TAB_KEY: &str = "solution-config";

/// 表单模式（change solution-config-panel design D1）：一份面板、两态。
/// - `Create`：add-solution 表单（固定 key `solution-config`, 不变）；
/// - `Edit { node }`：编辑既有 solution, dedup key = solution 节点 id
///   （`solution://<name>`, D2 两个 key 命名空间）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FormMode {
    Create,
    Edit { node: String },
}

/// 预检（specs/project-model: Failed precheck blocks submission）。
///
/// create 模式五项全门控；edit 模式的 name 是只读行（身份），name 两项
/// 恒真，path 三项照算（spec: rows can be added and removed with the
/// creation form's per-row prechecks）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Prechecks {
    /// name 非空。
    pub name_not_empty: bool,
    /// name 不与既有 solution 重名（身份唯一）。
    pub unique_name: bool,
    /// 每个 path 行非空（且至少一行 —— 零 project 不是我们接受的形态）。
    pub paths_not_empty: bool,
    /// 行内无重 + 不与既有 solution / project 根撞（edit 排除自身）。
    pub unique_path: bool,
    /// 每行都是存在的目录（打字输入若不存在, 下次装载会触发
    /// `LoadError::MissingPath` 阻断开区 — spec: Solution load failure…）。
    /// **无 workspace 位置约束**（决策 2026-11-23: root 只需合法）。
    pub existing_dir: bool,
}

/// 三元组等值（flags 逐字, 成员**按归一后的比较键**逐位比）—— 同一目录的
/// 两种写法（写入前 canonicalize、文件里手写的原文）不得互判为脏。
fn same_state(a: &(bool, bool, Vec<String>), b: &(bool, bool, Vec<String>)) -> bool {
    a.0 == b.0
        && a.1 == b.1
        && a.2.len() == b.2.len()
        && a.2
            .iter()
            .zip(b.2.iter())
            .all(|(x, y)| norm_path(Path::new(x)) == norm_path(Path::new(y)))
}

impl Prechecks {
    pub fn all_pass(self) -> bool {
        self.name_not_empty
            && self.unique_name
            && self.paths_not_empty
            && self.unique_path
            && self.existing_dir
    }

    /// 计算预检。
    ///
    /// - `name`：create 来自 name 输入；edit 来自镜像（只读行, 恒过）。
    /// - `rows`：path 行原文（trim 后口径）。
    /// - `exclude`：edit 模式 = 本 solution 的节点 id —— 自己的既有成员
    ///   不算重复（预填的行就是它们, 否则 Save 永关）。
    pub fn compute(
        name: &str,
        rows: &[String],
        tree: Option<&TreeSnapshot>,
        exclude: Option<&str>,
    ) -> Self {
        let name = name.trim();
        let name_not_empty = !name.is_empty();
        let unique_name = name_not_empty
            && !tree.is_some_and(|t| {
                t.solutions.iter().any(|i| {
                    solution_node_id(i.name()) != exclude.unwrap_or("") && i.name() == name
                })
            });

        let trimmed: Vec<&str> = rows.iter().map(|r| r.trim()).collect();
        let paths_not_empty = !trimmed.is_empty() && trimmed.iter().all(|r| !r.is_empty());
        let existing_dir = paths_not_empty
            && trimmed
                .iter()
                .all(|r| std::fs::metadata(r).is_ok_and(|m| m.is_dir()));
        // 比较键过归一（symlink 两种写法 = 同一目录, 与预检源同口径）
        let keys: Vec<PathBuf> = trimmed.iter().map(|r| norm_path(Path::new(r))).collect();
        let mut seen = std::collections::HashSet::new();
        let unique_path = paths_not_empty
            && keys.iter().all(|k| seen.insert(k.clone()))
            && keys.iter().all(|k| !path_taken_excluding(tree, k, exclude));
        Self {
            name_not_empty,
            unique_name,
            paths_not_empty,
            unique_path,
            existing_dir,
        }
    }
}

/// SolutionConfig 表单签实体（PanelView 形态对齐 debug section 签）。
#[allow(dead_code)]
pub struct SolutionConfigPanel {
    /// name 输入（create 用；焦点即签焦点 — spec: Keystrokes follow the
    /// active tab）。edit 模式 name 是只读行, 不经此输入。
    pub name_input: Entity<InputState>,
    /// project path 行（每行一个输入 — design D7 共享编辑器）。
    pub path_rows: Vec<Entity<InputState>>,
    /// 行输入的观察订阅（编辑 → 签重绘 → 预检重算; 与 `path_rows` 等长,
    /// 同步重建）。
    row_subs: Vec<Subscription>,
    /// 创建/编辑时的两个 flag（change solution-create-flags D4）：默认
    /// 勾选 = 硬编码旧值 = 文件缺省口径；面板局部状态（fresh 签回默认，
    /// 创建前无既有 item 可读）。
    pub register_to_asset_manager: bool,
    pub git_enabled: bool,
    /// tab 标题（`title()` 直读, 测试经此断言）。
    pub title: SharedString,
    /// 宿主窄缝（design D2）：预检读源、行内错误、提交全部经它 ——
    /// 面板不触 `宿主根实体` 类型。
    workspace: Arc<dyn app_core::contract::workspace::WorkspaceVm>,
    /// 自身面板身份（= entity_id 派生）, 供摘表比对。
    panel_id: PanelId,
    /// 保持对 name 输入的观察订阅（create 模式; 丢弃即失联）。
    _name_sub: Subscription,
    /// 在途 browse 对话框（面板存续期内保活, drop 即取消）。
    _browse_task: Option<Task<()>>,
    /// 表单模式（design D1）: create 固定 key / edit 每 solution 一签。
    pub mode: FormMode,
    /// edit 模式自己的焦点（design D7）: 无输入可落时 tab 焦点目标是面板
    /// 自己的 handle（create 用 name 输入）。
    focus: FocusHandle,
    /// edit 模式上次预填的 `(register, git, paths)`（design D6 镜像跟随
    /// 规则, change solution-multi-project D7 加入 paths）:
    /// 面板值仍等于它 → 跟随镜像; 不等 → 用户改过, 不踩。
    /// `None` = 尚未预填（edit 签首帧）。
    last_prefill: Option<(bool, bool, Vec<String>)>,
    /// edit 模式 1s 重绘 tick（design D6, `ClangdConfigView` 同形）:
    /// 面板亡即停。create 模式无 tick（自关, 无镜像跟随需求）。
    _mirror_tick: Option<Task<()>>,
}

impl SolutionConfigPanel {
    pub fn new(
        workspace: Arc<dyn app_core::contract::workspace::WorkspaceVm>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let name_input = cx.new(|cx| InputState::new(window, cx));
        let watched = name_input.clone();
        let _name_sub = cx.observe(&watched, |_, _, cx| cx.notify());
        let mut panel = Self {
            name_input,
            path_rows: Vec::new(),
            row_subs: Vec::new(),
            register_to_asset_manager: true,
            git_enabled: true,
            title: SOLUTION_CONFIG_TAB_KEY.into(),
            workspace,
            panel_id: PanelId::from(cx.entity_id()),
            _name_sub,
            _browse_task: None,
            mode: FormMode::Create,
            focus: cx.focus_handle(),
            last_prefill: None,
            _mirror_tick: None,
        };
        // create 起手一行空 path（加行/删行由编辑器承接）
        panel.push_row(String::new(), window, cx);
        panel
    }

    /// edit 模式构造（change solution-config-panel 2.1, design D1）：
    /// 预填自镜像（服务快照, 面板不留副本）, 标题 = 行 label（`名字 ·
    /// 类型`, 与 solution 行同源）。节点不在镜像 → 默认值 + 首帧判
    /// 不可用（2.5）。
    pub fn new_for_solution(
        node: String,
        workspace: Arc<dyn app_core::contract::workspace::WorkspaceVm>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let name_input = cx.new(|cx| InputState::new(window, cx));
        let watched = name_input.clone();
        let _name_sub = cx.observe(&watched, |_, _, cx| cx.notify());
        // 构造发生在开签的 app.update 内 — 同步读宿主镜像会撞 宿主根实体
        // 租约 (entity_map: cannot read while it is already being updated)。
        // 预填由首帧 `follow_mirror` 承接; 标题延后到 update 外补 (defer
        // 面板实体已活, 首帧前落地)。
        let title_fallback = parse_solution_node(Some(&node)).unwrap_or_else(|| node.clone());
        let host_for_defer = Arc::clone(&workspace);
        let node_for_defer = node.clone();
        let this = cx.entity();
        cx.defer(move |cx| {
            let _ = cx;
            let Some(item) = Self::mirror_item(&host_for_defer, &node_for_defer) else {
                return; // 不可用 (2.5): 标题退回 name, 首帧渲染点名行
            };
            let label = format!("{} · {}", item.name(), item.type_name());
            this.update(cx, |panel, cx| {
                panel.title = label.into();
                cx.notify();
            });
        });
        // 1s tick（design D6）: 镜像变 → notify 重绘（脏门随之重估）。
        let tick = cx.spawn(async move |this, cx: &mut AsyncApp| {
            loop {
                cx.background_executor().timer(Duration::from_secs(1)).await;
                let Some(panel) = this.upgrade() else {
                    break; // 面板亡 (关签) — 任务止
                };
                panel.update(cx, |_, cx| cx.notify());
            }
        });
        Self {
            name_input,
            path_rows: Vec::new(),
            row_subs: Vec::new(),
            register_to_asset_manager: true,
            git_enabled: true,
            title: title_fallback.into(),
            workspace,
            panel_id: PanelId::from(cx.entity_id()),
            _name_sub,
            _browse_task: None,
            mode: FormMode::Edit { node },
            focus: cx.focus_handle(),
            last_prefill: None, // 首帧 follow_mirror 承接预填
            _mirror_tick: Some(tick),
        }
    }

    // ---- path 列表编辑器（design D7 共享） ----

    /// 加一行（`value` = 初始值）并挂观察订阅。
    fn push_row(&mut self, value: String, window: &mut Window, cx: &mut Context<Self>) {
        let input = cx.new(|cx| {
            let mut state = InputState::new(window, cx);
            state.set_value(value, window, cx);
            state
        });
        let watched = input.clone();
        let sub = cx.observe(&watched, |_, _, cx| cx.notify());
        self.path_rows.push(input);
        self.row_subs.push(sub);
        cx.notify();
    }

    /// 整表替换行（镜像预填 / 镜像跟随）。
    fn rebuild_rows(&mut self, values: &[String], window: &mut Window, cx: &mut Context<Self>) {
        self.path_rows.clear();
        self.row_subs.clear();
        for v in values {
            self.push_row(v.clone(), window, cx);
        }
    }

    /// 移除一行（按实体身份定位, 不按索引 —— 跨帧不错位）。
    fn remove_row(&mut self, target: &Entity<InputState>, cx: &mut Context<Self>) {
        if let Some(ix) = self.path_rows.iter().position(|r| r == target) {
            self.path_rows.remove(ix);
            if ix < self.row_subs.len() {
                let _ = self.row_subs.remove(ix);
            }
            cx.notify();
        }
    }

    /// 各行原文（trim 后口径, 与预检一致）。
    pub fn row_values(&self, cx: &App) -> Vec<String> {
        self.path_rows
            .iter()
            .map(|r| r.read(cx).value().to_string().trim().to_string())
            .collect()
    }

    /// name 原文（trim 后口径）。
    pub fn name_value(&self, cx: &App) -> String {
        self.name_input
            .read(cx)
            .value()
            .to_string()
            .trim()
            .to_string()
    }

    /// 测试缝：灌 name（create 模式; edit 的 name 是只读行）。
    #[allow(dead_code)] // 非测构建不触碰 — panel_tests 专用缝
    pub fn set_name(&mut self, name: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.name_input
            .update(cx, |state, cx| state.set_value(name, window, cx));
        cx.notify();
    }

    /// 测试缝：灌第 0 行 path（旧行为保形 — 起手就一行）。
    #[allow(dead_code)] // 非测构建不触碰 — panel_tests 专用缝
    pub fn set_path(&mut self, path: &str, window: &mut Window, cx: &mut Context<Self>) {
        if self.path_rows.is_empty() {
            self.push_row(path.to_string(), window, cx);
            return;
        }
        let first = self.path_rows[0].clone();
        first.update(cx, |state, cx| state.set_value(path, window, cx));
        cx.notify();
    }

    /// 测试缝：整表灌行（预填断言 / 多行提交载荷）。
    #[allow(dead_code)]
    pub fn set_paths(&mut self, paths: &[String], window: &mut Window, cx: &mut Context<Self>) {
        self.rebuild_rows(paths, window, cx);
    }

    // ---- 镜像（服务快照, 单份真值） ----

    /// 镜像里该节点的 item（2.1: edit 面板从快照解自己的 solution,
    /// 节点缺席 → `None`）。静态缝: 构造期与渲染期共用。
    /// change solution-multi-project D2: 节点 id 由 `name` 派生。
    fn mirror_item(
        vm: &Arc<dyn app_core::contract::workspace::WorkspaceVm>,
        node: &str,
    ) -> Option<SolutionItem> {
        let tree = Self::tree_of(vm)?;
        tree.solutions
            .iter()
            .find(|i| solution_node_id(i.name()) == node)
            .cloned()
    }

    fn tree_of(vm: &Arc<dyn app_core::contract::workspace::WorkspaceVm>) -> Option<TreeSnapshot> {
        let snap = vm.snapshot();
        snap.tree_view_override
            .clone()
            .or_else(|| snap.tree_view.clone())
    }

    fn tree_view(&self) -> Option<TreeSnapshot> {
        Self::tree_of(&self.workspace)
    }

    fn form_error(&self) -> Option<String> {
        self.workspace.snapshot().sol_config_error.clone()
    }

    fn create_solution(&self, name: String, paths: Vec<PathBuf>, register: bool, git: bool) {
        let snap = self.workspace.snapshot();
        if snap.workspace.is_none() {
            return;
        }
        let tree = snap.tree_view_override.as_ref().or(snap.tree_view.as_ref());
        let dup = tree.is_some_and(|t| {
            crate::create_is_noop(&t.solutions, &name)
                || paths.iter().any(|p| {
                    crate::path_taken(&t.solutions, p)
                        || t.tree().projects.iter().any(|proj| proj.root == *p)
                })
        });
        if dup {
            return;
        }
        let ok = self.workspace.op(
            crate::ActionInvoke {
                node: None,
                action_id: crate::contract::ACTION_CREATE.to_string(),
                args: Some(app_core::vocab::payload::Payload::new(
                    crate::contract::CreateReq {
                        name,
                        paths,
                        register_to_asset_manager: Some(register),
                        git_enabled: Some(git),
                    },
                )),
            },
            "添加 solution".to_string(),
        );
        if ok {
            self.workspace.form_start();
        } else {
            let msg = "添加 solution 失败: workspace vm 不可达".to_string();
            self.workspace.form_fail(msg);
        }
    }

    fn configure_solution(&self, node: &str, register: bool, git: bool, paths: Vec<PathBuf>) {
        let snap = self.workspace.snapshot();
        if snap.workspace.is_none() {
            return;
        }
        let tree = snap.tree_view_override.as_ref().or(snap.tree_view.as_ref());
        let stored: Vec<PathBuf> = tree
            .and_then(|t| {
                t.solutions
                    .iter()
                    .find(|i| solution_node_id(i.name()) == node)
                    .map(|i| i.paths().to_vec())
            })
            .unwrap_or_default();
        let fresh: Vec<PathBuf> = paths.iter().map(|p| canon_path(p)).collect();
        let removed: Vec<PathBuf> = stored
            .iter()
            .filter(|p| !fresh.contains(&canon_path(p)))
            .map(|p| canon_path(p))
            .collect();
        let projects = tree.map(gate_projects_of).unwrap_or_default();
        let sessions = snap
            .sessions_view
            .as_ref()
            .map(gate_sessions_of)
            .unwrap_or_default();
        if let Some((proj, busy)) = crate::vm::removal_gate(&removed, &projects, &sessions) {
            let msg = format!("配置 solution失败: {proj} 下有 agent 会话 ({busy})");
            self.workspace.reject(msg);
            return;
        }
        let _ = self.workspace.op(
            crate::ActionInvoke {
                node: Some(node.to_string()),
                action_id: crate::contract::ACTION_CONFIGURE.to_string(),
                args: Some(app_core::vocab::payload::Payload::new(
                    crate::contract::ConfigureReq {
                        register_to_asset_manager: Some(register),
                        git_enabled: Some(git),
                        paths: Some(paths),
                    },
                )),
            },
            "配置 solution".to_string(),
        );
    }

    /// edit 模式的镜像 item（节点不在快照 → `None`, 2.5 不可用态）。
    pub fn mirror_item_for(&self, _cx: &App) -> Option<SolutionItem> {
        let FormMode::Edit { node } = &self.mode else {
            return None;
        };
        Self::mirror_item(&self.workspace, node)
    }

    /// edit 模式的镜像对 (register, git)（2.1）。
    pub fn mirror_pair(&self, cx: &App) -> Option<(bool, bool)> {
        let item = self.mirror_item_for(cx)?;
        Some((item.register_to_asset_manager(), item.git_enabled()))
    }

    /// 镜像成员列表（原文 display 口径, 与行值同形可比）。
    pub fn mirror_paths(&self, cx: &App) -> Option<Vec<String>> {
        let item = self.mirror_item_for(cx)?;
        Some(
            item.paths()
                .iter()
                .map(|p| p.display().to_string())
                .collect(),
        )
    }

    /// 镜像三元组（脏门与跟随的比较键, 成员取**存储原文** —— 预填照抄
    /// 文件里的写法, 比较另过归一, 见 [`same_state`]）。
    fn mirror_state(&self, cx: &App) -> Option<(bool, bool, Vec<String>)> {
        let item = self.mirror_item_for(cx)?;
        Some((
            item.register_to_asset_manager(),
            item.git_enabled(),
            item.paths()
                .iter()
                .map(|p| p.display().to_string())
                .collect(),
        ))
    }

    /// 面板当前三元组（行原文）。
    fn form_state(&self, cx: &App) -> (bool, bool, Vec<String>) {
        (
            self.register_to_asset_manager,
            self.git_enabled,
            self.row_values(cx),
        )
    }

    /// 脏门（design D5）: 面板值 vs 同帧读到的镜像。不可用 → false
    /// （Save 关, 2.5 不提交陈旧目标）。create 模式不用（走预检）。
    pub fn is_dirty(&self, cx: &App) -> bool {
        let Some(mirror) = self.mirror_state(cx) else {
            return false;
        };
        !same_state(&self.form_state(cx), &mirror)
    }

    /// 镜像跟随（design D6 + D7）: 面板值仍等于上次预填 → 跟随镜像;
    /// 用户改过（≠ last_prefill）→ 不踩。面板值已与镜像一致 → 重基
    /// last_prefill（提交落地后镜像追平, 脏门自关, 后续变更继续跟随）。
    /// 首帧（`last_prefill = None`）→ 直接预填。
    fn follow_mirror(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(mirror) = self.mirror_state(cx) else {
            return; // 不可用: 保留表单值, 门已关
        };
        if self.last_prefill.is_none() {
            self.apply_state(&mirror, window, cx);
            self.last_prefill = Some(mirror);
            return;
        }
        let cur = self.form_state(cx);
        if same_state(&cur, &mirror) {
            self.last_prefill = Some(cur);
        } else if self.last_prefill.as_ref() == Some(&cur) {
            self.apply_state(&mirror, window, cx);
            self.last_prefill = Some(mirror);
        }
    }

    /// 把镜像三元组落到面板（flags 直写, 行表只在真变时重建 —— 重建会
    /// 换输入实体, 用户正在打字的行不能白挨）。
    fn apply_state(
        &mut self,
        state: &(bool, bool, Vec<String>),
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.register_to_asset_manager = state.0;
        self.git_enabled = state.1;
        if self.row_values(cx) != state.2 {
            self.rebuild_rows(&state.2, window, cx);
        }
        cx.notify();
    }

    // ---- 预检与门控 ----

    /// 预检（每帧读树快照 — mirror 单份真值, view 不留副本）。
    ///
    /// edit 模式: name 取镜像（只读行, 恒过）, `exclude` = 本节点（自己
    /// 的既有成员不算重复）。
    pub fn prechecks(&self, cx: &App) -> Prechecks {
        let tree = self.tree_view();
        let (name, exclude) = match &self.mode {
            FormMode::Create => (self.name_value(cx), None),
            FormMode::Edit { node } => (
                self.mirror_item_for(cx)
                    .map(|i| i.name().to_string())
                    .unwrap_or_default(),
                Some(node.as_str()),
            ),
        };
        Prechecks::compute(&name, &self.row_values(cx), tree.as_ref(), exclude)
    }

    /// 提交门控（design D1 两态）: create = 预检全过（spec: enable
    /// submission only while they all pass）; edit = 脏 **且** 预检过
    /// （spec: enabled only while the form differs from the service's
    /// values + rows carry the creation form's per-row prechecks）。
    pub fn can_submit(&self, cx: &App) -> bool {
        match &self.mode {
            FormMode::Create => self.prechecks(cx).all_pass(),
            FormMode::Edit { .. } => self.is_dirty(cx) && self.prechecks(cx).all_pass(),
        }
    }

    /// 行内预检文案（`path 1: ok` / `path 1: not a directory`）——
    /// 只列首个不过项, 全过 = `ok`。词表刻意与聚合行错开（`path not
    /// empty` 等只出现在 create 的聚合行）, 测试断言两套词不互撞。
    pub fn row_status(&self, cx: &App, ix: usize) -> String {
        let raw = self
            .path_rows
            .get(ix)
            .map(|r| r.read(cx).value().to_string())
            .unwrap_or_default();
        let value = raw.trim();
        let reason = if value.is_empty() {
            "empty"
        } else if !std::fs::metadata(value).is_ok_and(|m| m.is_dir()) {
            "not a directory"
        } else if !self.prechecks(cx).unique_path {
            "duplicate"
        } else {
            return format!("path {}: ok", ix + 1);
        };
        format!("path {}: {reason}", ix + 1)
    }

    /// 测试缝：加一行（task 3.1 加行面）。
    #[allow(dead_code)]
    pub fn add_path_row(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.push_row(String::new(), window, cx);
    }

    /// 测试缝：删第 `ix` 行（task 3.1 删行面）。
    #[allow(dead_code)]
    pub fn remove_path_row(&mut self, ix: usize, cx: &mut Context<Self>) {
        if let Some(row) = self.path_rows.get(ix).cloned() {
            self.remove_row(&row, cx);
        }
    }

    /// 填入 path（测试缝, 见上）。
    /// 提交（click 监听器与测试共用缝; 走宿主缝 → app 缝 → invoke,
    /// design D3）。两个勾选值与整表成员原样透传。
    pub fn submit(&mut self, cx: &mut Context<Self>) {
        if !self.can_submit(cx) {
            return; // spec: submission is disabled … failing precheck shown
        }
        let paths: Vec<PathBuf> = self
            .row_values(cx)
            .iter()
            .map(|raw| norm_path(Path::new(raw)))
            .collect();
        let register = self.register_to_asset_manager;
        let git = self.git_enabled;
        // edit 模式（design D1）: 一次 configure 携带两面值 + 整表成员,
        // 不自关（spec: SHALL stay open after submitting）。
        if let FormMode::Edit { node } = self.mode.clone() {
            self.configure_solution(&node, register, git, paths);
            return;
        }
        let name = self.name_value(cx);
        self.create_solution(name, paths, register, git);
    }
}

impl BasePanel for SolutionConfigPanel {
    fn panel_name(&self) -> &'static str {
        "solution-config"
    }
    fn closable(&self, _: &App) -> bool {
        true // specs/center-tabs delta: 表单签可关
    }
    /// 签被关闭（用户 × 或成功自关的 remove 落地）→ 摘 dedup（open_tabs 按
    /// panel_id retain）+ 清面板句柄, 同签可重开 fresh（specs/center-tabs:
    /// Closing the form reopens fresh）。
    fn on_removed(&mut self, _window: &mut Window, _cx: &mut Context<Self>) {
        // task 3.5 (D20): 回边唯一 —— LayoutChanged 对差, 无表可摘。
    }
}

impl ComponentPanel for SolutionConfigPanel {
    fn title(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        div().text_sm().child(self.title.clone())
    }
    fn title_bar(&self, _: &App) -> bool {
        false // 与 viewer/debug 同款 chrome 策略
    }
    fn inner_padding(&self, _: &App) -> bool {
        false // 表单自控布局
    }
}

impl EventEmitter<PanelEvent> for SolutionConfigPanel {}

impl Focusable for SolutionConfigPanel {
    /// 焦点（design D7）: edit = 面板自己的 handle（无输入可落, tab 焦点
    /// 不能落空）; create = name 输入（签切换交焦即落进表单 — 键盘/IME
    /// 随 active tab 走）。
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        match &self.mode {
            FormMode::Edit { .. } => self.focus.clone(),
            FormMode::Create => self.name_input.read(cx).focus_handle(cx),
        }
    }
}

impl Render for SolutionConfigPanel {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme_muted = cx.theme().muted_foreground;
        let theme_danger = cx.theme().danger;
        let theme_hover = cx.theme().list_hover;
        let edit = matches!(self.mode, FormMode::Edit { .. });
        // edit: 镜像跟随 (design D6) — 面板值未被手改才跟随, 之后再算脏门
        if edit {
            self.follow_mirror(window, cx);
        }
        let pre = self.prechecks(cx);
        // 门控两态 (design D1): create = 预检; edit = 脏 + 预检。不可用
        // 节点 → mirror None → false。
        let blocked = !self.can_submit(cx);
        // edit: 节点不在快照 (2.5 不可用态) — Save 关 + 点名行。
        let unavailable = if edit {
            self.mirror_item_for(cx).is_none()
        } else {
            false
        };
        let status = |ok: bool| if ok { "ok" } else { "fail" };

        // browse: rfd 只填该行输入, 不直连提交（task 2.2）。取消 picker →
        // 早退, 输入与文件均不变（specs/project-model: Cancelled picker
        // writes nothing — headed 冒烟覆盖, task 4.2）。

        let on_submit: ClickListener = Box::new(cx.listener(move |this, _ev, _window, cx| {
            this.submit(cx);
        }));

        // 加行（design D7）—— browse / 删行的 listener 都按**行实体**
        // 定位, 跨帧不错位。
        let on_add_row: ClickListener = Box::new(cx.listener(move |this, _ev, window, cx| {
            this.push_row(String::new(), window, cx);
        }));

        // 创建/编辑时的两个 flag（change solution-create-flags D4）：面板
        // 局部状态, 默认勾选；文案与右键菜单同词 (D3 — 同概念同说法)。
        // id 挂测试观测/点击口 (同 error 行款: 按 id 断言, 不按文案)。
        let on_toggle_register: ClickListener =
            Box::new(cx.listener(move |this, _ev, _window, cx| {
                this.register_to_asset_manager = !this.register_to_asset_manager;
                cx.notify();
            }));
        let on_toggle_git: ClickListener = Box::new(cx.listener(move |this, _ev, _window, cx| {
            this.git_enabled = !this.git_enabled;
            cx.notify();
        }));
        let flag_row = |id: &'static str, label: &'static str, on: bool, click: ClickListener| {
            let text = format!("[{}] {label}", if on { "x" } else { " " });
            div()
                .id(id)
                .test_support() // 观测注册: 点击/断言按 id (error 行同款)
                .cursor_pointer()
                .flex()
                .flex_row()
                .items_center()
                .gap_2()
                .text_xs()
                .text_color(theme_muted)
                .on_click(click)
                .child(div().child(text.clone()).test_text(text))
        };

        let row = |label: &str, ok: bool| -> String { format!("{label}: {}", status(ok)) };
        // child 才是绘制, test_text 只是记录 (texts() 只收录 test_text) —
        // 双挂: 真机有字 + 测试可断言 (workspace-overview 同款)
        let row_name_empty = row("name not empty", pre.name_not_empty);
        let row_name_uniq = row("unique name", pre.unique_name);
        let row_empty = row("path not empty", pre.paths_not_empty);
        let row_uniq = row("unique solution", pre.unique_path);
        let row_dir = row("existing directory", pre.existing_dir);
        // 提交钮文案两态 (design D1 表): create = add solution,
        // edit = save (spec: submission is disabled …)。
        let submit_text = if edit { "save" } else { "add solution" };
        let unavailable_text = match &self.mode {
            FormMode::Edit { node } if unavailable => {
                format!("solution unavailable: {node}")
            }
            _ => String::new(),
        };

        // ---- path 行（design D7 共享编辑器）----
        let mut path_rows_el = Vec::new();
        for ix in 0..self.path_rows.len() {
            let row_input = self.path_rows[ix].clone();
            let status_text = self.row_status(cx, ix);
            let on_browse: ClickListener = Box::new(cx.listener({
                let row = row_input.clone();
                move |this, _ev, _window, cx| {
                    let row_input = row.clone();
                    let task = cx.spawn(async move |this, cx: &mut AsyncApp| {
                        // 门控外壳 (change no-native-dialogs-in-tests): 测试
                        // 构建回 None = 取消, 不弹原生 picker。
                        let Some(picked) = super::native_pick_folder().await else {
                            return; // 取消: 不改输入
                        };
                        let path = std::fs::canonicalize(&picked).unwrap_or(picked);
                        let text = path.to_string_lossy().into_owned();
                        this.update(cx, |_, cx| {
                            let panel_id = cx.entity().entity_id();
                            // update_in 需 VisualContext (AsyncWindow 等专用
                            // 上下文), Context<T> 走 with_window 拿 window +
                            // &mut App 直改
                            cx.with_window(panel_id, move |window, cx| {
                                row_input.update(cx, |state, cx| state.set_value(text, window, cx));
                            });
                            cx.notify();
                        })
                        .ok();
                    });
                    this._browse_task = Some(task);
                }
            }));
            let on_remove: ClickListener = Box::new(cx.listener({
                let row = row_input.clone();
                move |this, _ev, _window, cx| {
                    this.remove_row(&row, cx);
                }
            }));
            let cell_id = format!("solution-config-path-{ix}");
            let browse_id = format!("solution-config-browse-{ix}");
            let remove_id = format!("solution-config-path-remove-{ix}");
            let status_id = format!("solution-config-path-status-{ix}");
            let cell = div()
                .id(cell_id)
                .test_support()
                .flex()
                .flex_row()
                .gap_1()
                .items_center()
                .child(Input::new(&row_input).w_full())
                .child(
                    div()
                        .id(browse_id)
                        .cursor_pointer()
                        .px_2()
                        .py_1()
                        .rounded_md()
                        .border_1()
                        .border_color(cx.theme().border)
                        .hover(|style| style.bg(theme_hover))
                        .text_xs()
                        .text_color(theme_muted)
                        .on_click(on_browse)
                        .child(div().child("browse…").test_text("browse…")),
                )
                .child(
                    div()
                        .id(remove_id)
                        .test_support()
                        .cursor_pointer()
                        .px_2()
                        .py_1()
                        .rounded_md()
                        .border_1()
                        .border_color(cx.theme().border)
                        .hover(|style| style.bg(theme_hover))
                        .text_xs()
                        .text_color(theme_danger)
                        .on_click(on_remove)
                        .child(div().child("×").test_text("×")),
                );
            path_rows_el.push(
                div()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(cell)
                    .child(
                        div()
                            .id(status_id)
                            .test_support()
                            .text_xs()
                            .text_color(if status_text.ends_with("ok") {
                                theme_muted
                            } else {
                                theme_danger
                            })
                            .child(div().child(status_text.clone()).test_text(status_text)),
                    )
                    .into_any_element(),
            );
        }

        let root = div()
            .id("solution-config-pane")
            .test_support()
            // edit 自己的焦点目标 (design D7): 无输入可落时, 根 div track
            // 面板 handle; create 不挂 (焦点仍是 name 输入)。
            .when(edit, |e| e.track_focus(&self.focus))
            .size_full()
            .bg(cx.theme().background)
            .child(
                div()
                    .flex()
                    .flex_row()
                    .gap_6()
                    .p_4()
                    // 左栏: name + path 列表编辑器
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap_2()
                            .w(px(420.))
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(theme_muted)
                                    .child(div().child("solution name").test_text("solution name")),
                            )
                            // edit: 只读 name 行 (身份不可编辑, D7)
                            .children(edit.then(|| {
                                let name = self
                                    .mirror_item_for(cx)
                                    .map(|i| i.name().to_string())
                                    .unwrap_or_default();
                                div()
                                    .id("solution-config-name-ro")
                                    .test_support()
                                    .text_xs()
                                    .text_color(theme_muted)
                                    .child(div().child(name.clone()).test_text(name))
                            }))
                            .children((!edit).then(|| Input::new(&self.name_input).w_full()))
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(theme_muted)
                                    .child(div().child("project paths").test_text("project paths")),
                            )
                            .children(path_rows_el)
                            .child(
                                div()
                                    .id("solution-config-path-add")
                                    .test_support()
                                    .cursor_pointer()
                                    .px_2()
                                    .py_1()
                                    .rounded_md()
                                    .border_1()
                                    .border_color(cx.theme().border)
                                    .hover(|style| style.bg(theme_hover))
                                    .text_xs()
                                    .text_color(theme_muted)
                                    .on_click(on_add_row)
                                    .child(div().child("+ add path").test_text("+ add path")),
                            ),
                    )
                    // 右栏: 两个 flag + 预检 + 提交 + 行内错误
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap_2()
                            .child(flag_row(
                                "solution-config-flag-register",
                                "注册到资产树",
                                self.register_to_asset_manager,
                                on_toggle_register,
                            ))
                            .child(flag_row(
                                "solution-config-flag-git",
                                "git 管理",
                                self.git_enabled,
                                on_toggle_git,
                            ))
                            // name 预检两行 (create only — edit 的 name 是
                            // 只读身份行)
                            .children((!edit).then(|| {
                                div().flex().flex_col().gap_1().child(
                                    div()
                                        .flex()
                                        .flex_col()
                                        .gap_1()
                                        .child(
                                            div()
                                                .child(row_name_empty.clone())
                                                .test_text(row_name_empty.clone()),
                                        )
                                        .child(
                                            div()
                                                .child(row_name_uniq.clone())
                                                .test_text(row_name_uniq.clone()),
                                        ),
                                )
                            }))
                            // path 聚合预检三行 (create only; edit 的行内
                            // 预检走每行 status 行)
                            .children((!edit).then(|| {
                                div().flex().flex_col().gap_1().child(
                                    div()
                                        .flex()
                                        .flex_col()
                                        .gap_1()
                                        .child(
                                            div()
                                                .child(row_empty.clone())
                                                .test_text(row_empty.clone()),
                                        )
                                        .child(
                                            div()
                                                .child(row_uniq.clone())
                                                .test_text(row_uniq.clone()),
                                        )
                                        .child(
                                            div().child(row_dir.clone()).test_text(row_dir.clone()),
                                        ),
                                )
                            }))
                            // edit: 节点不在快照 → 点名行 (spec: the tab
                            // states that the solution is unavailable)。
                            .children(unavailable.then(|| {
                                div()
                                    .id("solution-config-unavailable")
                                    .test_support()
                                    .text_xs()
                                    .text_color(theme_danger)
                                    .child(
                                        div()
                                            .child(unavailable_text.clone())
                                            .test_text(unavailable_text.clone()),
                                    )
                            }))
                            .child(
                                div()
                                    .id("solution-config-submit")
                                    .cursor_pointer()
                                    .px_2()
                                    .py_1()
                                    .rounded_md()
                                    .border_1()
                                    .border_color(cx.theme().border)
                                    .hover(|style| style.bg(theme_hover))
                                    .text_xs()
                                    .text_color(if blocked {
                                        theme_muted
                                    } else {
                                        cx.theme().accent
                                    })
                                    .on_click(on_submit)
                                    .child(div().child(submit_text).test_text(submit_text)),
                            )
                            // 行内错误是 create 的回执面 (design D8: edit 不写
                            // form_error) — edit 不渲染, 失败走 notice 红条。
                            .children((!edit).then(|| self.form_error()).flatten().map(|err| {
                                div()
                                    // 观测锚点: 行内错误可见性按 **id**
                                    // 断言, 不按文案 (design D7 — label
                                    // 只是显示, 文案匹配是同一个坏味道)
                                    .id("solution-config-error")
                                    .test_support()
                                    .text_xs()
                                    .text_color(theme_danger)
                                    .child(div().test_text(err.clone()))
                                    .child(err)
                            })),
                    ),
            );
        root.into_any_element()
    }
}
