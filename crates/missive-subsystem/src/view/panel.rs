//! 右槽书信面板（change add-missive-subsystem design D10；形态对齐
//! `asset_subsystem::view::AssetOverview`）。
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

use gpui::gpui_kit::base::{TestSupportExt, TestTextExt};
use gpui::gpui_kit::component::ActiveTheme;
use gpui::gpui_kit::component::dock::{BasePanel, Panel, PanelEvent};
use gpui::gpui_kit::component::menu::{ContextMenuExt, PopupMenuItem};
use gpui::gpui_kit::{
    AnyElement, App, ClickEvent, Context, EventEmitter, FocusHandle, Focusable, InteractiveElement,
    IntoElement, ParentElement, Render, StatefulInteractiveElement, Styled, Window, div, px,
};

use crate::contract::{ACTION_COMPLETE, ACTION_FORWARD, MissiveInfo, MissiveSnapshot, Status};

/// 右槽书信面板实体。
pub struct MissivesPanel {
    vm: Arc<dyn app_core::contract::missive::MissiveVm>,
    detail: Arc<dyn app_core::contract::detail::DetailVm>,
    #[allow(dead_code)]
    tabs: Arc<dyn app_core::contract::tabs::TabsPort>,
    ui: Arc<dyn app_core::contract::host_ui::HostUiPort>,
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
}

impl MissivesPanel {
    /// 构造面板。
    pub fn new(
        vm: Arc<dyn app_core::contract::missive::MissiveVm>,
        detail: Arc<dyn app_core::contract::detail::DetailVm>,
        tabs: Arc<dyn app_core::contract::tabs::TabsPort>,
        ui: Arc<dyn app_core::contract::host_ui::HostUiPort>,
        cx: &mut Context<Self>,
    ) -> Self {
        Self {
            vm,
            detail,
            tabs,
            ui,
            focus: cx.focus_handle(),
            last_generation: None,
            view_pulls: 0,
            show_finished: false,
        }
    }

    /// 切换"显示已完成"（header 按钮与测试共用缝）。
    pub fn toggle_finished(&mut self, cx: &mut Context<Self>) {
        self.show_finished = !self.show_finished;
        cx.notify();
    }

    /// 镜像读取（无镜像 = 空视图）。
    fn snapshot(&self, _cx: &App) -> Option<MissiveSnapshot> {
        self.vm.view()
    }

    /// 数据变化入口（`notify_panels` 转发）：dock 关闭 = 面板未渲染 →
    /// 跳过同步工作；开着则按代数做 O(1) 失效检测后重绘。
    pub fn on_data_changed(&mut self, cx: &mut Context<Self>) {
        let mut unit = ();
        let mut call = app_core::contract::host_ui::ViewCall::new(&mut unit, &mut **cx);
        if !self
            .ui
            .is_slot_open_in(app_core::vocab::Slot::Right, &mut call)
        {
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
        let ui_refocus = self.ui.clone();
        let vm_actions = self.vm.clone();
        let detail_actions = self.detail.clone();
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
                    snapshot
                        .missives
                        .iter()
                        .map(|missive| {
                            let vm = vm_actions.clone();
                            let detail = detail_actions.clone();
                            missive_row(missive, muted, accent, vm, detail, missive.id)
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
                        snapshot
                            .finished
                            .iter()
                            .map(|missive| {
                                let vm = vm_actions.clone();
                                let detail = detail_actions.clone();
                                missive_row(missive, muted, accent, vm, detail, missive.id)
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
                let ui = ui_refocus.clone();
                let mut call = app_core::contract::host_ui::ViewCall::new(window, &mut **cx);
                ui.focus_active_center_in(&mut call);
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
                                            let ui = this.ui.clone();
                                            let mut call =
                                                app_core::contract::host_ui::ViewCall::new(
                                                    window, &mut **cx,
                                                );
                                            ui.close_dock_in(
                                                app_core::vocab::Slot::Right,
                                                &mut call,
                                            );
                                        },
                                    )),
                            ),
                    ),
            )
            .child(body)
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
    muted: gpui::gpui_kit::Hsla,
    accent: gpui::gpui_kit::Hsla,
    vm: Arc<dyn app_core::contract::missive::MissiveVm>,
    detail: Arc<dyn app_core::contract::detail::DetailVm>,
    id: i64,
) -> AnyElement {
    let status_color = match missive.status {
        Status::New => accent,
        Status::Processing => accent,
        // 面板只显示活跃书信；PhaseDone/Done 不会到达（防御性同色）。
        Status::PhaseDone | Status::Done => muted,
    };
    // 左键（既有行为不变）：与菜单项同一 host/id 对，共用 open_missive。
    let on_open = {
        let detail = detail.clone();
        move |_event: &ClickEvent, _window: &mut Window, _cx: &mut App| {
            detail.open_missive(id);
        }
    };
    // 右键菜单：从行携带的描述符同步构建 —— 零往返，label 归服务（D6）。
    // 描述符随快照下传 ⇒ 闭包只持有自己的 clone；`打开` 是 view-executed
    // （点击不发服务操作），`转发` 同样 view-executed —— 只向书信域发起
    // 转发请求（弹框/校验/投递在域内；change iterate-handoff-forward-dialog）。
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
                let vm = vm.clone();
                let detail = detail.clone();
                let open_id = id;
                let label = desc.label.clone();
                let action_id = desc.id.clone();
                menu = menu.item(
                    PopupMenuItem::new(label).on_click(move |_event, _window, cx| {
                        let _ = cx;
                        if action_id == ACTION_FORWARD {
                            vm.begin_forward(open_id);
                        } else if action_id == ACTION_COMPLETE {
                            vm.complete(open_id);
                        } else {
                            detail.open_missive(open_id);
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

#[cfg(test)]
#[path = "panel_tests.rs"]
mod tests;
