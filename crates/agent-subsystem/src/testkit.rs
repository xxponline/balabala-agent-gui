//! crate 内单测替身：会话桩 [`StubSession`] + [`stub_factory`]（各测试共用）。
//!
//! change agent-sessions-kameo-migration 2.3：断言面用
//! [`crate::service::PushCore`] 推口记录器。

#![allow(dead_code)] // 见上: 测试消费的预置件按需取用

use crate::session::{Liveness, SessionFactory, SessionIo};
use pi_shell_rs::rpc::QuitOutcome;
use std::any::Any;
use std::sync::{Arc, Mutex};
use std::time::Duration;

// ---------- 会话桩 (task 2.1) ----------

/// 桩会话的共享剧本：测试直改字段驱动行为、回读记录断言。
/// 默认**存活**（`alive: true`）——模拟正常会话；终态测试显式置 false。
/// `saw_event`（design D6）：legacy 后端「输出即事件」折算落
/// [`StubScript::inject_output`]（embed group4：drain 已删），测试亦可
/// 直置——零输出驱动 Running 的换源判别。
pub(crate) struct StubScript {
    /// 存活标志。
    pub alive: bool,
    /// 已见会话事件（design D6 徽章换源的三原子位之一；legacy 后端折算
    /// 「输出即事件」落在 [`StubScript::inject_output`]）。
    pub saw_event: bool,
    pub shutdowns: u32,
    /// 桩的 idle 应答（design D5 三态：`Some(true)` idle / `Some(false)` 忙 /
    /// `None` 不可答）。默认 `None` = "查询超时/不可答"同途。
    pub idle: Option<bool>,
    /// 桩的活动位（change `activity-badge-and-quit-intent` design D2）：
    /// `true` = 执行中。默认 `false`（新会话即闲）。
    pub busy: bool,
    /// 优雅退出调用记录 `(force, timeout_ms)`（change
    /// `graceful-session-close` design D4）—— 与 [`StubScript::shutdowns`]
    /// 互斥见证：换底后前者有值、后者为 0。
    pub quits: Vec<(bool, u128)>,
    /// 工厂收到的启动口径序列（change `agent-launch-trust-menu` D4）：
    /// 按创建序记录，测试据此断言入口选定值**原样抵达**工厂。
    pub launches: Vec<crate::contract::LaunchRecipe>,
    /// 关闭链**顺序**见证（design D4：`publish` 先于 `quit`）：桩 `quit`
    /// 追加 `"quit"`，测试侧投影 recorder 追加 `"publish"`，同一 Arc 见先后。
    pub log: Arc<Mutex<Vec<&'static str>>>,
}

impl StubScript {
    /// legacy 后端折算「输出即事件」（embed group4：drain 已删，折算点
    /// 移到注入缝 —— 见 design D6 口径不变）。
    pub fn inject_output(&mut self) {
        self.saw_event = true;
    }
}

impl Default for StubScript {
    fn default() -> Self {
        Self {
            alive: true,
            saw_event: false,
            shutdowns: 0,
            idle: None,
            busy: false,
            quits: Vec::new(),
            launches: Vec::new(),
            log: Arc::new(Mutex::new(Vec::new())),
        }
    }
}

/// 可脚本化会话桩（与测试共享 `Arc<Mutex<StubScript>>`）。
pub(crate) struct StubSession {
    script: Arc<Mutex<StubScript>>,
}

impl StubSession {
    pub fn new(script: Arc<Mutex<StubScript>>) -> Self {
        Self { script }
    }
}

impl SessionIo for StubSession {
    fn liveness(&self) -> Liveness {
        let s = self.script.lock().expect("stub script");
        Liveness {
            process_alive: s.alive,
            saw_event: s.saw_event,
            // 桩无独立关闭位：终止经 `alive=false` 折入 process_alive。
            closed: false,
        }
    }

    fn shutdown(&mut self) {
        self.script.lock().expect("stub script").shutdowns += 1;
    }

    /// idle 应答（design D5）：原样透传剧本值 —— 服务侧不得改写或推断。
    fn idle(&self) -> Option<bool> {
        self.script.lock().expect("stub script").idle
    }

    /// 活动位（design D2）：原样透传剧本值——tick 只采样不推断。
    fn busy(&self) -> bool {
        self.script.lock().expect("stub script").busy
    }

    /// 优雅退出（design D4 换底后的断言面）：只**记录**不退化调用
    /// `shutdown` —— 换底是否生效由 `quits` 非空且 `shutdowns == 0` 见证。
    /// 顺序见证见 [`StubScript::log`]。
    fn quit(&mut self, force: bool, timeout: Duration) -> QuitOutcome {
        let mut s = self.script.lock().expect("stub script");
        s.quits.push((force, timeout.as_millis()));
        s.log.lock().expect("stub seq log").push("quit");
        QuitOutcome::KilledAfterTimeout
    }

    fn as_any(&self) -> &dyn Any {
        self
    }
}

/// 共享同一剧本的桩工厂（`create` 产出的桩与测试互见）。
pub(crate) fn stub_factory(script: Arc<Mutex<StubScript>>) -> SessionFactory {
    let record = Arc::clone(&script);
    Arc::new(move |_name, opts| {
        record
            .lock()
            .expect("stub script")
            .launches
            .push(opts.recipe);
        Ok(Box::new(StubSession::new(Arc::clone(&script))) as Box<dyn SessionIo>)
    })
}
