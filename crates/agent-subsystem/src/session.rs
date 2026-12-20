//! 服务侧会话句柄抽象（端口词汇已迁 `core::contract::agent`；本模块保留
//! 既有路径 re-export + 超时常量 + `SessionHandle` 条目）。
//!
//! 三方类型收窄：`QuitOutcome` / `Liveness` / `SessionAttach` 为 core 词汇，
//! `pi_shell_rs` 类型只在 `rpc_io` 适配层出现。

use std::time::Duration;

use app_core::contract::agent::SessionStatus;
use crate::contract::{SessionId, SessionLocation};

pub use app_core::contract::agent::{
    LaunchOpts, Liveness, QuitOutcome, SessionAttach, SessionFactoryPort as SessionFactory,
    SessionIoPort as SessionIo,
};

/// 优雅退出的等待上界（change `graceful-session-close` design D3）：
/// 取上游默认 5s。**必须严格小于 VM 侧的 `CLOSE_TIMEOUT`**。
pub const QUIT_TIMEOUT: Duration = Duration::from_secs(5);

/// idle 查询的等待上界（design D5）：2s 足够；超时/失败折成 `None`。
pub const IDLE_TIMEOUT: Duration = Duration::from_secs(2);

/// 会话注册表条目（服务侧全部可变状态，driver 单线程顺序访问无锁）。
pub struct SessionHandle {
    pub id: SessionId,
    pub name: String,
    /// 自定义显示名：纯展示，不改 `name` / 复合身份；`None` = 用自动名。
    pub display_name: Option<String>,
    /// 归属位置与工作目录。
    pub location: SessionLocation,
    pub status: SessionStatus,
    /// 活动位快照：`tick()` 与 `status` 同拍采样，任一变化即推投影。
    pub busy: bool,
    pub io: Box<dyn SessionIo>,
}

#[cfg(test)]
#[cfg(test)]
mod tests {
    use super::*;

    /// task 2.6 验证 (design D6): 三态推导优先级 —— closed/进程终止
    /// 先于已见事件 (上游 Liveness 文档: 中间态只有"已关未清存活", 映射
    /// 同为 Exited); 否则 saw_event → Running; 否则 Starting。
    #[test]
    fn liveness_derive_priority() {
        // 未见事件且存活 → Starting
        assert_eq!(
            Liveness {
                process_alive: true,
                saw_event: false,
                closed: false,
            }
            .derive(),
            crate::contract::SessionStatus::Starting
        );
        // 已见事件且存活 → Running
        assert_eq!(
            Liveness {
                process_alive: true,
                saw_event: true,
                closed: false,
            }
            .derive(),
            crate::contract::SessionStatus::Running
        );
        // 进程终止优先于已见事件 → Exited
        assert_eq!(
            Liveness {
                process_alive: false,
                saw_event: true,
                closed: false,
            }
            .derive(),
            crate::contract::SessionStatus::Exited
        );
        // closed 位优先 (上游中间态: 已关但存活位未清) → Exited
        assert_eq!(
            Liveness {
                process_alive: true,
                saw_event: true,
                closed: true,
            }
            .derive(),
            crate::contract::SessionStatus::Exited
        );
        // 未见事件即死 → Exited (Starting 直落, 不经 Running)
        assert_eq!(
            Liveness {
                process_alive: false,
                saw_event: false,
                closed: false,
            }
            .derive(),
            crate::contract::SessionStatus::Exited
        );
    }
}
