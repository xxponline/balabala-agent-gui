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
use view_model_layer::{AssetVM, CppVM, LuaVM, MissiveVM, SessionsVM, SolutionVM};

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

/// solution 域壳。
pub struct SolutionModel {
    pub vm: SolutionVM,
}

/// asset 域壳。
pub struct AssetModel {
    pub vm: AssetVM,
}

/// lua 域壳。
pub struct LuaModel {
    pub vm: LuaVM,
}

/// cpp 域壳。
pub struct CppModel {
    pub vm: CppVM,
}

/// missive 域壳。
pub struct MissiveModel {
    pub vm: MissiveVM,
}

impl Default for SessionsModel {
    fn default() -> Self {
        Self {
            vm: SessionsVM::default(),
        }
    }
}
impl Default for SolutionModel {
    fn default() -> Self {
        Self {
            vm: SolutionVM::default(),
        }
    }
}
impl Default for AssetModel {
    fn default() -> Self {
        Self {
            vm: AssetVM::default(),
        }
    }
}
impl Default for LuaModel {
    fn default() -> Self {
        Self {
            vm: LuaVM::default(),
        }
    }
}
impl Default for CppModel {
    fn default() -> Self {
        Self {
            vm: CppVM::default(),
        }
    }
}
impl Default for MissiveModel {
    fn default() -> Self {
        Self {
            vm: MissiveVM::default(),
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

impl SolutionModel {
    pub fn apply(&mut self, items: &[Envelope]) -> Changed {
        if items.is_empty() {
            return Changed(false);
        }
        let mut notices = Vec::new();
        for env in items {
            self.vm.on_event(env, &mut notices);
        }
        Changed(true)
    }
}

impl AssetModel {
    pub fn apply(&mut self, items: &[Envelope]) -> Changed {
        if items.is_empty() {
            return Changed(false);
        }
        let mut notices = Vec::new();
        for env in items {
            self.vm.on_event(env, &mut notices);
        }
        Changed(true)
    }
}

impl LuaModel {
    pub fn apply(&mut self, items: &[Envelope]) -> Changed {
        if items.is_empty() {
            return Changed(false);
        }
        let mut notices = Vec::new();
        for env in items {
            self.vm.on_event(env, &mut notices);
        }
        Changed(true)
    }
}

impl CppModel {
    pub fn apply(&mut self, items: &[Envelope]) -> Changed {
        if items.is_empty() {
            return Changed(false);
        }
        let mut notices = Vec::new();
        for env in items {
            self.vm.on_event(env, &mut notices);
        }
        Changed(true)
    }
}

impl MissiveModel {
    pub fn apply(&mut self, items: &[Envelope]) -> Changed {
        if items.is_empty() {
            return Changed(false);
        }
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

    use view_model_layer::types::cpp::contract::{IndexSnapshot, KIND_CPP_INDEX_CHANGED};
    use view_model_layer::types::cpp::{ClangdSource, IndexPhase, IndexStatus};
    use gpui_kit::{AppContext, TestAppContext};
    use view_model_layer::types::{Address, Envelope, InstanceId, Payload, Route};

    /// 构造一个 cpp 索引快照入站件（route/address 仅占位 —— on_event 只读
    /// kind / corr / payload）。
    fn cpp_index_env() -> Envelope {
        Envelope::new(
            Route::Instance(InstanceId(1)),
            Address::instance(InstanceId(2)),
            KIND_CPP_INDEX_CHANGED,
            Payload::new(IndexSnapshot {
                status: IndexStatus {
                    roots: vec![],
                    file_count: 0,
                    elapsed_ms: None,
                    phase: IndexPhase::Idle,
                    error: None,
                    clangd_source: ClangdSource::Path,
                    resolution_hint: None,
                    configured_dir: None,
                },
                diagnostics: Vec::new().into(),
            }),
        )
    }

    /// spec 场景 "An unrelated domain flip does not wake a domain"：
    /// 泵给一个域落索引快照 → 只有该域的壳被唤醒，另一域的订阅链不动。
    /// 同时钉 D4a 的循环体形状：`apply` 返回 Changed 才 `notify`。
    #[gpui_kit::test]
    fn unrelated_domain_flip_does_not_wake_a_domain(cx: &mut TestAppContext) {
        let cpp = cx.new(|_| CppModel::default());
        let sessions = cx.new(|_| SessionsModel::default());
        let cpp_wakes = Rc::new(Cell::new(0u32));
        let sessions_wakes = Rc::new(Cell::new(0u32));
        let (a, b) = (cpp_wakes.clone(), sessions_wakes.clone());
        // Subscription 必须被持有 — 丢弃即退订。
        let _sub_cpp = cx.update(|cx| cx.observe(&cpp, move |_, _| a.set(a.get() + 1)));
        let _sub_sessions = cx.update(|cx| cx.observe(&sessions, move |_, _| b.set(b.get() + 1)));

        // D4a 循环体（生产接线 4.x 落位，此处先行钉形状）：
        // 只更新有件的域，翻转才 notify。
        let env = cpp_index_env();
        let changed = cx.update(|cx| {
            cpp.update(cx, |m, cx| {
                if m.apply(std::slice::from_ref(&env)).is_changed() {
                    cx.notify();
                }
            })
        });
        let _ = changed;
        cx.run_until_parked();

        assert_eq!(cpp_wakes.get(), 1, "cpp 壳应被本域翻转唤醒一次");
        assert_eq!(
            sessions_wakes.get(),
            0,
            "异域翻转不得唤醒 sessions 壳的订阅链"
        );

        // 幂等侧：空批次不翻转、不产生第二次唤醒。
        cx.update(|cx| {
            cpp.update(cx, |m, cx| {
                if m.apply(&[]).is_changed() {
                    cx.notify();
                }
            })
        });
        cx.run_until_parked();
        assert_eq!(cpp_wakes.get(), 1, "空批次不 notify（差集为空即不动作）");
    }
}
