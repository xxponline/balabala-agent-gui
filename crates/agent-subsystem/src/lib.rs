//! agent-subsystem — 进程内会话薄服务 + AgentTerminal 渲染层（change: `agent-subsystem`）。
//!
//! 设计与消息契约见 change design.md（D1 进程内服务 / D2 薄服务切分 /
//! D3 消息契约 / D7 依赖边）。change `retire-router-vml` 5.1：服务经
//! [`service::spawn_service`] **直起**
//! （有界信箱 + 裸 spawn + crash 回调），view-model 角色直持 `ActorRef`
//! 注入域 VM（spec `view-model`：service access is exclusive to the
//! view-model role）。
//!
//! # 消息契约表（change agent-sessions-kameo-migration D3/D4/D5）
//!
//! 载荷类型见 [`contract`]。typed `Message<M>` 由接收方 actor 实现
//! （handler/Reply 同处 [`service`]）。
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
//! - [`vm`]：`SessionsVM` actor + `SessionsDomain` 句柄（D1）；
//! - [`contract`]：GUI ↔ 服务消息契约（design D3）；
//! - [`session`]：`SessionIo` 会话句柄抽象；


pub mod assembly;
pub mod contract;
// change iterate-handoff-forward-dialog D3: 注入通道（自 bin answer.rs 迁入）
pub mod inject;
// embed-gpui-agent-terminal task 2.2: attach 配对身份 (design D4)
pub mod pairing;
// change fix-agent-spawn-path: spawn 环境装配 (PATH 补全; spec agent-spawn-env)
pub mod launch_env;
// embed-gpui-agent-terminal task 2.4: RpcSession 后端 (design D2)
pub mod rpc_io;
pub mod service;
pub mod session;
// change add-agent-templates D1: 模板模型与 Default 合成
pub mod template;
// change agent-sessions-kameo-migration 3.1: sessions 域 VM actor
pub mod vm;
// change add-agent-templates D6: Agent Templates 配置面板视图
pub mod view;
pub use view::AgentTemplatesView;

pub use service::AgentService;

#[cfg(test)]
pub(crate) mod testkit;
// T1 插件/内置统一注册入口：把本 crate 的 `assembly::subsystems()` 声明进宿主共享 `Skeleton`。
app_core::export_plugin!(agent_register, "agent");
