//! 每域端口契约：serde owned 数据 + 端口 trait + 每域 `Effect`。
//!
//! 端口四形态（设计 §2）：
//! - **VM 端口**（tell）：`&self -> bool`/`()` 仅表受理 + 快照读口
//!   （`snapshot() -> Arc<Snap>` / `version() -> u64`）+ `take_effects()`；
//! - **Service 端口**（请求-响应）：返回 [`PortFuture`]（std Future，**只在
//!   后台任务体内 await**，禁止在 gpui 主线程阻塞）；
//! - **推口 / 回执口**：命名 trait（`Arc<dyn XxxEvents>` 作方法/构造参数，
//!   **不**嵌在数据里）；
//! - **效果**：每域一个 `Effect` 枚举。
//!
//! 纪律（门禁 `crates/core/src/gates.rs`）：本目录不出现 kameo / oneshot /
//! tokio 类型；数据 owned 且不携带通道。

use std::future::Future;
use std::pin::Pin;

/// 端口请求-响应的 future 形态（std Future，不引 tokio 类型进签名）。
pub type PortFuture<T> = Pin<Box<dyn Future<Output = T> + Send + 'static>>;

pub mod agent;
pub mod answers;
pub mod asset;
pub mod cpp;
pub mod detail;
pub mod dialog;
pub mod file;
pub mod host_ui;
pub mod lifecycle;
pub mod lua;
pub mod mcp;
pub mod missive;
pub mod missive_content;
pub mod notice;
pub mod settings;
pub mod tabs;
pub mod workspace;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn port_future_is_send_std_future() {
        fn assert_send<T: Send + 'static>(_: &T) {}
        let f: PortFuture<u8> = Box::pin(async { 7 });
        assert_send(&f);
    }
}
