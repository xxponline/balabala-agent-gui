//! 类型化端口键与对账词汇（`PortKey<T>` / `Erased<T>` / `PortDescriptor` /
//! `PortGap`）。
//!
//! `PortKey<T>` 是 phantom 类型键：`T` 是**擦除后的 trait object 类型**
//! （如 `dyn WorkspaceVm`）。键的身份 = `(id, TypeId::of::<Erased<T>>())`：
//! `id` 用于报错点名与对账，`TypeId` 用于类型正确性。

use std::any::{Any, TypeId};
use std::fmt;
use std::marker::PhantomData;
use std::sync::Arc;

/// 类型化端口键（`T` = 端口 trait object 类型，`?Sized`）。
pub struct PortKey<T: ?Sized + Send + Sync + 'static> {
    id: &'static str,
    _marker: PhantomData<fn() -> *const T>,
}

impl<T: ?Sized + Send + Sync + 'static> PortKey<T> {
    /// 构造键（const：可直接作 `pub const XXX_KEY: PortKey<dyn Xxx> = ...`）。
    pub const fn new(id: &'static str) -> Self {
        Self {
            id,
            _marker: PhantomData,
        }
    }

    /// 报错/对账用的端口 id（如 `"workspace.vm"`）。
    pub fn id(&self) -> &'static str {
        self.id
    }

    /// 端口 `T` 的人读类型名（报错用）。
    pub fn type_name(&self) -> &'static str {
        std::any::type_name::<T>()
    }

    /// 该键对应载体 `Erased<T>` 的 `TypeId`（类型正确性判据）。
    pub(crate) fn erased_type(&self) -> TypeId {
        TypeId::of::<Erased<T>>()
    }

    /// 描述符（id + 类型名）。
    pub fn descriptor(&self) -> PortDescriptor {
        PortDescriptor {
            id: self.id,
            type_name: self.type_name(),
        }
    }
}

impl<T: ?Sized + Send + Sync + 'static> Clone for PortKey<T> {
    fn clone(&self) -> Self {
        *self
    }
}
impl<T: ?Sized + Send + Sync + 'static> Copy for PortKey<T> {}

impl<T: ?Sized + Send + Sync + 'static> fmt::Debug for PortKey<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("PortKey")
            .field("id", &self.id)
            .field("type", &self.type_name())
            .finish()
    }
}

impl<T: ?Sized + Send + Sync + 'static> PartialEq for PortKey<T> {
    fn eq(&self, other: &Self) -> bool {
        self.id == other.id && self.erased_type() == other.erased_type()
    }
}
impl<T: ?Sized + Send + Sync + 'static> Eq for PortKey<T> {}

/// `Arc<dyn Trait>` 的 sized 载体：`Arc<dyn Trait>` 不能强转 `Box<dyn Any>`，
/// 用这个包装按擦除后的 trait object 类型 `T` 存进/取出 `Any`。
pub(crate) struct Erased<T: ?Sized + Send + Sync + 'static>(pub(crate) Arc<T>);

/// 端口描述符（对账/告警用）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PortDescriptor {
    pub id: &'static str,
    pub type_name: &'static str,
}

impl fmt::Display for PortDescriptor {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "`{}` ({})", self.id, self.type_name)
    }
}

/// 端口声明/装配期对账发现的缺口或告警种类。
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum GapReason {
    /// 某子系统 require 的键没有任何 provide。
    MissingProvider,
    /// 同一键被多个 provide 声明（点名提供方）。
    DuplicateProvider { providers: Vec<&'static str> },
    /// provide 与 require 的类型不一致（同名 id 不同类型互不串）。
    TypeMismatch {
        expected: &'static str,
        actual: &'static str,
    },
    /// require→provide 依赖成环（点名环上键）。
    DependencyCycle { keys: Vec<&'static str> },
    /// provide 存在但无人 require（告警，不阻断）。
    UnusedProvider,
    /// `provide_with` 闭包执行失败（`InitError` 传播）。
    ProviderFailed(String),
    /// 两个面板族注册了同一个 `PanelKind`。
    DuplicatePanelKind { providers: Vec<&'static str> },
    /// 两个面板族的认领谓词重叠（同一对象被双方认领）。
    OverlappingPanelClaims { kinds: Vec<&'static str> },
    /// `PanelKey` 的 kind 未注册。
    UnknownPanelKind(&'static str),
}

impl GapReason {
    /// 是否阻断启动（仅 `UnusedProvider` 为告警，不阻断）。
    pub fn is_blocking(&self) -> bool {
        !matches!(self, GapReason::UnusedProvider)
    }

    /// 文案类别（对账输出前缀）。
    pub fn label(&self) -> &'static str {
        match self {
            GapReason::MissingProvider => "缺少提供方",
            GapReason::DuplicateProvider { .. } => "重复提供",
            GapReason::TypeMismatch { .. } => "类型不匹配",
            GapReason::DependencyCycle { .. } => "依赖环",
            GapReason::UnusedProvider => "告警: 提供无人需求",
            GapReason::ProviderFailed(_) => "提供方构造失败",
            GapReason::DuplicatePanelKind { .. } => "面板 kind 重复注册",
            GapReason::OverlappingPanelClaims { .. } => "面板 claims 重叠",
            GapReason::UnknownPanelKind(_) => "面板 kind 未注册",
        }
    }
}

impl fmt::Display for GapReason {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            GapReason::MissingProvider => write!(f, "缺少提供方"),
            GapReason::DuplicateProvider { providers } => {
                write!(f, "重复提供 (提供方: {})", providers.join(", "))
            }
            GapReason::TypeMismatch { expected, actual } => {
                write!(f, "类型不匹配 (期望 {expected}, 实际 {actual})")
            }
            GapReason::DependencyCycle { keys } => {
                write!(f, "依赖环 ({})", keys.join(" -> "))
            }
            GapReason::UnusedProvider => write!(f, "提供但无人需求 (告警，不阻断)"),
            GapReason::ProviderFailed(msg) => write!(f, "提供方构造失败: {msg}"),
            GapReason::DuplicatePanelKind { providers } => {
                write!(f, "面板 kind 重复注册 (提供方: {})", providers.join(", "))
            }
            GapReason::OverlappingPanelClaims { kinds } => {
                write!(f, "面板 claims 重叠 ({} )", kinds.join(" / "))
            }
            GapReason::UnknownPanelKind(kind) => write!(f, "面板 kind `{kind}` 未注册"),
        }
    }
}

/// 对账产出的一项：`(subsystem, key_id, reason)`。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PortGap {
    pub subsystem: &'static str,
    pub key_id: &'static str,
    pub reason: GapReason,
}

impl PortGap {
    pub fn is_blocking(&self) -> bool {
        self.reason.is_blocking()
    }
}

impl fmt::Display for PortGap {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "子系统 `{}` 端口 `{}`: {}",
            self.subsystem, self.key_id, self.reason
        )
    }
}

/// 把 `Arc<T>` 包成 `Arc<dyn Any + Send + Sync>`（载体 = `Erased<T>`）。
pub(crate) fn erase<T: ?Sized + Send + Sync + 'static>(arc: Arc<T>) -> Arc<dyn Any + Send + Sync> {
    Arc::new(Erased(arc))
}

/// 从 `Any` 按擦除后的 trait object 类型取回 `Arc<T>`。
pub(crate) fn downcast_erased<T: ?Sized + Send + Sync + 'static>(
    any: &(dyn Any + Send + Sync),
) -> Option<Arc<T>> {
    let any: &dyn Any = any;
    any.downcast_ref::<Erased<T>>().map(|e| e.0.clone())
}

/// 类型不匹配的统一文案（取口失败处复用）。
pub(crate) fn type_mismatch_message(
    key_id: &'static str,
    expected: &'static str,
    actual: &'static str,
) -> String {
    format!("端口 `{key_id}` 类型不匹配: 期望 `{expected}`, 实际 `{actual}`")
}

#[cfg(test)]
mod tests {
    use super::*;

    trait Alpha: Send + Sync + 'static {
        fn n(&self) -> u32;
    }
    trait Beta: Send + Sync + 'static {}

    struct A(u32);
    impl Alpha for A {
        fn n(&self) -> u32 {
            self.0
        }
    }
    const K_ALPHA: PortKey<dyn Alpha> = PortKey::new("alpha");
    const K_ALPHA_SAME_ID: PortKey<dyn Alpha> = PortKey::new("alpha");

    #[test]
    fn same_dyn_trait_roundtrip() {
        let any = erase::<dyn Alpha>(Arc::new(A(7)));
        let back = downcast_erased::<dyn Alpha>(&*any).expect("downcast");
        assert_eq!(back.n(), 7);
    }

    #[test]
    fn wrong_type_downcast_reports_mismatch_message() {
        let any = erase::<dyn Alpha>(Arc::new(A(1)));
        assert!(downcast_erased::<dyn Beta>(&*any).is_none());
        let msg = type_mismatch_message(
            "alpha",
            std::any::type_name::<dyn Beta>(),
            std::any::type_name::<dyn Alpha>(),
        );
        assert!(msg.contains("端口 `alpha` 类型不匹配"), "{msg}");
        assert!(msg.contains("期望"), "{msg}");
        assert!(msg.contains("实际"), "{msg}");
    }

    #[test]
    fn same_id_different_types_do_not_collide() {
        let a = PortKey::<dyn Alpha>::new("shared");
        let b = PortKey::<dyn Beta>::new("shared");
        assert_eq!(a.id(), b.id());
        assert_ne!(a.erased_type(), b.erased_type());
        assert_ne!(a.descriptor().type_name, b.descriptor().type_name);
        // 同类型同 id 的键相等；不同 id 不等。
        assert_eq!(K_ALPHA, K_ALPHA_SAME_ID);
        assert_ne!(K_ALPHA.id(), "beta");
        assert_eq!(K_ALPHA.descriptor().id, "alpha");
        assert_eq!(
            K_ALPHA.descriptor().type_name,
            std::any::type_name::<dyn Alpha>()
        );
    }

    #[test]
    fn gap_reason_blocking_only_unused_is_non_blocking() {
        assert!(!GapReason::UnusedProvider.is_blocking());
        assert!(GapReason::MissingProvider.is_blocking());
        assert!(
            GapReason::DuplicateProvider {
                providers: vec!["a", "b"]
            }
            .is_blocking()
        );
        assert!(
            GapReason::DependencyCycle {
                keys: vec!["x", "y"]
            }
            .is_blocking()
        );
        let gap = PortGap {
            subsystem: "workspace",
            key_id: "agent.sessions",
            reason: GapReason::MissingProvider,
        };
        let text = gap.to_string();
        assert!(
            text.contains("workspace") && text.contains("agent.sessions"),
            "{text}"
        );
    }
}
