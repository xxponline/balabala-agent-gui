//! debug-console change task 7.2: threads/pipeline section
//! (design D2/D9/D10, specs/debug-console *Threads and pipeline section*)。
//!
//! Entity 按秒采样并渲染四项 (GUI 手里直读, D8 注记零通路=直接读):
//! 1. **OS 线程数** — [`process_thread_count`] OS 真值 (design D9),
//!    `None` → 行文 `unavailable` (spec: 不给编造数字);
//! 2. **`dropped_frames`** — agent-service 进程级丢帧累计 (task 3.1);
//! 3. **`sessions_view` 会话数**;
//! 4. **actor 通路计数** (按域归因; clean-batch task 5.1)。
//!
//! change `retire-router-vml` (spec debug-console MODIFIED): 原
//! `pending=` / `listener积压=` 两行随 Router/Listener 退役 —— **退役行
//! 不渲染**; 登记件状态 (`sample_states`) 采样入 VM 但不占行文 (debug
//! 面板只读 VM 快照, 不持 transport 句柄 —— spec *Debug introspection
//! also goes through a view-model*)。
//!
//! **四项的真源是 `BusHealthVM`**（task 5.5, design D14）:
//! - actor 计数由**每拍泵**采样 (`sample_actor`, 脏门);
//! - 1/2/3 由本 section **可见时**回灌 (`sample_env`: OS 真值作参数传入,
//!   D27 VM 零 IO) —— OS 查询仍受可见性门控 (spec *sampled only while
//!   the section is visible*)。
//! 两拍各带**脏门**: 逐项同值不 notify (D14 —— 同拍重复由 gpui 合并,
//! 跨拍同值靠 VM 内的脏门)。原先的 `cfg(test) OVERRIDE` 静态注入缝随之
//! **退役**: 测试无头喂 VM 即可 (见 `threads_pipeline_tests`)。
//!
//! **采样仅签可见 (design D10)**: 每秒醒一拍先过
//! [`TerminalApp::is_section_visible`] — 关签或切走 → 不采不刷; 未打开
//! = 无实体 = 无任务。1s 任务的 [`Task`] 持在实体字段: 实体亡 → Task 亡
//! → 取消。
//!
//! "不可见即不采样" 的断言走 **OS 查询调用计数探针** (见
//! [`crate::debug::thread_count::os_query_calls`], 线程本地, 只数本测试线程)。

use std::time::Duration;

use agent_service::service::dropped_frames;
use gpui_kit::base::TestTextExt;
use gpui_kit::{
    AnyView, App, AppContext, AsyncApp, Context, IntoElement, ParentElement, Render, Styled, Task,
    WeakEntity, Window, div,
};

use crate::app::TerminalApp;
use crate::debug::thread_count::process_thread_count;

/// 一拍采样 (四项 — specs/debug-console 数据口径, retire-router-vml
/// 换血)。值一律从
/// `BusHealthVM` 快照折算, 本结构不再自持状态。
#[derive(Clone, Debug)]
struct Snapshot {
    /// OS 真值线程数 (None = 平台查询失败 → 行文 unavailable)。
    threads: Option<u32>,
    /// 进程级丢帧累计 (agent-service 只读暴露)。
    dropped_frames: u64,
    /// 当前会话数 (sessions_view 镜像; 无快照 = 0)。
    sessions: usize,
    /// actor 路计数（按域归因；change clean-batch task 5.1）。
    actor_counts: std::collections::BTreeMap<&'static str, crate::service_layer::bus_health::ActorDomainCounts>,
}

/// 从 VM 快照折算四项 (渲染与采样同源)。
fn from_vm(vm: &crate::service_layer::bus_health::BusHealthVM) -> Snapshot {
    Snapshot {
        threads: vm.threads,
        dropped_frames: vm.dropped_frames,
        sessions: vm.sessions,
        actor_counts: vm.actor_counts.clone(),
    }
}

/// 四行文 — 渲染与测试断言同源 (值内嵌行文; 测试另按注入值独立再断)。
/// 末行 = actor 路计数按域展开 (change clean-batch task 5.1: 四域
/// 失败可见, 语义等价旧总线死信读数、来源换位)。`pending=`/
/// `listener积压=` 行随总线退役删除 (retire-router-vml, spec 授权)。
fn rows(s: &Snapshot) -> [String; 4] {
    let actor_line = if s.actor_counts.is_empty() {
        "actor通路: (未采样)".to_string()
    } else {
        let parts: Vec<String> = s
            .actor_counts
            .iter()
            .map(|(domain, c)| {
                format!("{domain} 失败={} 超时={}", c.send_fails, c.ask_timeouts)
            })
            .collect();
        format!("actor通路: {}", parts.join(" | "))
    };
    [
        match s.threads {
            Some(n) => format!("OS线程数={n}"),
            None => "OS线程数=unavailable".to_string(),
        },
        format!("dropped_frames={}", s.dropped_frames),
        format!("sessions={}", s.sessions),
        actor_line,
    ]
}

/// threads/pipeline section 渲染体 (design D2: section = Entity)。
pub struct ThreadsPipelineSection {
    /// section id — D10 可见性门控的 dedup 键 (开签登记 / 关签摘除)。
    id: &'static str,
    /// 所属工作台 (门控查 dedup 表 + 中心激活签)。
    app: WeakEntity<TerminalApp>,
    /// 1s 采样任务 — 持即活; 实体亡 → Task 亡 → 取消 (关闭即停)。
    // never-read: 存活即语义 (parent 模块 allow(dead_code))
    task: Task<()>,
}

/// 注册表工厂 (task 8.1 消费): 建 Entity 并起 1s 采样任务, 类型擦除。
///
/// **无构造拍**: 工厂跑在 `open_debug_section` 的 `&mut self` 更新里,
/// 此刻 TerminalApp 正在 update — 读即 panic (entity_map 借用守卫);
/// 首拍由 1s 任务完成 (开签后 ≤1s 出值, spec: 可见时 ≥1/s 刷新)。
pub fn factory(
    id: &'static str,
    cx: &mut App,
    app: gpui_kit::WeakEntity<TerminalApp>,
    _handles: &crate::domain_handles::DomainHandles,
) -> AnyView {
    cx.new(|cx| ThreadsPipelineSection::new(id, app, cx)).into()
}

impl ThreadsPipelineSection {
    fn new(
        id: &'static str,
        app: WeakEntity<TerminalApp>,
        cx: &mut Context<Self>,
    ) -> Self {
        // spawn 闭包首参即 WeakEntity<Self> (Context::spawn 契约, app.rs
        // 同款) — 构造闭包内实体值未落位, 不调 cx.entity() (upgrade panic)。
        let task = cx.spawn(async move |this, cx: &mut AsyncApp| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_secs(1))
                    .await;
                let Some(section) = this.upgrade() else {
                    break; // 实体亡 (关签) — 任务止
                };
                section.update(cx, |this, cx| this.tick(cx));
            }
        });
        Self { id, app, task }
    }

    /// 1s 一拍: 可见性门控 (D10) → 环境拍回灌 VM → 刷帧。
    fn tick(&mut self, cx: &mut Context<Self>) {
        let Some(app) = self.app.upgrade() else {
            return; // 工作台亡 (窗口拆除) — 止
        };
        if !app.read(cx).is_section_visible(cx, self.id) {
            return; // 不可见即不采样 (spec: sampled only while visible)
        }
        // OS 真值查好作**参数**回灌 (D27: VM 零 IO); 脏门在 VM 内。
        let threads = process_thread_count();
        let dropped = dropped_frames();
        let sessions = app
            .read(cx)
            .service_layer
            .sessions_view()
            .map_or(0, |v| v.sessions.len());
        app.update(cx, |app, cx| {
            app.service_layer.sample_env(Some(cx), threads, dropped, sessions);
            // change retire-router-vml 4.2 (design D6): 状态拍 + actor
            // 计数拍同门回灌 (spec debug-console: "Values SHALL be sampled
            // only while the section is visible") —— 原每拍泵采样退役;
            // 脏门在 VM 内, 与环境拍同款。
            let states = app.service_layer.registry.snapshot();
            app.service_layer.sample_states(Some(cx), &states);
            let ac = app.service_layer.asset.counters();
            let lc = app.service_layer.lua.counters();
            let cc = app.service_layer.cpp.counters();
            let mc = app.service_layer.missive.counters();
            let wc = app.service_layer.workspace.counters();
            let sc = app.service_layer.sessions.counters();
            for (domain, fails, timeouts) in [
                ("asset", ac.failed_sends, ac.ask_timeouts),
                ("lua", lc.failed_sends, lc.ask_timeouts),
                ("cpp", cc.failed_sends, cc.ask_timeouts),
                ("missive", mc.failed_sends, mc.ask_timeouts),
                ("workspace", wc.failed_sends, wc.ask_timeouts),
                ("agent", sc.failed_sends, sc.ask_timeouts),
            ] {
                app.service_layer.sample_actor(Some(cx), domain, fails, timeouts);
            }
        });
        cx.notify(); // 本 section 重画 (值从 VM 快照读)
    }
}

impl Render for ThreadsPipelineSection {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // 值一律读 BusHealthVM 快照 —— 面板不持 transport/listener 句柄
        // (spec: Debug introspection also goes through a view-model)。
        let Some(app) = self.app.upgrade() else {
            return div().child("等待采样…").into_any_element();
        };
        let vm = app.read(cx).service_layer.bus_health_of(Some(cx));
        if !vm.env_sampled {
            // 首拍前口径不变 (factory 注: 开签后 ≤1s 出值)。
            return div().child("等待采样…").into_any_element();
        }
        let s = from_vm(vm);
        // test_text 观测口 (pane/tree 同款): texts() 只收录 test_text —
        // 无 test-support 构建下是空操作穿透。
        div().flex()
            .flex_col()
            .children(
                rows(&s)
                    .into_iter()
                    .map(|row| div().child(row.clone()).test_text(row)),
            )
            .into_any_element()
    }
}

#[cfg(test)]
#[path = "threads_pipeline_tests.rs"]
mod tests;
