//! 测试会话基础设施（change agent-subsystem task 3.2/3.3；仅 `cfg(test)`）。
//!
//! 测试构建下 `bootstrap` 注册的工厂产出**可检视**测试会话：登记表按
//! project root 隔离（各测试 root 唯一 → 并行零互扰），测试持
//! `Arc<Mutex<TestSession>` 直读转发记录。embed group4：ANSI 帧/输入/
//! 尺寸/配色族已删（spec: REMOVED 旧渲染层）——桩只剩活性与关闭记录。

#![allow(dead_code)] // 各测试按需取用; 整体为测试地基

use agent_subsystem::session::{Liveness, SessionFactory, SessionIo};
use std::any::Any;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, OnceLock};

/// 可检视的测试会话状态（经 `SharedIo` 与服务侧共享）。
pub struct TestSession {
    pub alive: bool,
    /// 已见会话事件（design D6；`inject_output` 见输出自动置位 —— legacy
    /// 后端「输出即事件」折算，embed group4：drain 已删，折算点移注入缝）。
    pub saw_event: bool,
    pub shutdowns: u32,
    /// 本次 create 抵达工厂的模板启动配方（change `add-agent-templates`）。
    pub launch_recipe: agent_subsystem::contract::LaunchRecipe,
    /// idle 应答（change add-handoff-to-implement 7.1：转发的 IDLE 二次闸
    /// 要 `Some(true)` 才放行；默认 `None` = 不可答 —— 既有口径不变）。
    pub idle: Option<bool>,
}

impl Default for TestSession {
    fn default() -> Self {
        Self {
            alive: false,
            saw_event: false,
            shutdowns: 0,
            launch_recipe: agent_subsystem::template::default_template().recipe(),
            idle: None,
        }
    }
}

impl TestSession {
    pub fn running() -> Self {
        Self {
            alive: true,
            ..Self::default()
        }
    }

    /// legacy 后端折算「输出即事件」（design D6 口径不变）。
    pub fn inject_output(&mut self) {
        self.saw_event = true;
    }
}

/// 共享句柄：服务侧 `SessionIo` 与测试断言共用同一份状态。
pub type SharedSession = Arc<Mutex<TestSession>>;

fn registry() -> &'static Mutex<HashMap<PathBuf, Vec<SharedSession>>> {
    static REGISTRY: OnceLock<Mutex<HashMap<PathBuf, Vec<SharedSession>>>> = OnceLock::new();
    REGISTRY.get_or_init(|| Mutex::new(HashMap::new()))
}

/// 某 root 下已登记的全部测试会话（按创建序）。
pub fn sessions_of(root: &std::path::Path) -> Vec<SharedSession> {
    registry()
        .lock()
        .expect("test session registry")
        .get(root)
        .cloned()
        .unwrap_or_default()
}

/// 某 root 下各会话抵达工厂的模板启动配方（按创建序）。
pub fn launch_recipes_of(
    root: &std::path::Path,
) -> Vec<agent_subsystem::contract::LaunchRecipe> {
    sessions_of(root)
        .iter()
        .map(|s| s.lock().expect("test session").launch_recipe.clone())
        .collect()
}

/// 包一层共享状态的 `SessionIo`（服务侧持有）。
struct SharedIo(SharedSession);

impl SessionIo for SharedIo {
    fn liveness(&self) -> Liveness {
        let s = self.0.lock().expect("test session");
        Liveness {
            process_alive: s.alive,
            saw_event: s.saw_event,
            // 测试会话无独立关闭位：终止经 `alive=false` 折入 process_alive。
            closed: false,
        }
    }
    fn shutdown(&mut self) {
        self.0.lock().expect("test session").shutdowns += 1;
    }
    /// idle 透传（默认 `None` = 不可答；e2e 置 `Some(true)` 放行转发）。
    fn idle(&self) -> Option<bool> {
        self.0.lock().expect("test session").idle
    }
    fn as_any(&self) -> &dyn Any {
        self
    }
}

// ---------- change add-handoff-to-implement 7.1：测试注入通道 ----------

/// 全局注入记录（`(composite, payload)` 序；与 outbox 登记的记录型通道
/// 共享 —— 测试据此断言「内容真的进了目标会话」，生产同位是
/// `CommanderSink` 的 pi RPC 注入）。
fn delivered() -> &'static Mutex<Vec<(String, app_core::serde_json::Value)>> {
    static DELIVERED: OnceLock<Mutex<Vec<(String, app_core::serde_json::Value)>>> = OnceLock::new();
    DELIVERED.get_or_init(|| Mutex::new(Vec::new()))
}

/// 读全部注入记录（(composite, payload) 序）。
pub fn delivered_payloads() -> Vec<(String, app_core::serde_json::Value)> {
    delivered()
        .lock()
        .expect("delivered payloads")
        .clone()
}

/// 清空注入记录（用例前置）。
pub fn clear_delivered() {
    delivered()
        .lock()
        .expect("delivered payloads")
        .clear();
}

/// 记录型注入通道（`answer::FeedbackSink` 实现；登记到 outbox 的测试等价位）。
struct RecordingSink(String);

impl agent_subsystem::inject::FeedbackSink for RecordingSink {
    fn deliver(&self, payload: app_core::serde_json::Value) -> Result<(), String> {
        delivered()
            .lock()
            .expect("delivered payloads")
            .push((self.0.clone(), payload));
        Ok(())
    }
}

/// 测试工厂：产出登记入表的共享会话（`create` 的 root = 登记键）。
///
/// **root 标记文件约定**：root 下存在 `.rpc_bin`（内容 = 二进制路径）时
/// 真实 spawn 嵌入会话（stub pi e2e — input_kick 类测试用）；否则产出
/// 可检视测试会话（计数/帧脚本）。
///
/// **全局设置硬失败/优先序闸**（change add-global-settings D3, 与生产
/// `spawn_pi_session` 同源 —— 共享 `resolve_agent_bin`, 判据不漂移）：
/// 设置句柄里配置了非空 pi 路径时，每次创建先校验 —— 陈旧路径 → `Err`
/// 点名该路径（spec: Invalid configured path fails session creation
/// visibly, 测试构建同样成立）；有效配置 → 用它真实 spawn（与 `.rpc_bin`
/// 同机制, 无桥）。配置为空 → 走标记/桩语义（不读 `PI_BIN`, 测试确定性）。
pub fn factory(settings: crate::vm::settings::SettingsHandle) -> SessionFactory {
    factory_with_outbox(settings, None)
}

/// 带注入通道的测试工厂（change add-handoff-to-implement 7.1）：与生产
/// `spawn_pi_session` **同位** —— 平桩会话登记一条记录型通道到 outbox，
/// 转发/回答的送达面在测试构建同样成立（生产登记的是 `CommanderSink`）。
pub fn factory_with_outbox(
    settings: crate::vm::settings::SettingsHandle,
    outbox: Option<agent_subsystem::inject::AnswerOutbox>,
) -> SessionFactory {
    Arc::new(move |name, opts| {
        let root = opts.root;
        let recipe = opts.recipe;
        // add-global-settings D3 硬失败/优先序闸 (与生产 spawn_pi_session
        // 同源: 共享 resolve_agent_bin, 判据不漂移)。
        let configured = settings
            .read()
            .expect("settings handle poisoned")
            .pi_agent_path
            .clone();
        if !configured.is_empty() {
            let bin = crate::vm::settings::resolve_agent_bin(&configured, None)?;
            let io = agent_subsystem::rpc_io::RpcSessionIo::spawn_with_bin(&bin, &root, recipe)?;
            return Ok(Box::new(io) as Box<dyn SessionIo>);
        }
        // embed change task 2.4: `.rpc_bin` → RpcSession 后端 (可 attach,
        // design D2)；旧 `.pi_bin` embed 后端已随 group4 删除。
        let marker_rpc = root.join(".rpc_bin");
        if marker_rpc.exists() {
            let bin = std::fs::read_to_string(&marker_rpc)
                .map_err(|e| format!(".rpc_bin 读取失败: {e}"))?;
            let io = agent_subsystem::rpc_io::RpcSessionIo::spawn_with_bin(
                bin.trim(),
                &root,
                recipe,
            )?;
            return Ok(Box::new(io) as Box<dyn SessionIo>);
        }
        let session: SharedSession = Arc::new(Mutex::new(TestSession {
            alive: true,
            launch_recipe: recipe,
            ..TestSession::default()
        }));
        registry()
            .lock()
            .expect("test session registry")
            .entry(root.clone())
            .or_default()
            .push(Arc::clone(&session));
        // 注入通道登记（生产同位 = `attach_handles()` 后的 CommanderSink）。
        if let Some(outbox) = &outbox {
            outbox.register(
                crate::vm::ask_tool::composite_id(&root, &name),
                Arc::new(RecordingSink(
                    crate::vm::ask_tool::composite_id(&root, &name),
                )),
            );
        }
        Ok(Box::new(SharedIo(session)) as Box<dyn SessionIo>)
    })
}

/// 经服务创建会话并等投影镜像就位（真实 tokio 线程 → 轮询等）。
/// 返回 (SessionId, 共享状态) — 真 spawn 路径无共享状态（None）。
/// 默认走 Default 模板。
pub fn create_session(
    cx: &mut gpui::gpui_kit::TestAppContext,
    app: &gpui::gpui_kit::Entity<crate::app::TerminalApp>,
    root: &std::path::Path,
) -> (agent_subsystem::contract::SessionId, Option<SharedSession>) {
    create_session_with_template(
        cx,
        app,
        root,
        agent_subsystem::contract::TemplateId::DEFAULT,
    )
}

/// 带模板 id 的创建（change `add-agent-templates` D4：单入口弹出模板选择
/// 框，测试在此确认所选模板 id）。
pub fn create_session_with_template(
    cx: &mut gpui::gpui_kit::TestAppContext,
    app: &gpui::gpui_kit::Entity<crate::app::TerminalApp>,
    root: &std::path::Path,
    template_id: agent_subsystem::contract::TemplateId,
) -> (agent_subsystem::contract::SessionId, Option<SharedSession>) {
    let location = agent_subsystem::contract::SessionLocation::from_working_dir(root.to_path_buf());
    create_session_at(cx, app, location, template_id)
}

/// 若模板选择框在途则确认指定模板 id（返回是否答了一次）。
pub fn confirm_template_picker(
    cx: &mut gpui::gpui_kit::TestAppContext,
    app: &gpui::gpui_kit::Entity<crate::app::TerminalApp>,
    template_id: agent_subsystem::contract::TemplateId,
) -> bool {
    let picker_id = cx.update(|cx| {
        let app = app.read(cx);
        app.domains
            .dialog
            .peek_effects()
            .into_iter()
            .rev()
            .find_map(|e| match e {
                dialog_subsystem::Effect::Open {
                    id,
                    spec: dialog_subsystem::DialogSpec::Select { .. },
                } => Some(id),
                _ => None,
            })
            .or_else(|| {
                app.dialog_view
                    .read(cx)
                    .frame()
                    .and_then(|f| {
                        matches!(f.spec, dialog_subsystem::DialogSpec::Select { .. })
                            .then_some(f.id)
                    })
            })
    });
    if let Some(id) = picker_id {
        app.update(cx, |app, _| {
            app.domains.dialog.answer(
                id,
                dialog_subsystem::Answer::Select {
                    decision: dialog_subsystem::InputDecision::Confirm,
                    id: Some(template_id.0.to_string()),
                },
            );
        });
        true
    } else {
        false
    }
}

/// 带显式归属位置 + 模板的创建。
pub fn create_session_at(
    cx: &mut gpui::gpui_kit::TestAppContext,
    app: &gpui::gpui_kit::Entity<crate::app::TerminalApp>,
    location: agent_subsystem::contract::SessionLocation,
    template_id: agent_subsystem::contract::TemplateId,
) -> (agent_subsystem::contract::SessionId, Option<SharedSession>) {
    use agent_subsystem::contract::SessionId;
    let root = location.working_dir.clone();
    let root = root.as_path();
    // 基线: 同 root 已有会话 — 等"新增"而非"存在" (同 root 多次 create)
    let before: Vec<SessionId> = app.read_with(cx, |app, _| {
        app.domains
            .sessions_view()
            .map(|v| {
                v.sessions
                    .iter()
                    .filter(|s| s.working_dir() == root)
                    .map(|s| s.id)
                    .collect()
            })
            .unwrap_or_default()
    });
    app.update(cx, |app, cx| app.create_agent(location, cx));
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(3);
    let mut iters: u32 = 0;
    let mut max_iter_ms: u128 = 0;
    loop {
        iters += 1;
        let t0 = std::time::Instant::now();
        cx.run_until_parked();
        // 手动驱动泵: 多数测试不启 50ms 更新循环 — view 镜像只能靠
        // poll_sessions 消费 mailbox (真实 tokio 线程的回执/投影事件)
        app.update(cx, |app, cx| {
            app.poll_sessions(cx);
        });
        // 模板选择框：发现 Select open 效果（或已上屏的框）→ 确认所选模板。
        confirm_template_picker(cx, app, template_id);
        let found: Option<SessionId> = app.read_with(cx, |app, _| -> Option<SessionId> {
            let view = app.domains.sessions_view()?;
            view.sessions
                .iter()
                .filter(|s| s.working_dir() == root && !before.contains(&s.id))
                .map(|s| s.id)
                .max()
        });
        if let Some(id) = found {
            let shared = sessions_of(root).last().cloned();
            return (id, shared);
        }
        if std::time::Instant::now() >= deadline {
            // 诊断: 超时时带上 ask 结果面 + 循环节奏 定位卡点
            // create 走 typed 命令 (change agent-sessions-kameo-migration);
            // 诊断留失败反馈 + watch 身份两项 (change retire-router-vml 3.2,
            // 断言面不变; 反馈读口随 notice 退役换单 dialog 通知框)。
            let watch_sent = app.read_with(cx, |app, _| app.domains.watch.agent_watch_sent);
            let notice = cx.update(|cx| crate::view::test_kit::notice_text(app.read(cx), cx));
            panic!(
                "create 会话超时: {root:?} (notice={notice:?} watch_sent={watch_sent} \
                 iters={iters} max_iter_ms={max_iter_ms})"
            );
        }
        max_iter_ms = max_iter_ms.max(t0.elapsed().as_millis());
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
}

pub fn inject_view(
    cx: &mut gpui::gpui_kit::TestAppContext,
    app: &gpui::gpui_kit::Entity<crate::app::TerminalApp>,
    entries: Vec<(PathBuf, String, agent_subsystem::contract::SessionStatus)>,
    active_ix: Option<usize>,
) -> Vec<agent_subsystem::contract::SessionId> {
    let mut ids = Vec::new();
    for (root, _name, _status) in entries {
        // 经服务创建 (TestSession 工厂): 服务投影是 sessions_view 的唯一
        // 写者 — 直写字段会被冷启动/事件投影覆盖 (实测教训)。
        let (id, _shared) = create_session(cx, app, &root);
        ids.push(id);
    }
    if let Some(ix) = active_ix {
        let target = ids[ix];
        app.update(cx, |app, _cx| {
            // change agent-sessions-kameo-migration D3: select 走 typed 命令
            let _ = app.domains.sessions.select(target);
        });
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(3);
        loop {
            cx.run_until_parked();
            app.update(cx, |app, cx| {
                app.poll_sessions(cx);
            });
            if app.read_with(cx, |app, cx| app.active_session(cx)) == Some(target) {
                break;
            }
            assert!(
                std::time::Instant::now() < deadline,
                "select 回执未镜像 active"
            );
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
    }
    ids
}

/// 轮询等待（真实 tokio 线程 + 虚拟时钟混合；每轮推进泵）。
pub fn wait_until(
    cx: &mut gpui::gpui_kit::TestAppContext,
    mut pred: impl FnMut() -> bool,
    what: &str,
) {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(3);
    loop {
        cx.run_until_parked();
        if pred() {
            return;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "等待超时: {what}"
        );
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
}

// ---------- change add-global-settings task 2.2: 工厂硬失败闸 ----------

#[cfg(test)]
mod tests {
    use super::*;
    use crate::vm::settings::{AppSettings, SettingsHandle};
    use std::sync::{Arc, RwLock};

    fn handle_with(path: &str) -> SettingsHandle {
        Arc::new(RwLock::new(AppSettings {
            pi_agent_path: path.to_string(),
        }))
    }

    /// 工厂入参包装 (change agent-launch-trust-menu: `root` 收进
    /// `LaunchOpts`, trust 取默认口径 —— 本组测试不关心信任态)。
    fn opts(root: std::path::PathBuf) -> agent_subsystem::session::LaunchOpts {
        let location =
            agent_subsystem::contract::SessionLocation::from_working_dir(root.clone());
        agent_subsystem::session::LaunchOpts {
            root,
            recipe: agent_subsystem::template::default_template().recipe(),
            location,
        }
    }

    /// task 2.2: 陈旧配置路径 → 工厂 `Err` **点名该路径** (spec: Invalid
    /// configured path fails session creation visibly) —— 与 `.rpc_bin`
    /// 坏二进制同款失败面, 但失败源是全局设置。
    #[test]
    fn factory_stale_settings_path_returns_err_naming_path() {
        let stale = "/nonexistent/stale-pi-binary-xyz";
        let factory = factory(handle_with(stale));
        let err = match factory("s".into(), opts(std::path::PathBuf::from("/tmp"))) {
            Ok(_) => panic!("陈旧配置路径必须 Err"),
            Err(e) => e,
        };
        assert!(
            err.contains(stale),
            "Err 须点名无效路径 (spec: notice naming the invalid path): {err}"
        );
    }

    /// task 2.3 晚绑定: 句柄值在两次创建之间被改 → 第二次读到新值
    /// (design D4: 工厂每 spawn 重读, 保存 → 下一个会话即用)。
    #[test]
    fn factory_reads_settings_handle_on_every_spawn() {
        let handle = handle_with("");
        let factory = factory(handle.clone());

        // 第一次: 空配置 → 走桩语义 Ok
        let root = std::env::temp_dir().join(format!(
            "factory-late-bind-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&root).expect("mkdir");
        factory("a".into(), opts(root.clone())).expect("空配置 = 桩会话");

        // 改成陈旧路径 → 第二次创建立即 Err (读到新值, 非装配期冻结)
        handle
            .write()
            .expect("settings lock")
            .pi_agent_path = "/nonexistent/stale-pi-binary-xyz".to_string();
        let err = match factory("b".into(), opts(root.clone())) {
            Ok(_) => panic!("改后第二次创建须 Err"),
            Err(e) => e,
        };
        assert!(err.contains("/nonexistent/stale-pi-binary-xyz"), "{err}");

        // 改回空 → 第三次恢复 Ok (晚绑定双向)
        handle
            .write()
            .expect("settings lock")
            .pi_agent_path = String::new();
        factory("c".into(), opts(root.clone())).expect("改回空 = 桩会话");

        let _ = std::fs::remove_dir_all(&root);
    }
}
