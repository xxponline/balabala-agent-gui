//! 服务侧会话句柄抽象（design D2 控制面）：`AgentService` 只认本 trait，
//! 具体实现（`RpcSessionIo` 后端）与测试桩可互换。

use crate::contract::{SessionId, SessionStatus};
use pi_shell_rs::rpc::QuitOutcome;
use std::any::Any;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

/// 优雅退出的等待上界（change `graceful-session-close` design D3）：
/// 取上游默认 5s —— 覆盖秒级 `session_shutdown` 扩展钩子与 Windows
/// 控制台关闭 ~5s 上限。
///
/// **必须严格小于 VM 侧的 `CLOSE_TIMEOUT`**：`Close` 的 ask 与本值同大时，
/// quit 顶满 5s 会让 VM 先判 `route: request timed out` 发出**假失败红条**，
/// 而 close 其实已生效（见 design D3）。
pub const QUIT_TIMEOUT: Duration = Duration::from_secs(5);

/// idle 查询的等待上界（design D5）：`get_state` 是轻量读，2s 足够。
/// 超时 / 失败 / 字段缺失一律折成 `None` —— 读路径上不 panic，调用方按
/// 保守口径走弹框。
pub const IDLE_TIMEOUT: Duration = Duration::from_secs(2);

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

    /// 请求退出（change `graceful-session-close` D7）：`force = true` ≡
    /// [`SessionIo::shutdown`]（立即强杀）；`force = false` 走优雅链
    /// （abort → 清队 → 关 stdin → 等退出），到 `timeout` 自兜底强杀，
    /// 返回四态回执供调用方确认"确实关掉了"。
    ///
    /// **默认实现不区分 force**：直接强杀并回 `KilledAfterTimeout`（与上游
    /// `RpcClient::quit(force = true)` 同一回执）。生产后端 `RpcSessionIo`
    /// 覆写为真优雅链；测试桩按需覆写以记录入参（design D7：三个实现者
    /// 靠默认实现零改动即可编译）。
    fn quit(&mut self, force: bool, timeout: Duration) -> QuitOutcome {
        let _ = (force, timeout); // 默认后端无优雅链，入参仅占签名位
        self.shutdown();
        QuitOutcome::KilledAfterTimeout
    }

    /// agent 是否 idle（关闭前判定是否需征求中断同意，design D5）：
    /// `Some(true)` = idle、`Some(false)` = 忙、`None` = **不可答**。
    ///
    /// 默认 `None`（桩 / 未接 rpc 的后端零改动）。`None` 在关闭链上按
    /// **保守**处理 —— 走弹框征求同意，绝不静默中断在跑的轮次。
    fn idle(&self) -> Option<bool> {
        None
    }

    /// 忙闲读口（change `activity-badge-and-quit-intent` design D2）：
    /// `true` = agent 执行中（流式 / 工具 / 压缩），`false` = 等待用户输入。
    /// 纯读——零 RPC、零订阅、不改事件流向（与 `liveness()` 同纪律）。
    /// 默认 `false`：桩 / 未接 rpc 的后端按"新会话即闲"折算，与探活种子
    /// 缺字段的口径一致（上游 `Activity::from_probe` 同款）。
    fn busy(&self) -> bool {
        false
    }

    /// attach 三件（embed change task 2.3, design D4 回执）：
    /// `None` = 不可 attach（测试桩/未接 rpc 的会话）——handler 显式 Err，
    /// **不动配对表**。RpcSession 后端（D2）返回 `Some`。
    fn attach_handles(&self) -> Option<crate::contract::AttachOk> {
        None
    }

    /// 测试检视口（桩断言用；生产实现返回 self 即可）。
    fn as_any(&self) -> &dyn Any;
}

/// 一次会话的启动参数（change `agent-launch-trust-menu` design D4）：工厂入参
/// 由裸 `PathBuf` 换成本结构 —— 后续再加启动旋钮是**改字段**而不是改 arity。
pub struct LaunchOpts {
    /// 会话工作目录（project root 或 worktree 路径）。
    pub root: PathBuf,
    /// 模板解析出的启动配方（change `add-agent-templates` D5：信任旗标、
    /// 系统提示词与工具开关；consumed at spawn，不记入会话行）。
    pub recipe: crate::contract::LaunchRecipe,
    /// 会话归属位置（change `iterate-handoff-forward-dialog` D1：创建时确定，
    /// 随会话生命周期保存；`working_dir` 与 `root` 同值）。
    pub location: crate::contract::SessionLocation,
}

/// 会话工厂：`create` handler 用它产出新会话（生产 = RpcSession spawn；
/// 测试 = 桩 + 捕获闭包）。`Err(String)` = 创建失败（spec delta 场景 3）。
/// embed group4：注入配色参数随旧渲染层删除（配色归组件全局 Theme）。
pub type SessionFactory =
    Arc<dyn Fn(String, LaunchOpts) -> Result<Box<dyn SessionIo>, String> + Send + Sync>;

/// 会话注册表条目（服务侧全部可变状态，driver 单线程顺序访问无锁）。
pub struct SessionHandle {
    pub id: SessionId,
    pub name: String,
    /// 自定义显示名（change `add-agent-rename` D1）：纯展示，不改 `name` /
    /// 复合身份；`None` = 用自动名。随会话生命周期（不落盘）。
    pub display_name: Option<String>,
    /// 归属位置与工作目录（change `iterate-handoff-forward-dialog` D1；
    /// 原 `root` 统一到 `location.working_dir`）。
    pub location: crate::contract::SessionLocation,
    pub status: crate::contract::SessionStatus,
    /// 活动位快照（change `activity-badge-and-quit-intent` design D2，
    /// 两轴第二轴）：`tick()` 与 `status` 同拍采样，任一变化即推投影。
    pub busy: bool,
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
