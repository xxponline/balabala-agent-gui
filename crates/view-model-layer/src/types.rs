//! `types` 门面 (task 4.5, design D2): 主 crate 引用总线/服务契约的**唯一
//! 编译期通道**。
//!
//! 形态: 1:1 镜像 re-export (glob), 零加工 —— 本模块不做封装判决, 它只是
//! 路径收口: 服务契约演进时主 crate 有单一适配点 (D2), 而"谁能碰总线"
//! 从 grep 纪律升级为 Cargo 事实 (主包删掉 `kameo` / `service-manager` /
//! 六个服务 crate 的直接依赖后, `cargo build` 通过本身即证明直连不可达)。
//!
//! kameo 类型**不在门面里** (D2 "摸不到 kameo"): sink 起停走
//! [`crate::sink::SinkRef`] 不透明柄; `AttachOk` 内的 rpc 句柄属
//! pi-shell-rs 数据面 (spec 豁免, 主包保留该依赖)。

// 总线词汇 (Corr/Envelope/Payload/Route/RouteError/ServiceState…)。
pub use service_manager::*;

// 六服务契约/面板/视图: 子模块镜像原 crate 根, 深路径 (`::contract::…`)
// 原样可用 —— 主 crate 的改写是纯前缀替换。
pub mod agent {
    pub use agent_service::*;
}
pub mod solution {
    pub use workspace_service::*;
}
pub mod asset {
    pub use asset_service::*;
}
pub mod lua {
    pub use lua_language_service::*;
}
pub mod cpp {
    pub use cpp_language_service::*;
}
pub mod missive {
    pub use missive_service::*;
}
