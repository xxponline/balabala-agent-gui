//! Skeleton：类型化端口注册 + 双向对账 + 两段式装配（declare → validate →
//! wire → seal）。
//!
//! 装配协议（设计 §3）：
//! - **declare**：每个参与者（子系统 / 宿主）经 [`InitCtx`] 只登记
//!   `require` / `provide` / `provide_with`，不解析、不构造实例；
//! - **validate / audit**：双向对账 —— 缺提供 / 重复提供 / 类型不匹配 /
//!   依赖环 → 阻断启动并点名（子系统、端口）；提供无人需求 → 告警点名但不
//!   阻断。对账在构造任何服务实例之前完成；
//! - **wire**：按 `require`→`provide` 依赖图算拓扑序，逐个执行
//!   `provide_with` 闭包构造端口（闭包参数 [`Ports`] 只能取自己 `require`
//!   过的键），产出一份只读封表 [`SealedSkeleton`]；
//! - **seal 后**：运行期只读 [`SealedSkeleton::get`]，无懒解析、禁止再登记。
//!
//! 端口键（[`PortKey`]）集中定义在 `core::contract` 各域模块。

pub mod init;
pub mod key;
pub mod panel;

pub use init::{InitCtx, InitError, Ports, Subsystem};
pub use key::{GapReason, PortDescriptor, PortGap, PortKey};
pub use panel::{PanelDecl, PanelFactory, PanelRegistry};

use std::any::{Any, TypeId};
use std::collections::{BTreeMap, BinaryHeap, HashMap};
use std::sync::{Arc, Mutex};

use crate::tokio::runtime::Handle;

type ErasedPort = Arc<dyn Any + Send + Sync>;
type ProviderFn = Box<dyn FnOnce(&Ports<'_>) -> Result<ErasedPort, InitError> + Send + 'static>;

enum ProviderBuilder {
    Ready(ErasedPort),
    With(ProviderFn),
}

pub(crate) struct DeclaredRequire {
    subsystem: &'static str,
    key_id: &'static str,
    erased_type: TypeId,
    type_name: &'static str,
}

struct DeclaredProvide {
    subsystem: &'static str,
    key_id: &'static str,
    erased_type: TypeId,
    type_name: &'static str,
    builder: Option<ProviderBuilder>,
}

pub(crate) struct ResolvedSlot {
    erased_type: TypeId,
    type_name: &'static str,
    value: ErasedPort,
}

struct SkeletonState {
    requires: Vec<DeclaredRequire>,
    provides: Vec<DeclaredProvide>,
    panels: Vec<panel::DeclaredPanel>,
}

/// 装配期登记表（declare 段可登记；wire 消费自身产出封表）。
pub struct Skeleton {
    runtime: Handle,
    inner: Mutex<SkeletonState>,
}

impl Skeleton {
    /// 新建装配表；`runtime` = 共享 bin 运行时句柄（`InitCtx::runtime()`）。
    pub fn new(runtime: Handle) -> Self {
        Self {
            runtime,
            inner: Mutex::new(SkeletonState {
                requires: Vec::new(),
                provides: Vec::new(),
                panels: Vec::new(),
            }),
        }
    }

    /// 共享运行时句柄（克隆）。
    pub fn runtime(&self) -> Handle {
        self.runtime.clone()
    }

    /// 打开某子系统的 declare 上下文（阶段 1；只登记不解析）。
    pub fn declare(&self, subsystem: &'static str) -> InitCtx<'_> {
        InitCtx {
            skeleton: self,
            subsystem,
        }
    }

    /// 便利入口：按参与者的 `id()` 打开上下文并调用其 `declare`。
    pub fn declare_subsystem(&self, subsystem: &dyn Subsystem) -> Result<(), InitError> {
        let ctx = self.declare(subsystem.id());
        subsystem.declare(&ctx)
    }

    pub(crate) fn record_require<T: ?Sized + Send + Sync + 'static>(
        &self,
        subsystem: &'static str,
        key: PortKey<T>,
    ) {
        let mut state = self.inner.lock().expect("skeleton poisoned");
        state.requires.push(DeclaredRequire {
            subsystem,
            key_id: key.id(),
            erased_type: key.erased_type(),
            type_name: key.type_name(),
        });
    }

    pub(crate) fn record_provide_ready<T: ?Sized + Send + Sync + 'static>(
        &self,
        subsystem: &'static str,
        key: PortKey<T>,
        port: Arc<T>,
    ) {
        let mut state = self.inner.lock().expect("skeleton poisoned");
        state.provides.push(DeclaredProvide {
            subsystem,
            key_id: key.id(),
            erased_type: key.erased_type(),
            type_name: key.type_name(),
            builder: Some(ProviderBuilder::Ready(key::erase(port))),
        });
    }

    pub(crate) fn record_provide_with<T, F>(&self, subsystem: &'static str, key: PortKey<T>, f: F)
    where
        T: ?Sized + Send + Sync + 'static,
        F: FnOnce(&Ports<'_>) -> Result<Arc<T>, InitError> + Send + 'static,
    {
        let mut state = self.inner.lock().expect("skeleton poisoned");
        let builder: ProviderFn = Box::new(move |ports| {
            let port = f(ports)?;
            Ok(key::erase(port))
        });
        state.provides.push(DeclaredProvide {
            subsystem,
            key_id: key.id(),
            erased_type: key.erased_type(),
            type_name: key.type_name(),
            builder: Some(ProviderBuilder::With(builder)),
        });
    }

    pub(crate) fn record_declare_panel<F>(
        &self,
        subsystem: &'static str,
        decl: PanelDecl,
        builder: impl FnOnce(&Ports<'_>) -> Result<Arc<F>, InitError> + Send + 'static,
    ) where
        F: ?Sized + panel::PanelFactory,
    {
        let mut state = self.inner.lock().expect("skeleton poisoned");
        state
            .panels
            .push(panel::DeclaredPanel::new(subsystem, decl, builder));
    }

    /// 对账全量产出（阻断项 + 未用提供告警项 + 面板声明对账项）。
    pub fn audit(&self) -> Vec<PortGap> {
        let state = self.inner.lock().expect("skeleton poisoned");
        audit_state(&state)
    }

    /// 校验面板 key 的 kind 已注册（装配期校验口）。
    pub fn validate_panel_key(&self, key: &crate::vocab::PanelKey) -> Result<(), PortGap> {
        let state = self.inner.lock().expect("skeleton poisoned");
        if state.panels.iter().any(|p| p.decl.kind == key.kind) {
            Ok(())
        } else {
            Err(PortGap {
                subsystem: "<panels>",
                key_id: panel::panel_key_id(key.kind),
                reason: GapReason::UnknownPanelKind(panel::panel_kind_name(key.kind)),
            })
        }
    }

    /// 对账：有阻断项（缺提供 / 重复提供 / 类型不匹配 / 依赖环）→
    /// `Err(Vec<PortGap>)`；仅有未用提供告警 → `Ok(())`（告警见 [`audit`]）。
    ///
    /// [`audit`]: Skeleton::audit
    pub fn validate(&self) -> Result<(), Vec<PortGap>> {
        let blocking: Vec<PortGap> = self
            .audit()
            .into_iter()
            .filter(PortGap::is_blocking)
            .collect();
        if blocking.is_empty() {
            Ok(())
        } else {
            Err(blocking)
        }
    }

    /// 对账通过后按拓扑序执行 `provide_with` 闭包构造端口，并封表产出只读
    /// [`SealedSkeleton`]。
    ///
    /// 对账有阻断项 → `Err(Vec<PortGap>)`（此时**未构造任何实例**）；
    /// provider 闭包失败 → `Err(vec![ProviderFailed])` 并中止后续构造。
    pub fn wire(self) -> Result<Arc<SealedSkeleton>, Vec<PortGap>> {
        let state = self.inner.into_inner().unwrap_or_else(|p| p.into_inner());
        let gaps = audit_state(&state);
        for gap in gaps.iter().filter(|g| !g.is_blocking()) {
            crate::log::warn!("[skeleton] {gap}");
        }
        let blocking: Vec<PortGap> = gaps.into_iter().filter(PortGap::is_blocking).collect();
        if !blocking.is_empty() {
            return Err(blocking);
        }

        // 提供方按 key_id 唯一（重复已在 audit 阻断）。
        let mut state = state;
        if state.provides.iter().any(|p| p.builder.is_none()) {
            return Err(vec![PortGap {
                subsystem: "skeleton",
                key_id: "<already-wired>",
                reason: GapReason::ProviderFailed("Skeleton 不可重复 wire".to_string()),
            }]);
        }
        let provider_index: HashMap<&'static str, usize> = state
            .provides
            .iter()
            .enumerate()
            .map(|(i, p)| (p.key_id, i))
            .collect();

        // 依赖：provide(key) 所在子系统 require 的键（由其它 provide 提供）。
        let n = state.provides.len();
        let mut deps_of: Vec<Vec<usize>> = vec![Vec::new(); n];
        for (i, p) in state.provides.iter().enumerate() {
            let mut seen = Vec::new();
            for r in state.requires.iter().filter(|r| r.subsystem == p.subsystem) {
                if let Some(&j) = provider_index.get(r.key_id) {
                    if !seen.contains(&j) {
                        seen.push(j);
                        deps_of[i].push(j);
                    }
                }
            }
        }

        // Kahn 拓扑序（被依赖方先构造；同层按声明下标稳定排序）。
        let mut indegree: Vec<usize> = deps_of.iter().map(Vec::len).collect();
        let mut dependents: Vec<Vec<usize>> = vec![Vec::new(); n];
        for (i, deps) in deps_of.iter().enumerate() {
            for &j in deps {
                dependents[j].push(i);
            }
        }
        let mut ready: BinaryHeap<std::cmp::Reverse<usize>> = BinaryHeap::new();
        for (i, &deg) in indegree.iter().enumerate() {
            if deg == 0 {
                ready.push(std::cmp::Reverse(i));
            }
        }
        let mut order = Vec::with_capacity(n);
        while let Some(std::cmp::Reverse(i)) = ready.pop() {
            order.push(i);
            for &d in &dependents[i] {
                indegree[d] -= 1;
                if indegree[d] == 0 {
                    ready.push(std::cmp::Reverse(d));
                }
            }
        }
        if order.len() != n {
            // 理论上 audit 已拦下环；兜底仍点名依赖环。
            let keys: Vec<&'static str> = state
                .provides
                .iter()
                .filter(|p| p.builder.is_some())
                .map(|p| p.key_id)
                .collect();
            let first = keys.first().copied().unwrap_or("<unknown>");
            let sub = state
                .provides
                .iter()
                .find(|p| p.key_id == first)
                .map(|p| p.subsystem)
                .unwrap_or("skeleton");
            return Err(vec![PortGap {
                subsystem: sub,
                key_id: first,
                reason: GapReason::DependencyCycle { keys },
            }]);
        }

        let mut resolved: HashMap<&'static str, ResolvedSlot> = HashMap::new();
        for idx in order {
            let provider = &mut state.provides[idx];
            let subsystem = provider.subsystem;
            let key_id = provider.key_id;
            let erased_type = provider.erased_type;
            let type_name = provider.type_name;
            let builder = provider
                .builder
                .take()
                .expect("provider builder 已取出（重复 wire?）");
            match builder {
                ProviderBuilder::Ready(value) => {
                    resolved.insert(
                        key_id,
                        ResolvedSlot {
                            erased_type,
                            type_name,
                            value,
                        },
                    );
                }
                ProviderBuilder::With(f) => {
                    let out = {
                        let ports = Ports {
                            subsystem,
                            requires: &state.requires,
                            resolved: &resolved,
                        };
                        f(&ports)
                    };
                    match out {
                        Ok(value) => {
                            resolved.insert(
                                key_id,
                                ResolvedSlot {
                                    erased_type,
                                    type_name,
                                    value,
                                },
                            );
                        }
                        Err(e) => {
                            return Err(vec![PortGap {
                                subsystem,
                                key_id,
                                reason: GapReason::ProviderFailed(e.to_string()),
                            }]);
                        }
                    }
                }
            }
        }

        let mut registered = Vec::with_capacity(state.panels.len());
        for mut p in state.panels {
            let builder = p
                .builder
                .take()
                .expect("panel builder 已取出（重复 wire?）");
            let subsystem = p.subsystem;
            let kind_id = panel::panel_key_id(p.decl.kind);
            let out = {
                let ports = Ports {
                    subsystem,
                    requires: &state.requires,
                    resolved: &resolved,
                };
                builder(&ports)
            };
            match out {
                Ok(factory) => registered.push(panel::RegisteredPanel {
                    subsystem,
                    decl: p.decl,
                    factory,
                }),
                Err(e) => {
                    return Err(vec![PortGap {
                        subsystem,
                        key_id: kind_id,
                        reason: GapReason::ProviderFailed(e.to_string()),
                    }]);
                }
            }
        }
        let panels = PanelRegistry::new(registered);
        Ok(Arc::new(SealedSkeleton {
            slots: resolved,
            panels,
        }))
    }
}

/// 封表后的只读端口表：运行期只 `get`，无 lazy 解析、无再登记。
pub struct SealedSkeleton {
    slots: HashMap<&'static str, ResolvedSlot>,
    panels: PanelRegistry,
}

impl SealedSkeleton {
    /// 取封存端口（本文件由宿主在装配收尾期调用并存 `Arc<dyn _>` 字段）。
    ///
    /// 缺失或类型不匹配 → panic（装配期错误，带点名文案）。
    pub fn get<T: ?Sized + Send + Sync + 'static>(&self, key: PortKey<T>) -> Arc<T> {
        self.try_get(key)
            .unwrap_or_else(|e| panic!("SealedSkeleton::get 失败: {e}"))
    }

    /// 回错版取口（单测/诊断用）。
    pub fn try_get<T: ?Sized + Send + Sync + 'static>(
        &self,
        key: PortKey<T>,
    ) -> Result<Arc<T>, InitError> {
        let Some(slot) = self.slots.get(key.id()) else {
            return Err(InitError::new(format!("端口 `{}` 未提供/未封存", key.id())));
        };
        if slot.erased_type != key.erased_type() {
            return Err(InitError::new(key::type_mismatch_message(
                key.id(),
                key.type_name(),
                slot.type_name,
            )));
        }
        key::downcast_erased::<T>(&*slot.value).ok_or_else(|| {
            InitError::new(key::type_mismatch_message(
                key.id(),
                key.type_name(),
                slot.type_name,
            ))
        })
    }

    /// 是否封存了某键（不校验类型）。
    pub fn contains<T: ?Sized + Send + Sync + 'static>(&self, key: PortKey<T>) -> bool {
        self.slots.contains_key(key.id())
    }

    /// 只读面板注册表（按 kind 查工厂 / claims 查询 / key 校验）。
    pub fn panels(&self) -> &PanelRegistry {
        &self.panels
    }
}

fn audit_state(state: &SkeletonState) -> Vec<PortGap> {
    let mut gaps = Vec::new();

    let mut req_keys: Vec<&'static str> = Vec::new();
    for r in &state.requires {
        if !req_keys.contains(&r.key_id) {
            req_keys.push(r.key_id);
        }
    }
    let mut provide_keys: Vec<&'static str> = Vec::new();
    for p in &state.provides {
        if !provide_keys.contains(&p.key_id) {
            provide_keys.push(p.key_id);
        }
    }

    // 1) require 侧同 id 类型不一致（同名 id 不同类型互不串）。
    for key_id in &req_keys {
        let reqs: Vec<&DeclaredRequire> = state
            .requires
            .iter()
            .filter(|r| r.key_id == *key_id)
            .collect();
        let first = reqs[0];
        for r in reqs.iter().skip(1) {
            if r.erased_type != first.erased_type {
                gaps.push(PortGap {
                    subsystem: r.subsystem,
                    key_id,
                    reason: GapReason::TypeMismatch {
                        expected: first.type_name,
                        actual: r.type_name,
                    },
                });
            }
        }
    }

    // 2) 重复提供。
    for key_id in &provide_keys {
        let provs: Vec<&DeclaredProvide> = state
            .provides
            .iter()
            .filter(|p| p.key_id == *key_id)
            .collect();
        if provs.len() > 1 {
            gaps.push(PortGap {
                subsystem: provs[0].subsystem,
                key_id,
                reason: GapReason::DuplicateProvider {
                    providers: provs.iter().map(|p| p.subsystem).collect(),
                },
            });
        }
    }

    // 3) 缺提供 / provide-require 类型不匹配。
    let mut missing_reported: Vec<(&'static str, &'static str)> = Vec::new();
    for r in &state.requires {
        let provs: Vec<&DeclaredProvide> = state
            .provides
            .iter()
            .filter(|p| p.key_id == r.key_id)
            .collect();
        if provs.is_empty() {
            if !missing_reported.contains(&(r.subsystem, r.key_id)) {
                missing_reported.push((r.subsystem, r.key_id));
                gaps.push(PortGap {
                    subsystem: r.subsystem,
                    key_id: r.key_id,
                    reason: GapReason::MissingProvider,
                });
            }
        } else {
            for p in provs {
                if p.erased_type != r.erased_type {
                    gaps.push(PortGap {
                        subsystem: r.subsystem,
                        key_id: r.key_id,
                        reason: GapReason::TypeMismatch {
                            expected: r.type_name,
                            actual: p.type_name,
                        },
                    });
                }
            }
        }
    }

    // 4) 依赖环（require -> provide 图）。
    let mut deps_map: BTreeMap<&'static str, Vec<&'static str>> = BTreeMap::new();
    for p in &state.provides {
        let deps = deps_map.entry(p.key_id).or_default();
        for r in state.requires.iter().filter(|r| r.subsystem == p.subsystem) {
            if state.provides.iter().any(|q| q.key_id == r.key_id) && !deps.contains(&r.key_id) {
                deps.push(r.key_id);
            }
        }
    }
    if let Some(cycle) = find_cycle(&deps_map) {
        let first = cycle[0];
        let subsystem = state
            .provides
            .iter()
            .find(|p| p.key_id == first)
            .map(|p| p.subsystem)
            .unwrap_or("skeleton");
        gaps.push(PortGap {
            subsystem,
            key_id: first,
            reason: GapReason::DependencyCycle { keys: cycle },
        });
    }

    // 5) 提供无人需求（告警不阻断）。
    for key_id in &provide_keys {
        if !state.requires.iter().any(|r| r.key_id == *key_id) {
            let p = state
                .provides
                .iter()
                .find(|p| p.key_id == *key_id)
                .expect("provide key exists");
            gaps.push(PortGap {
                subsystem: p.subsystem,
                key_id,
                reason: GapReason::UnusedProvider,
            });
        }
    }

    // 6) 面板声明对账：kind 唯一 + claims 无重叠。
    let mut panel_kinds: Vec<&'static str> = Vec::new();
    for p in &state.panels {
        let k = panel::panel_kind_name(p.decl.kind);
        if !panel_kinds.contains(&k) {
            panel_kinds.push(k);
        }
    }
    for p in &state.panels {
        let k = panel::panel_kind_name(p.decl.kind);
        let provs: Vec<&panel::DeclaredPanel> = state
            .panels
            .iter()
            .filter(|q| panel::panel_kind_name(q.decl.kind) == k)
            .collect();
        if provs.len() > 1 {
            gaps.push(PortGap {
                subsystem: provs[0].subsystem,
                key_id: panel::panel_key_id(provs[0].decl.kind),
                reason: GapReason::DuplicatePanelKind {
                    providers: provs.iter().map(|q| q.subsystem).collect(),
                },
            });
        }
    }
    let probes = panel::claim_probe_objects();
    for (i, a) in state.panels.iter().enumerate() {
        for b in state.panels.iter().skip(i + 1) {
            if a.decl.kind == b.decl.kind {
                continue;
            }
            let overlap = probes
                .iter()
                .find(|o| (a.decl.claims)(o) && (b.decl.claims)(o));
            if overlap.is_some() {
                gaps.push(PortGap {
                    subsystem: a.subsystem,
                    key_id: panel::panel_key_id(a.decl.kind),
                    reason: GapReason::OverlappingPanelClaims {
                        kinds: vec![
                            panel::panel_kind_name(a.decl.kind),
                            panel::panel_kind_name(b.decl.kind),
                        ],
                    },
                });
            }
        }
    }

    let _ = panel_kinds;
    gaps
}

fn find_cycle(deps: &BTreeMap<&'static str, Vec<&'static str>>) -> Option<Vec<&'static str>> {
    fn visit<'a>(
        k: &'static str,
        deps: &'a BTreeMap<&'static str, Vec<&'static str>>,
        color: &mut HashMap<&'static str, u8>,
        stack: &mut Vec<&'static str>,
    ) -> Option<Vec<&'static str>> {
        color.insert(k, 1);
        stack.push(k);
        if let Some(nexts) = deps.get(k) {
            for &n in nexts {
                match color.get(n).copied().unwrap_or(0) {
                    1 => {
                        if let Some(pos) = stack.iter().position(|&x| x == n) {
                            return Some(stack[pos..].to_vec());
                        }
                    }
                    0 => {
                        if let Some(cycle) = visit(n, deps, color, stack) {
                            return Some(cycle);
                        }
                    }
                    _ => {}
                }
            }
        }
        stack.pop();
        color.insert(k, 2);
        None
    }

    let mut color: HashMap<&'static str, u8> = HashMap::new();
    let mut stack = Vec::new();
    for &k in deps.keys() {
        if color.get(k).copied().unwrap_or(0) == 0 {
            if let Some(cycle) = visit(k, deps, &mut color, &mut stack) {
                return Some(cycle);
            }
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::{Mutex as StdMutex, OnceLock};

    fn rt() -> Handle {
        static RT: OnceLock<crate::tokio::runtime::Runtime> = OnceLock::new();
        RT.get_or_init(|| {
            crate::tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .expect("test runtime")
        })
        .handle()
        .clone()
    }

    trait Api: Send + Sync + 'static {
        fn n(&self) -> u32;
    }
    trait Other: Send + Sync + 'static {}
    struct Val(u32);
    impl Api for Val {
        fn n(&self) -> u32 {
            self.0
        }
    }
    struct OtherVal;
    impl Other for OtherVal {}

    const K_A: PortKey<dyn Api> = PortKey::new("api.a");
    const K_B: PortKey<dyn Api> = PortKey::new("api.b");
    const K_C: PortKey<dyn Api> = PortKey::new("api.c");
    const K_OTHER: PortKey<dyn Other> = PortKey::new("other");

    struct Sub {
        id: &'static str,
        f: Box<dyn Fn(&InitCtx<'_>) -> Result<(), InitError> + Send + Sync>,
    }
    impl Sub {
        fn new(
            id: &'static str,
            f: impl Fn(&InitCtx<'_>) -> Result<(), InitError> + Send + Sync + 'static,
        ) -> Self {
            Self { id, f: Box::new(f) }
        }
    }
    impl Subsystem for Sub {
        fn id(&self) -> &'static str {
            self.id
        }
        fn declare(&self, ctx: &InitCtx<'_>) -> Result<(), InitError> {
            (self.f)(ctx)
        }
    }

    fn wire_err(sk: Skeleton) -> Vec<PortGap> {
        match sk.wire() {
            Ok(_) => panic!("wire 应失败"),
            Err(gaps) => gaps,
        }
    }

    #[test]
    fn missing_provider_fails_naming_subsystem_and_key() {
        let sk = Skeleton::new(rt());
        let consumer = Sub::new("workspace", |ctx| {
            ctx.require(K_B);
            Ok(())
        });
        sk.declare_subsystem(&consumer).unwrap();
        assert!(sk.validate().is_err());
        let gaps = wire_err(sk);
        assert!(gaps.iter().any(|g| g.subsystem == "workspace"
            && g.key_id == "api.b"
            && g.reason == GapReason::MissingProvider));
        let text = gaps
            .iter()
            .map(ToString::to_string)
            .collect::<Vec<_>>()
            .join("\n");
        assert!(
            text.contains("workspace") && text.contains("api.b"),
            "{text}"
        );
    }

    #[test]
    fn duplicate_provider_is_rejected_naming_port_and_providers() {
        let sk = Skeleton::new(rt());
        let p1 = Sub::new("prov-a", |ctx| {
            ctx.provide(K_A, Arc::new(Val(1)));
            Ok(())
        });
        let p2 = Sub::new("prov-b", |ctx| {
            ctx.provide(K_A, Arc::new(Val(2)));
            Ok(())
        });
        sk.declare_subsystem(&p1).unwrap();
        sk.declare_subsystem(&p2).unwrap();
        let gaps = wire_err(sk);
        let dup = gaps
            .iter()
            .find(|g| matches!(g.reason, GapReason::DuplicateProvider { .. }))
            .expect("duplicate gap");
        assert_eq!(dup.key_id, "api.a");
        match &dup.reason {
            GapReason::DuplicateProvider { providers } => {
                assert!(providers.contains(&"prov-a") && providers.contains(&"prov-b"));
            }
            _ => unreachable!(),
        }
        let text = dup.to_string();
        assert!(
            text.contains("api.a") && text.contains("prov-a") && text.contains("prov-b"),
            "{text}"
        );
    }

    #[test]
    fn dependency_cycle_is_rejected_naming_keys_and_nothing_built() {
        let built = Arc::new(AtomicUsize::new(0));
        let sk = Skeleton::new(rt());
        let a = {
            let built = built.clone();
            Sub::new("sub-a", move |ctx| {
                ctx.require(K_B);
                let built = built.clone();
                ctx.provide_with(K_A, move |_ports| {
                    built.fetch_add(1, Ordering::SeqCst);
                    Ok(Arc::new(Val(1)) as Arc<dyn Api>)
                });
                Ok(())
            })
        };
        let b = {
            let built = built.clone();
            Sub::new("sub-b", move |ctx| {
                ctx.require(K_A);
                let built = built.clone();
                ctx.provide_with(K_B, move |_ports| {
                    built.fetch_add(1, Ordering::SeqCst);
                    Ok(Arc::new(Val(2)) as Arc<dyn Api>)
                });
                Ok(())
            })
        };
        sk.declare_subsystem(&a).unwrap();
        sk.declare_subsystem(&b).unwrap();
        let gaps = wire_err(sk);
        let cyc = gaps
            .iter()
            .find(|g| matches!(g.reason, GapReason::DependencyCycle { .. }))
            .expect("cycle gap");
        match &cyc.reason {
            GapReason::DependencyCycle { keys } => {
                assert!(
                    keys.contains(&"api.a") && keys.contains(&"api.b"),
                    "{keys:?}"
                );
            }
            _ => unreachable!(),
        }
        assert_eq!(built.load(Ordering::SeqCst), 0, "环应在构造任何实例前被拒");
    }

    #[test]
    fn unused_provider_warns_but_wire_succeeds() {
        let sk = Skeleton::new(rt());
        let p = Sub::new("prov", |ctx| {
            ctx.provide(K_A, Arc::new(Val(5)));
            Ok(())
        });
        sk.declare_subsystem(&p).unwrap();
        let audit = sk.audit();
        assert!(
            audit
                .iter()
                .any(|g| g.key_id == "api.a" && g.reason == GapReason::UnusedProvider)
        );
        assert!(sk.validate().is_ok(), "未用提供只是告警，不阻断");
        let sealed = sk.wire().expect("wire 应成功");
        assert_eq!(sealed.get(K_A).n(), 5);
    }

    #[test]
    fn providers_are_wired_in_topological_order() {
        let log: Arc<StdMutex<Vec<&'static str>>> = Arc::new(StdMutex::new(Vec::new()));
        let sk = Skeleton::new(rt());
        // A 依赖 B，但 A 先声明 —— 拓扑序仍须 B 先构造。
        let a = {
            let log = log.clone();
            Sub::new("sub-a", move |ctx| {
                ctx.require(K_B);
                let log = log.clone();
                ctx.provide_with(K_A, move |ports| {
                    log.lock().unwrap().push("A");
                    let b = ports.get(K_B)?;
                    Ok(Arc::new(Val(b.n() + 1)) as Arc<dyn Api>)
                });
                Ok(())
            })
        };
        let b = {
            let log = log.clone();
            Sub::new("sub-b", move |ctx| {
                let log = log.clone();
                ctx.provide_with(K_B, move |_ports| {
                    log.lock().unwrap().push("B");
                    Ok(Arc::new(Val(2)) as Arc<dyn Api>)
                });
                Ok(())
            })
        };
        sk.declare_subsystem(&a).unwrap();
        sk.declare_subsystem(&b).unwrap();
        assert!(sk.validate().is_ok());
        let sealed = sk.wire().expect("wire");
        assert_eq!(*log.lock().unwrap(), vec!["B", "A"]);
        assert_eq!(sealed.get(K_A).n(), 3);
        assert_eq!(sealed.get(K_B).n(), 2);
    }

    #[test]
    fn provider_failure_propagates_init_error_and_stops() {
        let down_built = Arc::new(AtomicUsize::new(0));
        let sk = Skeleton::new(rt());
        let bad = Sub::new("bad", |ctx| {
            ctx.provide_with(K_A, |_ports| {
                Err(InitError::new("spawn service 失败: boom"))
            });
            Ok(())
        });
        let down = {
            let down_built = down_built.clone();
            Sub::new("down", move |ctx| {
                ctx.require(K_A);
                let down_built = down_built.clone();
                ctx.provide_with(K_B, move |ports| {
                    down_built.fetch_add(1, Ordering::SeqCst);
                    let a = ports.get(K_A)?;
                    Ok(Arc::new(Val(a.n())) as Arc<dyn Api>)
                });
                Ok(())
            })
        };
        sk.declare_subsystem(&bad).unwrap();
        sk.declare_subsystem(&down).unwrap();
        let gaps = wire_err(sk);
        assert_eq!(gaps.len(), 1);
        assert_eq!(gaps[0].subsystem, "bad");
        assert_eq!(gaps[0].key_id, "api.a");
        match &gaps[0].reason {
            GapReason::ProviderFailed(msg) => assert!(msg.contains("boom"), "{msg}"),
            other => panic!("unexpected reason {other:?}"),
        }
        assert_eq!(
            down_built.load(Ordering::SeqCst),
            0,
            "失败后不应继续构造下游"
        );
    }

    #[test]
    fn ports_get_rejects_non_required_key() {
        let sk = Skeleton::new(rt());
        let c = Sub::new("c-prov", |ctx| {
            ctx.provide(K_C, Arc::new(Val(3)));
            Ok(())
        });
        let sneaky = Sub::new("sneaky", |ctx| {
            // 不 require K_C，却在闭包里直接 get。
            ctx.provide_with(K_A, |ports| {
                let c = ports.get(K_C)?;
                Ok(Arc::new(Val(c.n())) as Arc<dyn Api>)
            });
            Ok(())
        });
        sk.declare_subsystem(&c).unwrap();
        sk.declare_subsystem(&sneaky).unwrap();
        let gaps = wire_err(sk);
        let failed = gaps
            .iter()
            .find(|g| g.subsystem == "sneaky" && g.key_id == "api.a")
            .expect("provider failed gap");
        match &failed.reason {
            GapReason::ProviderFailed(msg) => {
                assert!(msg.contains("未 require") && msg.contains("api.c"), "{msg}");
            }
            other => panic!("unexpected {other:?}"),
        }
    }

    #[test]
    fn provide_require_type_mismatch_and_sealed_get_type_mismatch() {
        // 1) require 与 provide 同 id 不同类型。
        let sk = Skeleton::new(rt());
        let p = Sub::new("prov", |ctx| {
            ctx.provide(K_OTHER, Arc::new(OtherVal));
            Ok(())
        });
        let c = Sub::new("cons", |ctx| {
            ctx.require(PortKey::<dyn Api>::new("other"));
            Ok(())
        });
        sk.declare_subsystem(&p).unwrap();
        sk.declare_subsystem(&c).unwrap();
        let gaps = wire_err(sk);
        let mismatch = gaps
            .iter()
            .find(|g| matches!(g.reason, GapReason::TypeMismatch { .. }))
            .expect("type mismatch gap");
        assert_eq!(mismatch.subsystem, "cons");
        let text = mismatch.to_string();
        assert!(
            text.contains("other") && text.contains("类型不匹配"),
            "{text}"
        );

        // 2) 封表后按错误类型取口：回错 + get panic 文案点名。
        let sk = Skeleton::new(rt());
        let p = Sub::new("prov", |ctx| {
            ctx.provide(K_OTHER, Arc::new(OtherVal));
            Ok(())
        });
        sk.declare_subsystem(&p).unwrap();
        let sealed = sk.wire().expect("unused 告警不阻断");
        let wrong = PortKey::<dyn Api>::new("other");
        let err = match sealed.try_get(wrong) {
            Ok(_) => panic!("应按错误类型失败"),
            Err(e) => e,
        };
        assert!(err.to_string().contains("类型不匹配"), "{err}");
        let missing = match sealed.try_get(K_A) {
            Ok(_) => panic!("应按缺失失败"),
            Err(e) => e,
        };
        assert!(missing.to_string().contains("未提供"), "{missing}");
        let panicked = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let _ = sealed.get(wrong);
        }));
        assert!(panicked.is_err(), "错误类型 get 应 panic");
    }

    #[test]
    fn unknown_id_same_type_and_repeated_require_dedupe_missing() {
        let sk = Skeleton::new(rt());
        let s = Sub::new("s", |ctx| {
            ctx.require(K_A);
            ctx.require(K_A);
            ctx.require(K_B); // 另一个缺提供键
            Ok(())
        });
        sk.declare_subsystem(&s).unwrap();
        let gaps = wire_err(sk);
        let missing: Vec<&PortGap> = gaps
            .iter()
            .filter(|g| g.reason == GapReason::MissingProvider)
            .collect();
        assert_eq!(
            missing.len(),
            2,
            "同一子系统同键重复 require 只点名一次: {gaps:?}"
        );
    }

    trait PanelLike: Send + Sync + 'static {
        fn port_n(&self) -> u32;
    }
    struct PanelVal(Arc<dyn Api>);
    struct NP;
    impl PanelLike for NP {
        fn port_n(&self) -> u32 {
            0
        }
    }
    impl PanelLike for PanelVal {
        fn port_n(&self) -> u32 {
            self.0.n()
        }
    }
    fn mk_panel_decl(
        kind: crate::vocab::PanelKind,
        slot: crate::vocab::Slot,
        pinned: bool,
        claim: fn(&crate::vocab::OpenObject) -> bool,
    ) -> PanelDecl {
        PanelDecl {
            kind,
            slot,
            pinned,
            claims: claim,
        }
    }

    #[test]
    fn panel_register_factory_gets_injected_port_and_claim_only_file() {
        use crate::vocab::{AssetKind, OpenObject, PanelKey, PanelKind, Slot};
        let sk = Skeleton::new(rt());
        let prov = Sub::new("prov", |ctx| {
            ctx.provide(K_A, Arc::new(Val(7)));
            Ok(())
        });
        sk.declare_subsystem(&prov).unwrap();
        let sub = Sub::new("panels", |ctx| {
            ctx.require(K_A);
            ctx.declare_panel::<dyn PanelLike>(
                mk_panel_decl(PanelKind::File, Slot::Center, false, |o: &OpenObject| {
                    o.kind == AssetKind::File && o.path.extension().is_some_and(|e| e == "rs")
                }),
                |ports| {
                    let a = ports.get(K_A)?;
                    Ok(Arc::new(PanelVal(a)) as Arc<dyn PanelLike>)
                },
            );
            ctx.declare_panel::<dyn PanelLike>(
                mk_panel_decl(PanelKind::Console, Slot::Center, true, |_| false),
                |ports| {
                    let a = ports.get(K_A)?;
                    Ok(Arc::new(PanelVal(a)) as Arc<dyn PanelLike>)
                },
            );
            Ok(())
        });
        sk.declare_subsystem(&sub).unwrap();
        let v = sk.validate();
        assert!(v.is_ok(), "validate err: {v:?}");
        let sealed = sk.wire().expect("wire");
        let panels = sealed.panels();
        let file: Arc<dyn PanelLike> = panels.factory(PanelKind::File).expect("File factory");
        assert_eq!(file.port_n(), 7, "wire 后工厂已获注入端口");
        let declared = panels.decl(PanelKind::File).expect("File decl");
        assert!(matches!(declared.slot, Slot::Center));
        assert!(!declared.pinned);
        let obj = OpenObject {
            path: "/a/b.rs".into(),
            kind: AssetKind::File,
        };
        assert_eq!(panels.claim(&obj), Some(PanelKind::File), "claim 命中 File");
        let obj_md = OpenObject {
            path: "/a/b.md".into(),
            kind: AssetKind::File,
        };
        assert_eq!(panels.claim(&obj_md), None, "未认领返回 None");
        let key = PanelKey::new(PanelKind::File, "/a/b.rs");
        assert!(panels.validate_key(&key).is_ok());
        assert!(panels.factory_for_key::<dyn PanelLike>(&key).is_ok());
    }

    #[test]
    fn panel_validate_rejects_duplicate_kind_and_overlapping_claims_naming_kind() {
        use crate::vocab::{AssetKind, OpenObject, PanelKey, PanelKind, Slot};
        let sk = Skeleton::new(rt());
        let dup = Sub::new("p1", |ctx| {
            ctx.declare_panel::<dyn PanelLike>(
                mk_panel_decl(PanelKind::File, Slot::Center, false, |_| false),
                |_| Err(InitError::new("should not build")),
            );
            Ok(())
        });
        let dup2 = Sub::new("p2", |ctx| {
            ctx.declare_panel::<dyn PanelLike>(
                mk_panel_decl(PanelKind::File, Slot::Center, false, |_| false),
                |_| Err(InitError::new("should not build")),
            );
            Ok(())
        });
        sk.declare_subsystem(&dup).unwrap();
        sk.declare_subsystem(&dup2).unwrap();
        let gaps = wire_err(sk);
        let gap = gaps
            .iter()
            .find(|g| matches!(g.reason, GapReason::DuplicatePanelKind { .. }))
            .expect("dup kind gap");
        assert!(gap.to_string().contains("File"), "{gap}");
        assert!(
            gap.to_string().contains("p1") && gap.to_string().contains("p2"),
            "{gap}"
        );

        // claims 重叠
        let sk = Skeleton::new(rt());
        let o1 = Sub::new("a", |ctx| {
            ctx.declare_panel::<dyn PanelLike>(
                mk_panel_decl(PanelKind::File, Slot::Center, false, |o: &OpenObject| {
                    o.kind == AssetKind::File
                }),
                |_| Err(InitError::new("should not build")),
            );
            Ok(())
        });
        let o2 = Sub::new("b", |ctx| {
            ctx.declare_panel::<dyn PanelLike>(
                mk_panel_decl(
                    PanelKind::MissiveChain,
                    Slot::Center,
                    false,
                    |o: &OpenObject| o.kind == AssetKind::File,
                ),
                |_| Err(InitError::new("should not build")),
            );
            Ok(())
        });
        sk.declare_subsystem(&o1).unwrap();
        sk.declare_subsystem(&o2).unwrap();
        let gaps = wire_err(sk);
        let gap = gaps
            .iter()
            .find(|g| matches!(g.reason, GapReason::OverlappingPanelClaims { .. }))
            .expect("claims overlap gap");
        assert!(
            gap.to_string().contains("File") && gap.to_string().contains("MissiveChain"),
            "{gap}"
        );

        // key 的 kind 未注册
        let sk = Skeleton::new(rt());
        let only = Sub::new("c", |ctx| {
            ctx.declare_panel::<dyn PanelLike>(
                mk_panel_decl(PanelKind::Console, Slot::Center, true, |_| false),
                |_| Ok(Arc::new(NP) as Arc<dyn PanelLike>),
            );
            Ok(())
        });
        sk.declare_subsystem(&only).unwrap();
        let missing = PanelKey::new(PanelKind::File, "x");
        let err = sk
            .validate_panel_key(&missing)
            .expect_err("kind 未注册应失败");
        assert!(err.to_string().contains("File"), "{err}");
        let sealed = sk.wire().expect("wire");
        let err = sealed
            .panels()
            .validate_key(&missing)
            .expect_err("封表后 kind 未注册应失败");
        assert!(err.to_string().contains("File"), "{err}");
    }
}
