//! 直起运行时（change `retire-router-vml` design D3：`LayerRuntime`
//! 语义原样迁主 crate —— 自 service-manager 迁入）。
//!
//! - 自建自持：由主 crate 创建并持有，`&tokio::runtime::Handle` 经
//!   bootstrap 传入六个 `spawn_service`（D2 直起面）；
//! - 最小线程数（1 worker）：Risks 条目"默认最小线程数"；阻塞活走
//!   `spawn_blocking`；
//! - **必须在非 tokio 上下文创建**（tokio 运行时不能嵌套创建——GUI
//!   主线程 / 测试同步线程均满足）。

// TODO(retire-router-vml 3.2): bootstrap 接线即用 —— 3.2 完成后移除本行。
#![allow(dead_code)]

/// 中间层自建 tokio 运行时（原 service-manager 的 `LayerRuntime`，
/// change `retire-router-vml` 5.1 随该 crate 退役迁入）。
pub struct ActorRuntime {
    /// `Option` 仅为 [`Drop`] 能拿走所有权做非等待关停（见 Drop 注释）。
    rt: Option<tokio::runtime::Runtime>,
}

impl ActorRuntime {
    pub fn new() -> Self {
        let rt = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(1)
            .enable_all()
            .thread_name("service-layer")
            .build()
            .expect("build actor runtime");
        ActorRuntime { rt: Some(rt) }
    }

    /// 运行时句柄（bootstrap 直起面：`spawn_service(&handle, …)`）。
    pub fn handle(&self) -> &tokio::runtime::Handle {
        &self.rt.as_ref().expect("actor runtime alive").handle()
    }
}

impl Drop for ActorRuntime {
    fn drop(&mut self) {
        // 关窗收尾语义: **不等在途 spawn_blocking**（tokio 默认 Drop
        // 无限期等待——源码文档 "block indefinitely for spawned blocking
        // tasks"）。资产枚举正用它遍历项目树（真机 D:\UnrealEngine 百万
        // 级文件 + 杀软逐个扫），等它跑完才退 = 关窗后进程残留数分钟。
        // shutdown_background 即 shutdown_timeout(0): 立即返回, 在途
        // 阻塞线程随进程消亡; 闭包数据 move 独占, 无共享悬垂。
        if let Some(rt) = self.rt.take() {
            rt.shutdown_background();
        }
    }
}

impl Default for ActorRuntime {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, Instant};

    /// 关窗收尾语义（真机 D:\UnrealEngine 残留复盘，原
    /// `service-manager::runtime` 钉随迁）：Drop **不得**等在途
    /// `spawn_blocking` —— tokio 默认 Drop 会无限期等待（runtime.rs:466
    /// 文档原话 "block indefinitely for spawned blocking tasks"），而资产
    /// 枚举正用它遍历项目树（百万级文件 + 杀软逐个扫），等它跑完才退 =
    /// 关窗后进程残留数分钟。
    #[test]
    fn drop_returns_while_blocking_task_pending() {
        let rt = ActorRuntime::new();
        let handle = rt.handle().clone();
        handle.spawn_blocking(|| std::thread::sleep(Duration::from_secs(3)));
        std::thread::sleep(Duration::from_millis(100)); // 让阻塞任务真正开跑
        let t = Instant::now();
        drop(rt);
        let elapsed = t.elapsed();
        assert!(
            elapsed < Duration::from_millis(500),
            "Drop 等了在途 spawn_blocking: {elapsed:?} (关窗残留根因)"
        );
    }
}
