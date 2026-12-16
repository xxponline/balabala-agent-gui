//! 右槽书信面板（change add-missive-service design D10；形态对齐
//! `asset_service::view::AssetOverview`）。
//!
//! 面板只做**显示**：读服务推来的视图镜像（`missive.changed` → 主 crate
//! `Domains` 镜像），把中立 DTO 适配成 gpui 元素。数据语义（状态机、因果链、持久化）
//! 全在服务端 —— 本模块零业务规则。
//!
//! chrome（dock-layout spec 修订）：header = 标题 + 计数 + `×`；body = 空态 /
//! 书信行（标题 + 发送方→接收方 + 状态）。
//!
//! **无过滤控件**：视图显示当前工作区全部 `new` / `processing` 书信
//! （spec: missive-view / View is scoped to the workspace with no filtering）。

use std::sync::Arc;

use gpui_kit::base::TestTextExt;
use gpui_kit::component::ActiveTheme;
use gpui_kit::component::dock::{BasePanel, Panel, PanelEvent};
use gpui_kit::component::menu::{ContextMenuExt, PopupMenuItem};
use gpui_kit::*;

use crate::contract::{ACTION_FORWARD, MissiveInfo, MissiveSnapshot, Status};

/// 转发候选（面板词汇；生产由 `agent_service::contract::AgentInfo` 适配 ——
/// 面板 crate 不认识 agent 服务类型）。`id` = 复合身份（dispatch 锚），
/// `name` = 展示名（选择栏按它列出）。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AgentCandidate {
    /// 复合身份（与书信 `from.id` 同串）。
    pub id: String,
    /// 展示名。
    pub name: String,
}

/// 转发选择栏（change add-handoff-to-implement 5.2/5.3）：`转发` 激活
/// 弹出，候选 = `QueryAgents(project, idle)` 回填；**空列表就空列表 ——
/// 无创建入口**（exploration 决议 #13）。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ForwardPopup {
    /// 目标交接书信（dispatch 锚）。
    pub missive_id: i64,
    /// 候选（按 name 展示；查询回填前为空）。
    pub candidates: Vec<AgentCandidate>,
    /// 查询在途（首帧 loading 文案）。
    pub loading: bool,
}

/// 面板 → GUI 宿主的**窄缝**（形态对齐 `AssetHost` / `LuaHost`）：
/// 面板只表达语义，不触 `TerminalApp` 类型 —— 因此可以住在库 crate 里。
pub trait MissiveHost: Send + Sync + 'static {
    /// 右 dock 是否开着 —— 未渲染时跳过同步工作。
    fn right_dock_open(&self, cx: &App) -> bool;

    /// 书信视图镜像（`missive.changed` 推来的纯数据快照）。
    fn missive_view(&self, cx: &App) -> Option<MissiveSnapshot>;

    /// 把键盘焦点交回当前中心面板。
    fn focus_active_center_panel(&self, window: &mut Window, cx: &mut App);

    /// 关闭右 dock。
    fn close_right_dock(&self, window: &mut Window, cx: &mut App);

    /// 打开该书信的链详情签（add-missive-chain-detail D4：点击缝 ——
    /// 面板只表达语义，经 app 漏斗转达 detail 域）。
    fn open_missive(&self, id: i64, cx: &mut App);

    /// 转发候选查询（change add-handoff-to-implement 5.2）：
    /// `QueryAgents(project = 书信 project, idle)` 的**异步回执** ——
    /// 候选按 name 展示；空列表 = 无可用会话（无创建入口）。
    /// 生产走服务 typed ask，测试桩即刻回。
    fn forward_candidates(
        &self,
        project: Option<String>,
        cx: &App,
    ) -> tokio::sync::oneshot::Receiver<Result<Vec<AgentCandidate>, String>>;

    /// 提交一次转发（5.3：`{missive_id, agent_id}` 一次 dispatch ——
    /// 视图**不自行送达/记录**，行状态随快照回来）。
    fn forward_missive(&self, missive_id: i64, agent_id: String, cx: &mut App);
}

/// 右槽书信面板实体。
pub struct MissivesPanel {
    host: Arc<dyn MissiveHost>,
    /// `Focusable` 契约要求（dock 交互会聚焦此 handle）。
    focus: FocusHandle,
    /// 最近同步的视图代数（观测/测试用；相等 = 零工作）。
    pub last_generation: Option<u64>,
    /// 观测面：真正同步过镜像的次数（未渲染期间不推进）。
    pub view_pulls: usize,
    /// 是否显示已完成书信（`PhaseDone` / `Done` 历史面）。
    ///
    /// 视图本地状态：默认关闭（行动面优先）；这是**可见性模式**，不是按
    /// solution/project/sender 的过滤（spec: no filtering）。
    pub show_finished: bool,
    /// 转发选择栏（`None` = 未开；开合全在视图，spec: the forward entry
    /// opens an agent selection）。
    pub forward: Option<ForwardPopup>,
    /// 候选查询任务（gpui `Task` drop 即取消 —— 开新栏前先接旧的）。
    forward_task: Option<Task<()>>,
}

impl MissivesPanel {
    /// 构造面板。
    pub fn new(host: Arc<dyn MissiveHost>, cx: &mut Context<Self>) -> Self {
        Self {
            host,
            focus: cx.focus_handle(),
            last_generation: None,
            view_pulls: 0,
            show_finished: false,
            forward: None,
            forward_task: None,
        }
    }

    /// 打开转发选择栏（`转发` 菜单项激活；spec: Activating 转发 SHALL open
    /// a selection popup）：候选经宿主 `QueryAgents` 异步回填 —— 面板自己
    /// 不查服务、不送达、不记录。
    pub fn open_forward(&mut self, missive_id: i64, cx: &mut Context<Self>) {
        let project = self.snapshot(cx).and_then(|snap| {
            snap.missives
                .iter()
                .chain(snap.finished.iter())
                .find(|m| m.id == missive_id)
                .and_then(|m| m.project.clone())
        });
        self.forward = Some(ForwardPopup {
            missive_id,
            candidates: Vec::new(),
            loading: true,
        });
        let rx = self.host.forward_candidates(project, cx);
        self.forward_task = Some(cx.spawn(async move |this, cx: &mut AsyncApp| {
            let result = rx
                .await
                .unwrap_or_else(|_| Err("候选查询中断".to_string()))
                .unwrap_or_default();
            let _ = this.update(cx, |panel, cx| {
                // 只回填仍开着的同一栏（换栏/关栏即弃旧回执）。
                if let Some(popup) = panel.forward.as_mut()
                    && popup.missive_id == missive_id
                {
                    popup.candidates = result;
                    popup.loading = false;
                }
                cx.notify();
            });
        }));
        cx.notify();
    }

    /// 收起转发选择栏（选中即 dispatch 后调用；也用于显式关闭）。
    pub fn close_forward(&mut self, cx: &mut Context<Self>) {
        self.forward = None;
        self.forward_task = None;
        cx.notify();
    }

    /// 切换"显示已完成"（header 按钮与测试共用缝）。
    pub fn toggle_finished(&mut self, cx: &mut Context<Self>) {
        self.show_finished = !self.show_finished;
        cx.notify();
    }

    /// 镜像读取（无镜像 = 空视图）。
    fn snapshot(&self, cx: &App) -> Option<MissiveSnapshot> {
        self.host.missive_view(cx)
    }

    /// 数据变化入口（`notify_panels` 转发）：dock 关闭 = 面板未渲染 →
    /// 跳过同步工作；开着则按代数做 O(1) 失效检测后重绘。
    pub fn on_data_changed(&mut self, cx: &mut Context<Self>) {
        if !self.host.right_dock_open(cx) {
            return;
        }
        self.sync_generation(cx);
        cx.notify();
    }

    /// 代数同步：代数变化才记为一次视图拉取。
    fn sync_generation(&mut self, cx: &App) {
        let Some(snapshot) = self.snapshot(cx) else {
            return;
        };
        if self.last_generation == Some(snapshot.generation) {
            return;
        }
        self.last_generation = Some(snapshot.generation);
        self.view_pulls += 1;
    }
}

impl BasePanel for MissivesPanel {
    fn panel_name(&self) -> &'static str {
        "missive-view"
    }
    fn closable(&self, _: &App) -> bool {
        false // 关的是 dock 不是 panel
    }
    fn zoomable(&self, _: &App) -> bool {
        false
    }
}

impl Panel for MissivesPanel {
    /// 右槽 tab 显示名（默认实现是 "Unnamed"）。
    fn title(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        div().text_sm().child("书信").test_text("书信")
    }
    fn title_bar(&self, _: &App) -> bool {
        false // 自带 header chrome
    }
    fn inner_padding(&self, _: &App) -> bool {
        false
    }
}

impl EventEmitter<PanelEvent> for MissivesPanel {}

impl Focusable for MissivesPanel {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Render for MissivesPanel {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // 渲染路径惰性补同步（隐藏期间错过的失效在重开时补齐）。
        self.sync_generation(cx);
        let host_refocus = self.host.clone();
        let weak_self = cx.weak_entity();
        let snapshot = self.snapshot(cx).unwrap_or_default();
        let muted = cx.theme().muted_foreground;
        let danger = cx.theme().danger;
        let border = cx.theme().border;
        let accent = cx.theme().accent;
        let count = snapshot.missives.len();
        let show_finished = self.show_finished;
        let finished_count = snapshot.finished.len();

        let body =
            if snapshot.missives.is_empty() && !(show_finished && !snapshot.finished.is_empty()) {
                div()
                    .id("missives-empty")
                    .test_support()
                    .flex_1()
                    .w_full()
                    .flex()
                    .flex_col()
                    .items_center()
                    .justify_center()
                    .gap_1()
                    .text_sm()
                    .text_color(muted)
                    .child("no active missives")
                    .test_text("no active missives")
                    .child("新建的书信会出现在这里")
                    .into_any_element()
            } else {
                let mut rows: Vec<AnyElement> = {
                    let host_rows = host_refocus.clone();
                    snapshot
                        .missives
                        .iter()
                        .map(|missive| {
                            let host = host_rows.clone();
                            missive_row(missive, muted, accent, host, missive.id, weak_self.clone())
                        })
                        .collect()
                };
                if show_finished && !snapshot.finished.is_empty() {
                    rows.push(
                        div()
                            .id("missives-finished-header")
                            .test_support()
                            .w_full()
                            .px_3()
                            .py_1()
                            .text_xs()
                            .text_color(muted)
                            .child(format!("已完成 ({finished_count})"))
                            .test_text(format!("已完成 ({finished_count})"))
                            .into_any_element(),
                    );
                    rows.extend({
                        let host_rows = host_refocus.clone();
                        snapshot
                            .finished
                            .iter()
                            .map(|missive| {
                                let host = host_rows.clone();
                                missive_row(missive, muted, accent, host, missive.id, weak_self.clone())
                            })
                            .collect::<Vec<_>>()
                    });
                }
                div()
                    .id("missives-list")
                    .test_support()
                    .flex_1()
                    .min_h(px(0.))
                    .w_full()
                    .flex()
                    .flex_col()
                    .overflow_y_scroll()
                    .children(rows)
                    .into_any_element()
            };

        let forward = self.forward.clone();
        let host_forward = self.host.clone();
        div()
            .id("missives-root")
            .test_support()
            // 定位上下文：转发选择栏叠层的锚（scroll 同款 relative 配对）。
            .relative()
            .size_full()
            .flex()
            .flex_col()
            // 点击冒泡：把键盘交回 active center tab（asset 面板同款纪律）。
            .on_click(cx.listener(move |_, _event: &ClickEvent, window, cx| {
                host_refocus.focus_active_center_panel(window, cx);
            }))
            .child(
                div()
                    .id("missives-header")
                    .test_support()
                    .w_full()
                    .flex()
                    .items_center()
                    .justify_between()
                    .px_3()
                    .py_1()
                    .border_b_1()
                    .border_color(border)
                    .child(
                        div()
                            .id("missives-title")
                            .test_support()
                            .flex()
                            .items_center()
                            .gap_2()
                            .text_sm()
                            .child("书信")
                            .test_text("书信")
                            .child(
                                div()
                                    .id("missives-count")
                                    .test_support()
                                    .text_xs()
                                    .text_color(muted)
                                    .child(format!("{count}"))
                                    .test_text(format!("{count}")),
                            ),
                    )
                    .child(
                        div()
                            .id("missives-actions")
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(
                                div()
                                    .id("missives-toggle-finished")
                                    .test_support()
                                    .cursor_pointer()
                                    .px_1()
                                    .text_xs()
                                    .text_color(if show_finished { accent } else { muted })
                                    .child(if show_finished {
                                        "隐藏已完成"
                                    } else {
                                        "显示已完成"
                                    })
                                    .test_text(if show_finished {
                                        "隐藏已完成"
                                    } else {
                                        "显示已完成"
                                    })
                                    .on_click(cx.listener(
                                        |this, _event: &ClickEvent, _window, cx| {
                                            this.toggle_finished(cx);
                                        },
                                    )),
                            )
                            .child(
                                div()
                                    .id("missives-close")
                                    .test_support()
                                    .cursor_pointer()
                                    .px_1()
                                    .text_sm()
                                    .hover(|style| style.text_color(danger))
                                    .child("×")
                                    .on_click(cx.listener(
                                        |this, _event: &ClickEvent, window, cx| {
                                            this.host.close_right_dock(window, cx);
                                        },
                                    )),
                            ),
                    ),
            )
            .child(body)
            // 转发选择栏（spec: The forward entry opens an agent selection）：
            // 叠层渲染；选中即 dispatch、关闭即收（行状态随快照回来）。
            .children(
                forward
                    .as_ref()
                    .map(|popup| forward_popup(popup, host_forward, weak_self.clone(), cx)),
            )
    }
}

/// 单行：标题 + `from → to` + 状态；整行可点开链详情（spec: Activating a
/// row opens the missive chain detail —— 活跃行与已完成行同权；激活不改
/// 面板显示、不发服务操作）。
///
/// **左键与右键菜单共用同一条 `MissiveHost::open_missive` 缝**（D5）：
/// 行内同时构建左键 listener 与菜单项 on_click（各捕获自己的 host clone
/// + id）。
fn missive_row(
    missive: &MissiveInfo,
    muted: gpui_kit::Hsla,
    accent: gpui_kit::Hsla,
    host: Arc<dyn MissiveHost>,
    id: i64,
    weak: WeakEntity<MissivesPanel>,
) -> AnyElement {
    let status_color = match missive.status {
        Status::New => accent,
        Status::Processing => accent,
        // 面板只显示活跃书信；PhaseDone/Done 不会到达（防御性同色）。
        Status::PhaseDone | Status::Done => muted,
    };
    // 左键（既有行为不变）：与菜单项同一 host/id 对，共用 open_missive。
    let on_open = {
        let host = host.clone();
        move |_event: &ClickEvent, _window: &mut Window, cx: &mut App| {
            host.open_missive(id, cx);
        }
    };
    // 右键菜单：从行携带的描述符同步构建 —— 零往返，label 归服务（D6）。
    // 描述符随快照下传 ⇒ 闭包只持有自己的 clone；`打开` 是 view-executed
    // （点击不发服务操作），`转发` 同样 view-executed —— 激活只开面板内
    // 的选择栏（spec: menu items come from the descriptors）。
    let actions = missive.actions.clone();
    div()
        .id(format!("missive-row-{}", missive.id))
        .test_support()
        .cursor_pointer() // 行是开链详情的 affordance
        .w_full()
        .px_3()
        .py_2()
        .flex()
        .flex_col()
        .gap_1()
        .border_b_1()
        .on_click(on_open)
        .context_menu(move |menu, _window, _cx| {
            let mut menu = menu;
            for desc in actions.iter() {
                // 点击闭包拿自己的 clone（同 workspace 行形态）。
                let host = host.clone();
                let weak = weak.clone();
                let open_id = id;
                let label = desc.label.clone();
                let is_forward = desc.id == ACTION_FORWARD;
                menu = menu.item(
                    PopupMenuItem::new(label).on_click(move |_event, _window, cx| {
                        if is_forward {
                            // `转发`：开选择栏（候选查询在面板内异步跑）。
                            let _ = weak.update(cx, |panel, cx| panel.open_forward(open_id, cx));
                        } else {
                            host.open_missive(open_id, cx);
                        }
                    }),
                );
            }
            menu
        })
        .child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .gap_2()
                .child(
                    div()
                        .id(format!("missive-title-{}", missive.id))
                        .test_support()
                        .text_sm()
                        .child(missive.title.clone())
                        .test_text(missive.title.clone()),
                )
                .child(
                    div()
                        .id(format!("missive-status-{}", missive.id))
                        .test_support()
                        .text_xs()
                        .text_color(status_color)
                        .child(missive.status.to_string())
                        .test_text(missive.status.to_string()),
                ),
        )
        .child(
            div()
                .id(format!("missive-meta-{}", missive.id))
                .test_support()
                .text_xs()
                .text_color(muted)
                .child(format!("{} → {}", missive.from.id, missive.to.id))
                .test_text(format!("{} → {}", missive.from.id, missive.to.id)),
        )
        .into_any_element()
}

/// 转发选择栏（change add-handoff-to-implement 5.2/5.3）：按 `name` 列
/// 候选（宿主 `QueryAgents` 异步回填）；**空列表就空列表 —— 无创建入口**
/// （exploration 决议 #13）。选中 = 一次 `{missive_id, agent_id}` dispatch
/// 并收起（spec: The view SHALL NOT deliver or record by itself —— 行状态
/// 随快照回来）。
fn forward_popup(
    popup: &ForwardPopup,
    host: Arc<dyn MissiveHost>,
    weak: WeakEntity<MissivesPanel>,
    cx: &mut Context<MissivesPanel>,
) -> AnyElement {
    let missive_id = popup.missive_id;
    let mut items: Vec<AnyElement> = Vec::new();
    if popup.loading {
        items.push(
            div()
                .id("forward-loading")
                .test_support()
                .px_3()
                .py_1()
                .text_xs()
                .text_color(cx.theme().muted_foreground)
                .child("查询中…")
                .test_text("查询中…")
                .into_any_element(),
        );
    }
    for (ix, candidate) in popup.candidates.iter().enumerate() {
        let host = host.clone();
        let weak = weak.clone();
        let agent_id = candidate.id.clone();
        let name = candidate.name.clone();
        items.push(
            div()
                .id(format!("forward-candidate-{ix}"))
                .test_support()
                .w_full()
                .px_3()
                .py_1()
                .text_sm()
                .cursor_pointer()
                .child(name.clone())
                .test_text(name)
                .on_click(move |_event, _window, cx: &mut App| {
                    // 一次 dispatch（spec: Selection dispatches one forward）。
                    host.forward_missive(missive_id, agent_id.clone(), cx);
                    let _ = weak.update(cx, |panel, cx| panel.close_forward(cx));
                })
                .into_any_element(),
        );
    }
    if !popup.loading && popup.candidates.is_empty() {
        items.push(
            div()
                .id("forward-empty")
                .test_support()
                .px_3()
                .py_1()
                .text_xs()
                .text_color(cx.theme().muted_foreground)
                .child("没有空闲会话")
                .test_text("没有空闲会话")
                .into_any_element(),
        );
    }
    let weak_close = weak.clone();
    div()
        .id("forward-popup")
        .test_support()
        .absolute()
        .inset_0()
        .flex()
        .flex_col()
        .items_center()
        .justify_center()
        .gap_1()
        .px_3()
        .bg(cx.theme().background)
        .child(
            div()
                .id("forward-title")
                .test_support()
                .text_sm()
                .child("选择目标会话")
                .test_text("选择目标会话"),
        )
        .children(items)
        .child(
            div()
                .id("forward-close")
                .test_support()
                .px_2()
                .py_1()
                .text_xs()
                .cursor_pointer()
                .text_color(cx.theme().muted_foreground)
                .child("取消")
                .test_text("取消")
                .on_click(move |_event, _window, cx: &mut App| {
                    let _ = weak_close.update(cx, |panel, cx| panel.close_forward(cx));
                }),
        )
        .into_any_element()
}

#[cfg(test)]
#[path = "panel_tests.rs"]
mod tests;