//! embed-gpui-agent-terminal task 2.4：`RpcSession` 会话后端（design D2）。
//!
//! `SessionIo` 的过渡适配层——旧 ansi 管线的消亡分两段：
//! - **本层即刻生效**：`drain()` 恒空（无帧可取）、输入族空转（GUI 发送端
//!   删于 task 4.3，组件接管后输入走 `CommandSender`）、尺寸/主题 no-op
//!   （消息族删于 task 4.2/4.4）；
//! - **group4** 删除 `PiAgentShell`/`EmbeddedApp` 包装与消费端。
//!
//! attach 三件 = design D4 回执来源（`AttachOk`）；liveness 供 task 2.6
//! 徽章换源。`spawn` 阻塞探活 ≤15s —— spike **S6**：与 `EmbeddedApp::
//! spawn` 同款阻塞，非回归，记录即可。

use crate::contract::AttachOk;
use crate::session::{Liveness, SessionIo};
use pi_shell_rs::gpui_agent::actor::RpcSession;
use std::any::Any;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

/// 持 `RpcSession` 的会话后端（服务侧持有生死，D2：组件不接管）。
///
/// **Mutex 包裹（S4b 结论, design D12）**：`RpcSession` 内含事件
/// `Receiver`（`!Sync`），而 `SessionIo: Send + Sync` ——`Mutex<T>` 仅需
/// `T: Send` 即 Sync，方法全部短临界区（无重入）；`Drop` 仍随 Mutex 内
/// 值回收 → pi 子进程回收语义不变。
pub struct RpcSessionIo {
    session: Mutex<RpcSession>,
}

impl RpcSessionIo {
    /// 以 `PI_BIN`/PATH 解析的 pi 起会话（生产工厂路径）。
    pub fn spawn(cwd: PathBuf) -> Result<Self, String> {
        Self::spawn_with_bin(&pi_shell_rs::rpc::resolve_binary(), &cwd)
    }

    /// 指定二进制起会话（测试工厂 `.rpc_bin` 标记 / stub pi 路径）。
    ///
    /// spawn 即废弃主订阅（task 2.6，design D6「服务不订阅数据面」）：
    /// 宿主形态下组件经 `from_parts` 自订阅是唯一订阅方——服务侧若留着
    /// spawn 时的主订阅接收端，无人消费、扇出逐条积压（无界）；废弃后
    /// 该接收端即死，下次扇出自动剔除，服务不持任何数据面接收端
    /// （无第二订阅方）。上游契约见 `RpcSession::discard_events`。
    pub fn spawn_with_bin(bin: &str, cwd: &Path) -> Result<Self, String> {
        let mut session = RpcSession::spawn(bin, &[], Some(cwd))?;
        session.discard_events();
        Ok(Self {
            session: Mutex::new(session),
        })
    }

    /// 会话检视（测试/诊断；锁内闭包，不外借引用）。
    pub fn with_session<R>(&self, f: impl FnOnce(&RpcSession) -> R) -> R {
        f(&self.session.lock().expect("rpc session lock"))
    }
}

impl SessionIo for RpcSessionIo {
    /// 存活 = 三原子位直读上游观察口（task 2.6, design D6 徽章换源:
    /// 纯读上游 `liveness()`，服务不订阅数据面、不产生第二订阅方）。
    fn liveness(&self) -> Liveness {
        let l = self.session.lock().expect("rpc session lock").liveness();
        Liveness {
            process_alive: l.process_alive(),
            saw_event: l.saw_event(),
            closed: l.closed(),
        }
    }

    fn shutdown(&mut self) {
        self.session.lock().expect("rpc session lock").shutdown();
    }

    /// attach 三件（design D4 回执；`Some` = 可 attach）。
    fn attach_handles(&self) -> Option<AttachOk> {
        let s = self.session.lock().expect("rpc session lock");
        Some(AttachOk {
            rpc_actor: s.actor_ref(),
            commander: s.command_sender(),
            probe: s.probe.clone(),
        })
    }

    fn as_any(&self) -> &dyn Any {
        self
    }
}
