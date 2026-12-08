//! 每域 Entity 薄壳（task 1.5, design D4a）。
//!
//! **状态暂留 root（task 1.5 裁示 B）**：本模块把壳类型与 `apply` /
//! `Changed` 机制先就位、用无头测试钉住 spec 场景
//! "An unrelated domain flip does not wake a domain"；域状态自
//! `ViewModelRoot` 迁进壳、以及 `ServiceLayer` 方法穿 `cx` 的改造，
//! **并入 4.x 测试搬迁期**（届时 service_layer 的 ~1800 行零 gpui 纯测试
//! 本来就要重写 —— 状态进 `Entity` 需要 `cx`，这些测试连 App 都没有）。
//! 生产接线（`poll_sessions` 按 `InboundBatch` 分域 `ent.update` + 翻转才
//! notify）随那次迁移落位；task 4.1 的验收文字
//! "`root.pump_once()` + stub 服务驱动 corr 配对" 也假定状态在 root，
//! 与本裁示一致。
//!
//! 接线前本模块不被生产代码引用（机制先行）。
#![allow(dead_code)]

use view_model_layer::types::Envelope;
use view_model_layer::SessionsVM;

/// `apply` 的返回位：状态是否翻转（design D4a —— 翻转才 `notify`）。
///
/// 粗粒度口径：**有件即翻转**。细粒度"同值不采样"的脏门按 D14 归
/// BusHealthVM（task 5.5（原 2.5）—— 它每拍都采样，是真正需要跨拍省唤醒的域）；
/// 镜像域重复落同一快照至多多 notify 一次，同轮 notify 去重免费
/// （追加实证 5）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Changed(pub bool);

impl Changed {
    pub fn is_changed(&self) -> bool {
        self.0
    }
}

/// sessions 域壳（D4a: `newtype 字段 pub` —— 纯 VM 由壳承载）。
pub struct SessionsModel {
    pub vm: SessionsVM,
}

// change workspace-kameo-migration: `WorkspaceModel`（实体壳循环体的
// workspace 半边）随域 actor 化退役 —— workspace 态住 `WorkspaceVM`
// actor, 唤醒由版本号两道门兑现（asset wake 同款），不再有实体订阅链。

// change asset-kameo-actor-pilot: asset 域壳退役 —— 状态住 worker 线程的
// VM actor（view-model-layer::AssetVM actor），GUI 侧入口 = AssetDomain handle。

// change clean-batch-actor-migration: lua 域壳退役 —— 状态住 worker
// 线程的 VM actor（lua-language-service::vm），GUI 侧入口 = LuaDomain handle。

// change clean-batch-actor-migration: cpp 域壳退役 —— 状态住 worker
// 线程的 VM actor（cpp-language-service::vm），GUI 侧入口 = CppDomain handle。

impl Default for SessionsModel {
    fn default() -> Self {
        Self {
            vm: SessionsVM::default(),
        }
    }
}

impl SessionsModel {
    /// 消费本域入站件（D4a 循环体的形状）；翻转才由调用方 `notify`。
    pub fn apply(&mut self, items: &[Envelope]) -> Changed {
        if items.is_empty() {
            return Changed(false);
        }
        // notices 暂落本地：状态在 root 期间回灌 `root.notices` 的接线随
        // 4.x 状态迁壳一并做 —— 现仅机制就位（裁示 B）。
        let mut notices = Vec::new();
        for env in items {
            self.vm.on_event(env, &mut notices);
        }
        Changed(true)
    }
}



#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;
    use std::rc::Rc;

    use gpui_kit::{AppContext, TestAppContext};
    use view_model_layer::types::{Address, Envelope, InstanceId, Payload, Route};

    /// spec 场景 "An unrelated domain flip does not wake a domain"：
    /// 一个域翻转 → 只有该域的订阅链被唤醒，另一域不动。
    /// change workspace-kameo-migration 改代：workspace 态住 actor（实体壳
    /// 退役），其"唤醒"= 版本号翻转（wake 第一道门），与 sessions 实体的
    /// 订阅链结构上隔离 —— 两侧各自钉一遍。
    #[gpui_kit::test]
    fn unrelated_domain_flip_does_not_wake_a_domain(cx: &mut TestAppContext) {
        let sessions = cx.new(|_| SessionsModel::default());
        let sessions_wakes = Rc::new(Cell::new(0u32));
        let b = sessions_wakes.clone();
        // Subscription 必须被持有 — 丢弃即退订。
        let _sub_sessions = cx.update(|cx| cx.observe(&sessions, move |_, _| b.set(b.get() + 1)));

        // workspace 半边 = actor: 命令落态 → 版本翻转 (无实体订阅链可醒)
        let ws = view_model_layer::WorkspaceDomain::spawn(None, None);
        let v0 = ws.version();
        assert!(ws.set_workspace_for_test(Some(
            view_model_layer::Workspace::new(std::path::PathBuf::from("/ws"))
        )));
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        while ws.version() == v0 {
            assert!(
                std::time::Instant::now() < deadline,
                "workspace 版本未翻转"
            );
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        assert_eq!(
            sessions_wakes.get(),
            0,
            "workspace 域翻转不得唤醒 sessions 壳的订阅链"
        );

        // sessions 半边 = 实体: 落件翻转 → 唤醒一次, workspace 版本不再动
        let v1 = ws.version();
        let env = sessions_tree_env();
        cx.update(|cx| {
            sessions.update(cx, |m, cx| {
                if m.apply(std::slice::from_ref(&env)).is_changed() {
                    cx.notify();
                }
            })
        });
        cx.run_until_parked();
        assert_eq!(sessions_wakes.get(), 1, "sessions 壳应被本域翻转唤醒一次");
        assert_eq!(ws.version(), v1, "sessions 翻转不得动 workspace 版本");

        // 幂等侧：空批次不翻转、不产生第二次唤醒。
        cx.update(|cx| {
            sessions.update(cx, |m, cx| {
                if m.apply(&[]).is_changed() {
                    cx.notify();
                }
            })
        });
        cx.run_until_parked();
        assert_eq!(sessions_wakes.get(), 1, "空批次不 notify（差集为空即不动作）");
    }

    /// sessions 域入站件（sessions_changed 快照; route/address 占位 ——
    /// on_event 只读 kind/payload）。
    fn sessions_tree_env() -> Envelope {
        use view_model_layer::types::agent::contract::{
            KIND_SESSIONS_CHANGED, SessionId, SessionInfo, SessionStatus, SessionsChanged,
            SessionView,
        };
        Envelope::new(
            Route::Instance(InstanceId(1)),
            Address::instance(InstanceId(2)),
            KIND_SESSIONS_CHANGED,
            Payload::new(SessionsChanged(SessionView {
                sessions: std::sync::Arc::from(vec![SessionInfo {
                    id: SessionId(1),
                    name: "pi-1".into(),
                    project_root: std::path::PathBuf::from("/ws"),
                    status: SessionStatus::Running,
                }]),
                active: None,
            })),
        )
    }
}
