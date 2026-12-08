//! workspace 文件契约的 **re-export 缝**（change merge-workspace-domain
//! 1.2，方案 C）。
//!
//! 实现已随数据边界（P2：workspace 根 + 根内持久化集）迁入
//! `workspace-service::lifecycle` —— marker 校验 / 创建落盘 / 预检判决
//! 是 workspace 域的数据语义，且 workspace-service 不能反向依赖主 crate，
//! 只能实现单向落地。本模块只做路径收口：既有调用点
//! （`project_model::files::*` / `project_model::{marker_status,
//! create_workspace_files, MarkerStatus}`）**零改动**，spec 层
//! `project-model` 一字不动。
//!
//! 通道（change `retire-router-vml` 3.3）：六服务直连禁令随总线退役
//! —— 主 crate 直接取服务 crate 公共项（直起装配面授权, proposal Why）。
//!
//! 单测随实现迁至 `workspace-service::lifecycle`（断言零改写），
//! 本缝不再自带测试 —— 重复实现的守门由 change tasks 1.3 的 grep 承担。

// bin crate: 本缝的非测试消费方只有 `MarkerStatus` / `marker_status`
// (app 打开探针)；其余名字的调用点全在 `#[cfg(test)]` 块里 —— 非测试
// 构建下 "未使用" 属预期, 不是死码, 故放行。
#[allow(unused_imports)]
pub use workspace_service::lifecycle::{
    MARKER_FILE, MARKER_VERSION, SOLUTIONS_FILE, MarkerStatus, WorkspaceMarker,
    create_workspace_files, marker_path, marker_status, solutions_path,
};
