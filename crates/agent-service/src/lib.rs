//! agent-service — 进程内会话薄服务 + AgentTerminal 渲染层（change: `agent-service`）。
//!
//! 设计与消息契约见 change design.md（D1 进程内服务 / D2 薄服务切分 /
//! D3 消息契约 / D7 依赖边）。本 crate **不依赖 service-manager**：
//! 服务经 `service_core::Service` 契约出厂（`ServiceCtx` 自带出站
//! [`service_core::Messaging`] 与 runtime token），GUI 才是 `Listener` 的持有者。
//!
//! # 消息契约表（change agent-sessions-kameo-migration D3/D4/D5）
//!
//! 载荷类型见 [`contract`]。typed `Message<M>` 由接收方 actor 实现
//! （handler/Reply 同处 [`service`]）；envelope kind 面随旧 `Service` impl
//! 退役。
//!
//! | 方向 | 消息 | 形态 |
//! |---|---|---|
//! | GUI→服务 | [`Select`] / [`Create`] / [`Close`] / [`Attach`] | **ask**（回执 = handler 返回 `ControlResult<_>`，嵌入式配对，corr 台账蒸发） |
//! | shell→服务 | [`Watch`] | tell（推口注册即推当前快照，冷启动零回程） |
//! | 服务自投 | [`StatusTick`] | tell（25ms 状态轮询，D4 自寻址信封 → 自消息） |
//! | 服务→GUI | [`PushCore`] 推口 | closure 逐口投递全量快照（D10 零回程） |
//! | 框架既有 | `state_change` / `route_error` | change service-management-framework 6.1 |
//!
//! 两半结构：
//! - [`service`]：`AgentService` actor —— 会话注册表、控制 ask、状态轮询、
//!   [`PushCore`] 投影出口 + 生命周期适配壳（D11 裸 spawn，只上报不拉起）；
//! - [`vm`]：`SessionsVM` actor + `SessionsDomain` 句柄（自 vml 随迁，D1）；
//! - [`contract`]：GUI ↔ 服务消息契约（design D3）；
//! - [`session`]：`SessionIo` 会话句柄抽象；


pub mod contract;
// embed-gpui-agent-terminal task 2.2: attach 配对身份 (design D4)
pub mod pairing;
// embed-gpui-agent-terminal task 2.4: RpcSession 后端 (design D2)
pub mod rpc_io;
pub mod service;
pub mod session;
// change agent-sessions-kameo-migration 3.1: sessions 域 VM actor (自 vml 随迁)
pub mod vm;

pub use service::{agent_service_factory, AgentService};

#[cfg(test)]
pub(crate) mod testkit;
