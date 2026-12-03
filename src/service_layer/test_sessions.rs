//! 测试会话基础设施（change agent-service task 3.2/3.3；仅 `cfg(test)`）。
//!
//! 测试构建下 `bootstrap` 注册的工厂产出**可检视**测试会话：登记表按
//! project root 隔离（各测试 root 唯一 → 并行零互扰），测试持
//! `Arc<Mutex<TestSession>` 直读转发记录。embed group4：ANSI 帧/输入/
//! 尺寸/配色族已删（spec: REMOVED 旧渲染层）——桩只剩活性与关闭记录。

#![allow(dead_code)] // 各测试按需取用; 整体为测试地基

use view_model_layer::types::agent::session::{Liveness, SessionFactory, SessionIo};
use std::any::Any;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, OnceLock};

/// 可检视的测试会话状态（经 `SharedIo` 与服务侧共享）。
#[derive(Default)]
pub struct TestSession {
    pub alive: bool,
    /// 已见会话事件（design D6；`inject_output` 见输出自动置位 —— legacy
    /// 后端「输出即事件」折算，embed group4：drain 已删，折算点移注入缝）。
    pub saw_event: bool,
    pub shutdowns: u32,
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
    fn as_any(&self) -> &dyn Any {
        self
    }
}

/// 测试工厂：产出登记入表的共享会话（`create` 的 root = 登记键）。
///
/// **root 标记文件约定**：root 下存在 `.pi_bin`（内容 = 二进制路径）时
/// 真实 spawn 嵌入会话（stub pi e2e — input_kick 类测试用）；否则产出
/// 可检视测试会话（计数/帧脚本）。
pub fn factory() -> SessionFactory {
    Arc::new(|_name, root| {
        // embed change task 2.4: `.rpc_bin` → RpcSession 后端 (可 attach,
        // design D2)；旧 `.pi_bin` embed 后端已随 group4 删除。
        let marker_rpc = root.join(".rpc_bin");
        if marker_rpc.exists() {
            let bin = std::fs::read_to_string(&marker_rpc)
                .map_err(|e| format!(".rpc_bin 读取失败: {e}"))?;
            let io = view_model_layer::types::agent::rpc_io::RpcSessionIo::spawn_with_bin(
                bin.trim(),
                &root,
            )?;
            return Ok(Box::new(io) as Box<dyn SessionIo>);
        }
        let session: SharedSession = Arc::new(Mutex::new(TestSession::running()));
        registry()
            .lock()
            .expect("test session registry")
            .entry(root)
            .or_default()
            .push(Arc::clone(&session));
        Ok(Box::new(SharedIo(session)) as Box<dyn SessionIo>)
    })
}

/// 经服务创建会话并等投影镜像就位（真实 tokio 线程 → 轮询等）。
/// 返回 (SessionId, 共享状态) — 真 spawn 路径无共享状态（None）。
pub fn create_session(
    cx: &mut gpui_kit::TestAppContext,
    app: &gpui_kit::Entity<crate::app::TerminalApp>,
    root: &std::path::Path,
) -> (view_model_layer::types::agent::contract::SessionId, Option<SharedSession>) {
    use view_model_layer::types::agent::contract::SessionId;
    // 基线: 同 root 已有会话 — 等"新增"而非"存在" (同 root 多次 create)
    let before: Vec<SessionId> = app.read_with(cx, |app, _| {
        app.service_layer
            .sessions_view(None, )
            .map(|v| {
                v.sessions
                    .iter()
                    .filter(|s| s.project_root == root)
                    .map(|s| s.id)
                    .collect()
            })
            .unwrap_or_default()
    });
    app.update(cx, |app, cx| app.create_agent(root, cx));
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
        let found: Option<SessionId> = app.read_with(cx, |app, _| -> Option<SessionId> {
            let view = app.service_layer.sessions_view(None, )?;
            view.sessions
                .iter()
                .filter(|s| s.project_root == root && !before.contains(&s.id))
                .map(|s| s.id)
                .max()
        });
        if let Some(id) = found {
            let shared = sessions_of(root).last().cloned();
            return (id, shared);
        }
        if std::time::Instant::now() >= deadline {
            // 诊断: 超时时带上 ask 结果面 + 循环节奏 定位卡点
            let (notice, dead, pending, create_trace, watch_sent, events_seen, state_sent) =
                app.read_with(cx, |app, _| {
                    let mgr = &app.service_layer.manager;
                    let dead: Vec<String> = mgr
                        .dead_letters()
                        .iter()
                        .map(|d| format!("{}:{:?}", d.kind, d.reason))
                        .collect();
                    let create_trace: Vec<String> = mgr
                        .trace_entries()
                        .iter()
                        .filter(|t| t.kind == view_model_layer::types::agent::contract::KIND_CREATE)
                        .map(|t| format!("{:?}:{}", t.direction, t.kind))
                        .collect();
                    let state_sent = mgr
                        .trace_entries()
                        .iter()
                        .filter(|t| t.kind == view_model_layer::types::KIND_STATE_CHANGE)
                        .count();
                    (
                        app.service_layer.bus_health.notice.clone(),
                        dead,
                        mgr.pending_count(),
                        create_trace,
                        app.service_layer.sessions.watch_sent,
                        app.service_layer.events_seen,
                        state_sent,
                    )
                });
            panic!(
                "create 会话超时: {root:?} (notice={notice:?} dead={dead:?} pending={pending} \
                 create_trace={create_trace:?} watch_sent={watch_sent} events_seen={events_seen} \
                 state_sent={state_sent} iters={iters} max_iter_ms={max_iter_ms})"
            );
        }
        max_iter_ms = max_iter_ms.max(t0.elapsed().as_millis());
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
}

pub fn inject_view(
    cx: &mut gpui_kit::TestAppContext,
    app: &gpui_kit::Entity<crate::app::TerminalApp>,
    entries: Vec<(PathBuf, String, view_model_layer::types::agent::contract::SessionStatus)>,
    active_ix: Option<usize>,
) -> Vec<view_model_layer::types::agent::contract::SessionId> {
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
            use view_model_layer::types::agent::contract::{KIND_SELECT, SelectReq};
            use view_model_layer::types::{Payload, Route};
            let _ = app.service_layer.submit_control(None, 
                Route::Service("agent".into()),
                crate::service_layer::CtrlOp::Select,
                KIND_SELECT,
                Payload::new(SelectReq(target)),
                "切换会话",
            );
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
    cx: &mut gpui_kit::TestAppContext,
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
