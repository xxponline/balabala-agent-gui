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

use crate::contract::LaunchRecipe;
use crate::session::{IDLE_TIMEOUT, Liveness, QuitOutcome, SessionIo};
use app_core::contract::agent::SessionAttach;
use pi_shell_rs::gpui_agent::actor::RpcSession;
use pi_shell_rs::rpc::{ClientError, QuitOutcome as PiQuitOutcome, ResponsePolicy};
use pi_shell_rs::rpc::{ToolInjection, ToolSpec};
use std::any::Any;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::Duration;

/// 暂存提示词文件守卫（change `add-agent-templates` D5/task 3.2）：持有
/// 即语义 —— Drop 时删除临时文件（随会话 IO 释放/关闭）。
pub struct StagedPromptFile {
    path: PathBuf,
}

impl StagedPromptFile {
    pub fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for StagedPromptFile {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.path);
    }
}

/// 暂存系统提示词到唯一临时文件（逐字写入，返回守卫与路径）。
fn stage_prompt_file(prompt: &str) -> Result<StagedPromptFile, String> {
    use std::sync::atomic::{AtomicU64, Ordering};
    static SEQ: AtomicU64 = AtomicU64::new(0);
    let n = SEQ.fetch_add(1, Ordering::Relaxed);
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let path = std::env::temp_dir().join(format!(
        "balabala-agent-prompt-{}-{}-{}.txt",
        std::process::id(),
        now,
        n
    ));
    std::fs::write(&path, prompt)
        .map_err(|e| format!("写系统提示词临时文件失败 ({}): {e}", path.display()))?;
    Ok(StagedPromptFile { path })
}

/// 过滤注入工具清单（change `add-agent-templates` task 3.3；change
/// add-common-missive 3.1 加 `common_missive`）：只保留模板开关启用的
/// `ask_user` / `handoff_to_implement` / `common_missive`；其余（未知/
/// 关闭）剔除。
pub fn filter_injected_tools(recipe: &LaunchRecipe, tools: Vec<ToolSpec>) -> Vec<ToolSpec> {
    tools
        .into_iter()
        .filter(|t| {
            if t.name.starts_with("mcp__") {
                // change add-mcp-subsystem 2.2: `mcp__` 前缀保留给 MCP 子系统
                // —— 只有 MCP 端口登记进 recipe.mcp_tools 的名字放行；其他
                // 注入工具冒用该前缀一律拒绝。
                return recipe.mcp_tools.iter().any(|n| n == &t.name);
            }
            match t.name.as_str() {
                "ask_user" => recipe.tools.ask_user,
                "handoff_to_implement" => recipe.tools.handoff_to_implement,
                "common_missive" => recipe.tools.common_missive,
                _ => true,
            }
        })
        .collect()
}

/// 每次 spawn 追加的启动尾部（change `add-agent-templates` D5）：
///
/// 顺序: 信任报告扩展 `-e <临时 .ts>` → 模板工具旗标 → 工作区 skill
///       目录（change add-workspace-skills-injection D5）→ 暂存提示词 →
///       信任旗标（`--approve` / `--no-approve`）；恒在**桥 args 之后**
///       （`bridge_injection.rs` 取第一个 `-e` 验工具桥）。
///
/// 工具: 启用工具非空 → `--tools <逗号列表>`（内置 + 扩展 `codemode` +
///       已启用注入名，稳定顺序，change add-codemode-tool-switch D3）；
///       全关 → `--no-builtin-tools`（不加入任何 `mcp__` 条目）。
/// 技能: `recipe.skill_dirs` 每项展开为 `--skill <dir>`（pi 可重复）；
///       空列表不加任何旗标。
/// 提示词: 非空 → 暂存临时文件并 `--system-prompt <path>`，守卫随会话
///         IO 持有；空 → 不加任何 system-prompt 旗标。
fn launch_tail(recipe: &LaunchRecipe) -> Result<(Vec<String>, Option<StagedPromptFile>), String> {
    let mut tail = Vec::new();
    let mut staged = None;
    // change add-mcp-subsystem 2.3: 恒关 pi 原生 MCP（宿主 MCP 子系统是唯一
    // MCP 通路；不触碰用户/项目 `.pi/mcp.json`）。
    tail.push("--no-mcp".to_string());
    match pi_shell_rs::rpc::trust::launch_args() {
        Ok(args) => tail.extend(args),
        Err(e) => app_core::log::warn!("信任报告扩展注入失败（本次信任状态为未知）: {e}"),
    }
    let mut names: Vec<String> = recipe
        .tools
        .allowlist()
        .into_iter()
        .map(str::to_string)
        .collect();
    // change add-mcp-subsystem D8: MCP 工具名并入允许列表（独立于模板开关）。
    names.extend(recipe.mcp_tools.iter().cloned());
    if names.is_empty() {
        tail.push("--no-builtin-tools".to_string());
    } else {
        tail.push("--tools".to_string());
        tail.push(names.join(","));
    }
    for dir in &recipe.skill_dirs {
        tail.push("--skill".to_string());
        tail.push(dir.to_string_lossy().into_owned());
    }
    if !recipe.system_prompt.is_empty() {
        let file = stage_prompt_file(&recipe.system_prompt)?;
        tail.push("--system-prompt".to_string());
        tail.push(file.path().to_string_lossy().into_owned());
        staged = Some(file);
    }
    tail.push(if recipe.trusted {
        "--approve".to_string()
    } else {
        "--no-approve".to_string()
    });
    Ok((tail, staged))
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
    /// 暂存系统提示词守卫（change `add-agent-templates` task 3.2：随会话
    /// 关闭/Drop 清理）。
    #[allow(dead_code)]
    staged_prompt: Option<StagedPromptFile>,
}

impl RpcSessionIo {
    /// 以 `PI_BIN`/PATH 解析的 pi 起会话（生产工厂路径）。
    /// `recipe` = 模板解析出的启动配方（change `add-agent-templates` D5）。
    pub fn spawn(cwd: PathBuf, recipe: LaunchRecipe) -> Result<Self, String> {
        Self::spawn_with_bin(&pi_shell_rs::rpc::resolve_binary(), &cwd, recipe)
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
    pub fn spawn_with_bin(bin: &str, cwd: &Path, recipe: LaunchRecipe) -> Result<Self, String> {
        let env = crate::launch_env::augment(bin);
        let (tail, staged) = launch_tail(&recipe)?;
        let mut session = RpcSession::spawn_with_env(bin, &tail, Some(cwd), &env)?;
        session.discard_events();
        Ok(Self {
            session: Mutex::new(session),
            bridge: None,
            staged_prompt: staged,
        })
    }

    /// 工具桥装配形态 (change add-agent-ask-tool design D4)：
    /// `prepare_launch` → `spawn_with_env`（`-e <bridge.ts>` + 桥 env）→
    /// `LaunchBridge` 随会话持有。**桥准备失败 → `Err`**（工厂走既有建会话
    /// 失败路径；spec: every session has ask_user —— 不降级为无工具会话）。
    /// 以 `PI_BIN`/PATH 解析的 pi 起会话（生产工厂路径）。
    pub fn spawn_with_bridge(
        cwd: PathBuf,
        recipe: LaunchRecipe,
        injection: ToolInjection,
    ) -> Result<Self, String> {
        Self::spawn_with_bridge_and_bin(
            &pi_shell_rs::rpc::resolve_binary(),
            &cwd,
            recipe,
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
        recipe: LaunchRecipe,
        injection: ToolInjection,
    ) -> Result<Self, String> {
        let bridge = pi_shell_rs::rpc::bridge::prepare_launch(
            injection,
            pi_shell_rs::rpc::bridge::BridgeConfig::default(),
        )
        .map_err(|e| format!("工具桥装配失败: {e}"))?;
        // 桥 args 在前、启动尾部在后（design D5：保住 argv 取证断言的语义）。
        let mut args = bridge.args.clone();
        let (tail, staged) = launch_tail(&recipe)?;
        args.extend(tail);
        let mut env = bridge.env.clone();
        env.extend(crate::launch_env::augment(bin));
        let mut session = RpcSession::spawn_with_env(bin, &args, Some(cwd), &env)
            .map_err(|e| format!("无法启动 pi ({bin}): {e}"))?;
        session.discard_events();
        Ok(Self {
            session: Mutex::new(session),
            bridge: Some(bridge),
            staged_prompt: staged,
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
        let pi = self
            .session
            .lock()
            .expect("rpc session lock")
            .quit(force, timeout);
        // 三方类型收窄：pi 回执 → core 词汇镜像。
        match pi {
            PiQuitOutcome::ExitedGracefully => QuitOutcome::ExitedGracefully,
            PiQuitOutcome::KilledAfterTimeout => QuitOutcome::KilledAfterTimeout,
            PiQuitOutcome::Signaled => QuitOutcome::Signaled,
            PiQuitOutcome::AlreadyExited => QuitOutcome::AlreadyExited,
        }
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
            app_core::serde_json::json!({"type": "get_state"}),
            IDLE_TIMEOUT,
            ResponsePolicy::RequireSuccess,
        );
        idle_from_reply(reply)
    }

    /// 忙闲 = 上游活动观察口直读（change `activity-badge-and-quit-intent`
    /// design D2：纯原子读——不发 `get_state`、不订阅数据面、任意线程
    /// 短临界区，与 `liveness()` 同款纪律）。
    fn busy(&self) -> bool {
        self.session
            .lock()
            .expect("rpc session lock")
            .activity()
            .busy()
    }

    /// attach 三件（design D4 回执；`Some` = 可 attach）。
    fn attach_handles(&self) -> Option<SessionAttach> {
        let s = self.session.lock().expect("rpc session lock");
        Some(SessionAttach {
            rpc_actor: std::sync::Arc::new(s.actor_ref()),
            commander: std::sync::Arc::new(s.command_sender()),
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
fn idle_from_reply(reply: Result<app_core::serde_json::Value, ClientError>) -> Option<bool> {
    let state = reply.ok()?;
    let streaming = state.get("isStreaming")?.as_bool()?;
    let compacting = state.get("isCompacting")?.as_bool()?;
    Some(!streaming && !compacting)
}

#[cfg(test)]
mod tests {
    use super::*;
    use app_core::serde_json::json;

    fn ok(streaming: bool, compacting: bool) -> Result<app_core::serde_json::Value, ClientError> {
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
        assert_eq!(
            idle_from_reply(Ok(json!({"isStreaming": false}))),
            None,
            "缺 compacting"
        );
        assert_eq!(
            idle_from_reply(Ok(json!({"isCompacting": false}))),
            None,
            "缺 streaming"
        );
        assert_eq!(idle_from_reply(Ok(json!({}))), None, "空对象");
        assert_eq!(
            idle_from_reply(Ok(json!({"isStreaming": "no", "isCompacting": false}))),
            None,
            "非 bool"
        );
    }
}
