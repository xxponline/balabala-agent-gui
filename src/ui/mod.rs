//! UI 层: 共享小件 (widgets)。
//! 终端面板已迁 agent-service::terminal (task 4.1), 左槽面板为 crate::workspace_overview
//! (change: split-ui-modules-dockarea)。
//!
//! **双主题颜色体系 (add-light-dark-theme)**:
//! - **调色板/默认色 (已迁 `agent-service::terminal`)**: `THEME_LIGHT` / `THEME_DARK` 两份
//!   `TerminalTheme` 快照 (ANSI 0-15 表 + 默认 fg/bg)。渲染路径经
//!   `terminal_theme(cx)` 按全局主题取快照, 再传给纯函数
//!   `fg_to_gpui`/`bg_to_gpui` — 保持映射纯净可单测 (design D2)。
//!   xterm 256 色立方/灰阶为标准公式, 两主题共用。
//! - **chrome 语义 token (design D3 映射表)**: 各面板的 hover/边框/
//!   背景/状态色一律读 `cx.theme()` (gpui-component 语义 token):
//!   hover → `list_hover`, active 行 → `list_active`, 边框/分隔线 →
//!   `border`, 面板底 → `background`, 灰字 → `muted_foreground`,
//!   红/黄/绿状态 → `danger`/`warning`/`success`, 蓝强调 → `accent`。
//!   完整表见 openspec/changes/add-light-dark-theme/design.md D3。
//! - **Hsla→Rgba 转换点**: token 是 `Hsla`; gpui 的 `.bg()`/`.text_color()`
//!   接受 `impl Into<Hsla>`/Fill, 直接传 token 即可, 无需转换。本模块的
//!   `fg_to_gpui`/`bg_to_gpui` 输出 `Rgba` (gpui `rgb()` 构造器), 两类型
//!   经 gpui-pre `From` impl 互转; 比较色值时统一到 u32 空间 (避免
//!   Hsla↔Rgba 浮点舍入误报, 见 pane 测试 `to_u32`)。
//!
//! 浅色调色板初值见 design D9 (历史); 深色表为 pre-port 原版恢复 (D2)。


pub mod widgets;



