//! solution-config-tab —— **面板半边已迁
//! `workspace-service::view::solution_config`**（change
//! workspace-view-crate-move 3.2，design D4 窄缝：面板只表达语义，不触
//! `TerminalApp` 类型）。
//!
//! 本文件留两样 bin 面：
//! 1. `impl TerminalApp { open/close_solution_config_tab }` —— tab 账本
//!    操作，`TerminalApp` 是 bin 类型，crate 不可 impl；
//! 2. `#[path]` 原位挂载的 `panel_tests.rs`（驱动 `TerminalApp` 的集成
//!    测试，asset 5.5 先例留 bin，design D5）。
//!
//! re-export 保全 bin 内既有 `crate::solution_config::X` 引用零改
//! （design D4）。
//!
//! 原 change tasks 1.x/2.x spec 注记（面板本体头部随迁）：
//! specs/center-tabs delta: SolutionConfig tab opens through the add-solution
//! entry — 左槽 add 入口开**应用内签**（不再弹系统 picker），dedup 身份 =
//! 固定 key，独立于文件 path 与 debug section id；specs/project-model delta:
//! Solution creation via the SolutionConfig tab — path 输入 + 三预检
//! （空 / 重名 / 合法=存在且为目录）门控提交，提交成功自关、未提交关闭零
//! 写入。

use gpui_kit::{Context, Window};

use crate::app::TerminalApp;

pub use view_model_layer::types::solution::view::solution_config::{
    SOLUTION_CONFIG_TAB_KEY, SolutionConfigPanel,
};

impl TerminalApp {
    /// 左槽 add-solution 入口的目标动作（specs/center-tabs delta: 打开应用内
    /// 表单签, 不再弹系统 picker）。dedup 命中 → select 既有签 + 焦点回交
    /// （单实例）；未命中 → 建签尾插（console 恒 index 0）。
    pub fn open_solution_config_tab(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // task 3.5 (D8): 账本单入口; "打开即清陈错" 保留在**新开**臂
        // (同今 create-only 语义: 已开再点 = select, 不清错)。
        let fresh = !self.tab_open(
            view_model_layer::TabKind::SolutionForm,
            SOLUTION_CONFIG_TAB_KEY,
            cx,
        );
        self.open_tab(
            view_model_layer::TabKind::SolutionForm,
            SOLUTION_CONFIG_TAB_KEY.to_string(),
            window,
            cx,
        );
        if fresh {
            // 陈错不跨签存续 (同今) —— 乐观态已随 task 5.2 迁入域 VM
            // (3.1 起住 WorkspaceVM)。
            // task 5.4: 经注入句柄写, 本文件不再触服务门面。
            self.domain_handles.clear_solution_form_error(cx);
        }
    }

    /// 成功回执 → 表单签自关（specs/project-model: Successful creation closes
    /// the tab）。**defer 落关**：调用点在 `poll_sessions`（TerminalApp 外层
    /// 租约内），直接 `remove_panel` 会让 `on_removed` 重入 TerminalApp 撞
    /// double-lease panic；defer 效果只在外层 update 结束后 flush。
    pub(crate) fn close_solution_config_tab(&mut self, cx: &mut Context<Self>) {
        // task 3.5: 自关 = 账本摘成员, 面板拆除是 align 的推论;
        // double-lease 纪律由 close_tab 的 defer 承接 (同今)。
        self.close_tab(
            view_model_layer::TabKind::SolutionForm,
            SOLUTION_CONFIG_TAB_KEY,
            cx,
        );
    }
}

#[cfg(test)]
#[path = "panel_tests.rs"]
mod tests;
