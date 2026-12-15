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

use crate::contract::{AttachOk, LaunchTrust};
use crate::session::{IDLE_TIMEOUT, Liveness, SessionIo};
use pi_shell_rs::gpui_agent::actor::RpcSession;
use pi_shell_rs::rpc::{ClientError, QuitOutcome, ResponsePolicy};
use std::any::Any;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::Duration;

/// 每次 spawn 追加的启动尾部（change `agent-launch-trust-menu` design D6）：
///
/// 功能: 无条件拼上游信任报告扩展的 `-e <临时 .ts>`（本仓自行 spawn、
///       不经上游三条注入路径 —— 不拼就永无信任回报），`Approve` 再追
///       `--approve`；`Default` **两个旗标都不加**（对齐上游
///       `EmbedConfig.approve` 的零旗标口径，spec: plain entry passes no
///       override）；
/// 输入: trust = 入口选定的启动口径；
/// 输出: 追加到 argv 尾部的参数 —— 恒在**桥 args 之后**（
///       `bridge_injection.rs` 取第一个 `-e` 验工具桥，抢在前面会让那条
///       断言绿着失去意义：两份都是存在的 `.ts`）；
///       写临时扩展失败 → 只丢那两段 + 一行日志（spec: staging failure
///       degrades instead of failing），`--approve` 不受该失败影响。
fn launch_tail(trust: LaunchTrust) -> Vec<String> {
    let mut tail = Vec::new();
    match pi_shell_rs::rpc::trust::launch_args() {
        Ok(args) => tail.extend(args),
        Err(e) => log::warn!("信任报告扩展注入失败（本次信任状态为未知）: {e}"),
    }
    if trust == LaunchTrust::Approve {
        tail.push("--approve".to_string());
    }
    tail
}

/// 持 `RpcSession` 的会话后端（服务侧持有生死，D2：组件不接管）。
///
/// **Mutex 包裹（S4b 结论, design D12）**：`RpcSession` 内含事件
/// `Receiver`（`!Sync`），而 `SessionIo: Send + Sync` ——`Mutex<T>` 仅需
/// `T: Send` 即 Sync，方法全部短临界区（无重入）；`Drop` 仍随 Mutex 内
/// 值回收 → pi 子进程回收语义不变。
pub struct RpcSessionIo {
    session: Mutex<RpcSession>,
    /// 工具桥存活把手 (change add-agent-ask-tool design D4): **持有即语义**
    /// —— `BridgeServer::Drop` 置停止位、接纳线程随退, 与会话同生共死;
    /// `None` = 无桥形态 (仍带信任报告扩展, 仅少工具桥那对 `-e`,
    /// change `agent-launch-trust-menu` D6)。
    #[allow(dead_code)]
    bridge: Option<pi_shell_rs::rpc::bridge::LaunchBridge>,
}

impl RpcSessionIo {
    /// 以 `PI_BIN`/PATH 解析的 pi 起会话（生产工厂路径）。
    /// `trust` = 启动口径（change `agent-launch-trust-menu` D4/D6）。
    pub fn spawn(cwd: PathBuf, trust: LaunchTrust) -> Result<Self, String> {
        Self::spawn_with_bin(&pi_shell_rs::rpc::resolve_binary(), &cwd, trust)
    }

    /// 指定二进制起会话（测试工厂 `.rpc_bin` 标记 / stub pi 路径）。
    ///
    /// spawn 即废弃主订阅（task 2.6，design D6「服务不订阅数据面」）：
    /// 宿主形态下组件经 `from_parts` 自订阅是唯一订阅方——服务侧若留着
    /// spawn 时的主订阅接收端，无人消费、扇出逐条积压（无界）；废弃后
    /// 该接收端即死，下次扇出自动剔除，服务不持任何数据面接收端
    /// （无第二订阅方）。上游契约见 `RpcSession::discard_events`。
    ///
    /// change fix-agent-spawn-path（spec `agent-spawn-env`）：spawn 前
    /// 过 `launch_env::augment` 补 PATH（与桥形态同待遇）。
    pub fn spawn_with_bin(bin: &str, cwd: &Path, trust: LaunchTrust) -> Result<Self, String> {
        let env = crate::launch_env::augment(bin);
        let mut session = RpcSession::spawn_with_env(bin, &launch_tail(trust), Some(cwd), &env)?;
        session.discard_events();
        Ok(Self {
            session: Mutex::new(session),
            bridge: None,
        })
    }

    /// 工具桥装配形态 (change add-agent-ask-tool design D4)：
    /// `prepare_launch` → `spawn_with_env`（`-e <bridge.ts>` + 桥 env）→
    /// `LaunchBridge` 随会话持有。**桥准备失败 → `Err`**（工厂走既有建会话
    /// 失败路径；spec: every session has ask_user —— 不降级为无工具会话）。
    /// 以 `PI_BIN`/PATH 解析的 pi 起会话（生产工厂路径）。
    pub fn spawn_with_bridge(
        cwd: PathBuf,
        trust: LaunchTrust,
        injection: pi_shell_rs::rpc::ToolInjection,
    ) -> Result<Self, String> {
        Self::spawn_with_bridge_and_bin(
            &pi_shell_rs::rpc::resolve_binary(),
            &cwd,
            trust,
            injection,
        )
    }

    /// 指定二进制的桥装配形态（测试：桩 pi 路径；形态同上）。
    ///
    /// **bin 由调用方解析后传入**（change add-global-settings design D3）：
    /// 生产工厂按 配置路径（硬失败, 不回退）> `PI_BIN` > 平台解析 的优先序
    /// 在每次 spawn 时读共享句柄算出 bin 再调本入口 —— 解析与优先序文档
    /// 见 `balabala-agent-gui` 的 `vm::settings::resolve_agent_bin` 与
    /// `vm::spawn_pi_session`。本函数只负责用给定 bin 起进程 + 装桥。
    ///
    /// change fix-agent-spawn-path（spec `agent-spawn-env`）：env = 桥 env
    /// + `launch_env::augment(bin)`（PATH 补全追加在桥后）。
    pub fn spawn_with_bridge_and_bin(
        bin: &str,
        cwd: &Path,
        trust: LaunchTrust,
        injection: pi_shell_rs::rpc::ToolInjection,
    ) -> Result<Self, String> {
        let bridge = pi_shell_rs::rpc::bridge::prepare_launch(
            injection,
            pi_shell_rs::rpc::bridge::BridgeConfig::default(),
        )
        .map_err(|e| format!("工具桥装配失败: {e}"))?;
        // 桥 args 在前、启动尾部在后（design D6：保住 argv 取证断言的语义）。
        let mut args = bridge.args.clone();
        args.extend(launch_tail(trust));
        let mut env = bridge.env.clone();
        env.extend(crate::launch_env::augment(bin));
        let mut session = RpcSession::spawn_with_env(bin, &args, Some(cwd), &env)
            .map_err(|e| format!("无法启动 pi ({bin}): {e}"))?;
        session.discard_events();
        Ok(Self {
            session: Mutex::new(session),
            bridge: Some(bridge),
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

    /// 优雅退出（design D7）：转调上游 `RpcSession::quit` —— abort → 清队 →
    /// 关 stdin → 等退出 → 超时兜底强杀，四态回执原样透传。
    fn quit(&mut self, force: bool, timeout: Duration) -> QuitOutcome {
        self.session
            .lock()
            .expect("rpc session lock")
            .quit(force, timeout)
    }

    /// agent 是否 idle（design D5）：发 `get_state` 按
    /// `!isStreaming && !isCompacting` 推导。
    ///
    /// **短临界区**：只取可克隆的命令句柄，阻塞的 ask 在锁外执行 —— 一次
    /// 最长 `IDLE_TIMEOUT` 的查询不得拖住同锁上的 `liveness`/`attach`。
    /// 任何失败折成 `None`（保守 → 弹框），不 panic。
    fn idle(&self) -> Option<bool> {
        let sender = self
            .session
            .lock()
            .expect("rpc session lock")
            .command_sender();
        let reply = sender.send_command(
            serde_json::json!({"type": "get_state"}),
            IDLE_TIMEOUT,
            ResponsePolicy::RequireSuccess,
        );
        idle_from_reply(reply)
    }

    /// 忙闲 = 上游活动观察口直读（change `activity-badge-and-quit-intent`
    /// design D2：纯原子读——不发 `get_state`、不订阅数据面、任意线程
    /// 短临界区，与 `liveness()` 同款纪律）。
    fn busy(&self) -> bool {
        self.session.lock().expect("rpc session lock").activity().busy()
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

/// `get_state` 回执 → idle 判定（design D5 的**单一收口**）。
///
/// `Ok` 按 `!isStreaming && !isCompacting` 推导；`Err`（超时 / transport 断 /
/// 失败回执）与字段缺失、非 bool 一律 `None` —— 调用方据此保守弹框，
/// 绝不静默中断在跑的轮次，也不在读路径上 panic。
fn idle_from_reply(reply: Result<serde_json::Value, ClientError>) -> Option<bool> {
    let state = reply.ok()?;
    let streaming = state.get("isStreaming")?.as_bool()?;
    let compacting = state.get("isCompacting")?.as_bool()?;
    Some(!streaming && !compacting)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn ok(streaming: bool, compacting: bool) -> Result<serde_json::Value, ClientError> {
        Ok(json!({"isStreaming": streaming, "isCompacting": compacting}))
    }

    /// design D5 推导口径：idle ⇔ 既不流式也不压缩。
    #[test]
    fn idle_from_state_covers_all_four_combinations() {
        assert_eq!(idle_from_reply(ok(false, false)), Some(true), "双假 = idle");
        assert_eq!(idle_from_reply(ok(true, false)), Some(false), "流式中 = 忙");
        assert_eq!(idle_from_reply(ok(false, true)), Some(false), "压缩中 = 忙");
        assert_eq!(idle_from_reply(ok(true, true)), Some(false), "双真 = 忙");
    }

    /// `get_state` 失败 / 超时 / 断链 → `None`（保守弹框），不得 panic。
    /// 超时走的就是 `ClientError::Timeout` 这条臂，与 transport/失败回执同途。
    #[test]
    fn idle_from_reply_maps_every_failure_to_none() {
        assert_eq!(idle_from_reply(Err(ClientError::Timeout)), None, "超时");
        assert_eq!(
            idle_from_reply(Err(ClientError::Transport("pump gone".into()))),
            None,
            "transport 断"
        );
        assert_eq!(
            idle_from_reply(Err(ClientError::Response(json!({"error": "boom"})))),
            None,
            "失败回执"
        );
    }

    /// 字段缺失 / 类型不对 → `None`（缺一不可猜，猜错就会静默中断）。
    #[test]
    fn idle_from_reply_requires_both_fields_as_bools() {
        assert_eq!(idle_from_reply(Ok(json!({"isStreaming": false}))), None, "缺 compacting");
        assert_eq!(idle_from_reply(Ok(json!({"isCompacting": false}))), None, "缺 streaming");
        assert_eq!(idle_from_reply(Ok(json!({}))), None, "空对象");
        assert_eq!(
            idle_from_reply(Ok(json!({"isStreaming": "no", "isCompacting": false}))),
            None,
            "非 bool"
        );
    }
}
