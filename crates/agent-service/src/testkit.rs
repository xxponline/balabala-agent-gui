//! crate 内单测替身：会话桩 [`StubSession`] + [`stub_factory`]（各测试共用）。
//!
//! change agent-sessions-kameo-migration 2.3：`TestMessaging`/`test_ctx`
//! （service-core 出站信封捕获）随旧 `Service` impl 退役 —— 断言面换
//! [`crate::service::PushCore`] 推口记录器。

#![allow(dead_code)] // 见上: 测试消费的预置件按需取用

use crate::session::{Liveness, SessionFactory, SessionIo};
use std::any::Any;
use std::sync::{Arc, Mutex};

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

    fn as_any(&self) -> &dyn Any {
        self
    }
}

/// 共享同一剧本的桩工厂（`create` 产出的桩与测试互见）。
pub(crate) fn stub_factory(script: Arc<Mutex<StubScript>>) -> SessionFactory {
    Arc::new(move |_name, _root| {
        Ok(Box::new(StubSession::new(Arc::clone(&script))) as Box<dyn SessionIo>)
    })
}
