//! 服务侧会话句柄抽象（design D2 控制面）：`AgentService` 只认本 trait，
//! 具体实现（`RpcSessionIo` 后端）与测试桩可互换。

use crate::contract::{SessionId, SessionStatus};
use std::any::Any;
use std::path::PathBuf;
use std::sync::Arc;

/// 三原子位活性观察快照（embed change task 2.6，design D6 徽章换源）：
/// 上游 `RpcSession::liveness()` 的本仓投影——桩 / legacy 后端按各自
/// 语义折算（见各 impl）。服务据此推导三态徽章，**不**从 `drain`
/// 字节观测状态；纯读、不产生数据面订阅方。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Liveness {
    /// 进程存活（事件泵在跑 / embed 线程在跑）。
    pub process_alive: bool,
    /// 已见会话事件（上游 `saw_event`；legacy 后端 = 已产出首批输出）。
    pub saw_event: bool,
    /// 已关闭（上游 `Closed` 转发或通道断；legacy 后端无独立关闭位）。
    pub closed: bool,
}

impl Liveness {
    /// spec 三态推导口径（agent-shell: starting/running/exited）：
    /// `closed || !process_alive` → `Exited`；`saw_event` → `Running`；
    /// 否则 `Starting`。各位单调（只置不回），推导序列不回退。
    pub fn derive(&self) -> SessionStatus {
        if self.closed || !self.process_alive {
            SessionStatus::Exited
        } else if self.saw_event {
            SessionStatus::Running
        } else {
            SessionStatus::Starting
        }
    }
}

/// 服务持有的会话 IO 面（要求 `Send + Sync`：服务整体进
/// `Service: Send + Sync + 'static`；spike task 1.1 已证 embed 句柄满足）。
///
/// embed-gpui-agent-terminal group4：ANSI 帧/输入注入/尺寸/配色族已随
/// 旧渲染层删除（spec: REMOVED Terminal output rendering / Grid resize
/// propagation；输入与配色由组件经 commander/全局 Theme 自理）。
pub trait SessionIo: Send + Sync + 'static {
    /// 三原子位活性观察口（design D6 徽章换源）：服务推导
    /// `Starting`/`Running`/`Exited` 的**唯一**状态源。纯读、不产生
    /// 数据面订阅方（订阅只经 attach 交组件）。
    fn liveness(&self) -> Liveness;

    /// 关闭（终止 embed 线程 + 杀 pi 子进程；幂等）。
    fn shutdown(&mut self);

    /// attach 三件（embed change task 2.3, design D4 回执）：
    /// `None` = 不可 attach（测试桩/未接 rpc 的会话）——handler 显式 Err，
    /// **不动配对表**。RpcSession 后端（D2）返回 `Some`。
    fn attach_handles(&self) -> Option<crate::contract::AttachOk> {
        None
    }

    /// 测试检视口（桩断言用；生产实现返回 self 即可）。
    fn as_any(&self) -> &dyn Any;
}

/// 会话工厂：`create` handler 用它产出新会话（生产 = RpcSession spawn；
/// 测试 = 桩 + 捕获闭包）。`Err(String)` = 创建失败（spec delta 场景 3）。
/// embed group4：注入配色参数随旧渲染层删除（配色归组件全局 Theme）。
pub type SessionFactory =
    Arc<dyn Fn(String, PathBuf) -> Result<Box<dyn SessionIo>, String> + Send + Sync>;

/// 会话注册表条目（服务侧全部可变状态，driver 单线程顺序访问无锁）。
pub struct SessionHandle {
    pub id: SessionId,
    pub name: String,
    pub root: PathBuf,
    pub status: crate::contract::SessionStatus,
    pub io: Box<dyn SessionIo>,
}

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
