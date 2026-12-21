//! 界面区 shell（view-model spec 四区之二）：主线程（渲染、对齐、效果应用）。
//!
//! change vm-view-restructure D1：原 `src/` 根散居的面板/壳模块整体归位本区；
//! 门控（如 `debug` 的 `#![cfg(debug_assertions)]`）仍在各模块文件内。

pub mod shell;
pub mod center;
// dialog overlay 三型组件薄壳 (面板本体已迁 dialog crate view 块 —
// change align-dialog-crate D3; bin 留 re-export + 集成测试挂载)
pub mod dialog;
// notice 提示条 overlay 薄壳 (面板本体在 notice crate view 块 — change
// add-notice-module D5; bin 留 re-export + 集成测试挂载)
pub mod notice;
// 门控在模块文件内 (#![cfg(debug_assertions)]): release 下模块为空壳,
// 注册表/section 代码不进二进制 (design D5)
pub mod debug;
pub mod settings;
// 日志查看器 (add-core-logging): 非门控 — release 常驻 (B 方案)
pub mod log_viewer;
pub mod solution_config;
pub mod menu;
// console 容器面板 (embed-gpui-agent-terminal task 2.4, design D5)
pub mod console_surface;
// 共享测试样板 (task 4.2, cfg(test))
pub mod test_kit;
pub mod panels;
