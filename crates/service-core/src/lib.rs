//! service-core — 服务管理框架的词汇表（中间层三件套之一）。
//!
//! 依赖约束（design D11）：**零上层依赖**——不依赖 contracts、GUI 或具体服务。
//!
//! 内容：
//! - [`route`]：两级寻址 `Route::Instance(..)` / `Route::Service(name)`，
//!   以及 `from` 专用的受限地址 [`Address`]（拒绝歧义的 `Service(..)`）。
//! - [`envelope`]：统一信封 [`Envelope`] 与类型化 payload（`Arc` 透传，零序列化）。
//! - [`state`]：每实例标准状态 [`ServiceState`] 与状态翻转事件 [`StateChange`]。
//! - [`error`]：[`RouteError`]（Timeout / TargetNotAvailable / DeadLetter /
//!   NoSuchRoute / TypeMismatch / AmbiguousAddress）。
//! - [`contract_id`]：契约身份 [`ContractId`]（change singleton-per-contract
//!   的类判据——宿主侧 marker `TypeId` 铸造，每契约恰一实例）。
//! - [`bootstrap`]：自举诊断出口 [`bootstrap_warn`]——全工作区唯一允许直写
//!   stderr 的函数（此刻日志系统按定义不可用）。
//!
//! service-manager 对外 `pub use` 本 crate 的词汇（宿主侧只经 manager 引用），
//! 保持 D11 的依赖边：GUI -> contracts + manager；manager -> core。

pub mod bootstrap;
pub mod contract_id;
pub mod envelope;
pub mod error;
pub mod fingerprint;
pub mod log_sink;
pub mod route;
pub mod service;
pub mod state;

pub use bootstrap::bootstrap_warn;
pub use contract_id::ContractId;
pub use envelope::{Envelope, Payload};
pub use error::{DeadLetterReason, RouteError};
pub use log_sink::{LogRecordArgs, LogSinkFn, LogToken};
pub use route::{Address, Corr, InstanceId, Route, ServiceName};
pub use service::{
    CallFuture, DllServiceFactory, Messaging, RuntimeToken, Service, ServiceCtx, ServiceFactory,
    ServiceFuture, TaskFuture, CONTRACT_NAME_SYMBOL, CREATE_SYMBOL, FINGERPRINT_SYMBOL,
};
pub use state::{ServiceState, StateChange};

/// 框架级 `kind`：状态翻转事件（payload = [`StateChange`]）。
pub const KIND_STATE_CHANGE: &str = "state_change";
/// 框架级 `kind`：宿主 mailbox 收到的路由错误（payload = [`RouteError`]）——
/// submit 门超时/失败对 poll 调用方的可见形式（D6/D9）。
pub const KIND_ROUTE_ERROR: &str = "route_error";
