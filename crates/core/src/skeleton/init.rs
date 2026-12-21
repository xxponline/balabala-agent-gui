//! 装配参与者协议与阶段 1 上下文（`Subsystem` / `InitCtx` / `InitError`）+
//! wire 期依赖取口 [`Ports`]。

use std::fmt;
use std::sync::Arc;

use super::key::{downcast_erased, type_mismatch_message, PortKey};
use super::panel::PanelDecl;
use super::{DeclaredRequire, ResolvedSlot, Skeleton};

/// 装配期错误（`Subsystem::declare` 返回 / `Ports::get` 失败 /
/// `provide_with` 闭包构造失败）。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InitError {
    message: String,
}

impl InitError {
    pub fn new(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
        }
    }

    pub fn message(&self) -> &str {
        &self.message
    }
}

impl fmt::Display for InitError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for InitError {}

/// 装配参与者：每个子系统（及宿主）实现本 trait，声明自己的端口需求与
/// 提供。
///
/// `declare` 只登记，不解析、不构造实例；构造在 `Skeleton::wire` 阶段按
/// 拓扑序执行。
pub trait Subsystem: Send + Sync + 'static {
    /// 子系统名（报错/对账点名用）。
    fn id(&self) -> &'static str;

    /// 阶段 1：声明依赖（`ctx.require`）与提供（`ctx.provide` /
    /// `ctx.provide_with`）。不解析别人的端口。
    fn declare(&self, ctx: &InitCtx<'_>) -> Result<(), InitError>;
}

/// 阶段 1（declare 段）的登记上下文：只登记，不 cast、不 resolve、不构造
/// 实例。
pub struct InitCtx<'a> {
    pub(crate) skeleton: &'a Skeleton,
    pub(crate) subsystem: &'static str,
}

impl<'a> InitCtx<'a> {
    /// 声明依赖某端口（不解析；wire 期经 [`Ports::get`] 取）。
    pub fn require<T: ?Sized + Send + Sync + 'static>(&self, key: PortKey<T>) {
        self.skeleton.record_require(self.subsystem, key);
    }

    /// 提供无依赖、可立即构造的端口。
    pub fn provide<T: ?Sized + Send + Sync + 'static>(&self, key: PortKey<T>, port: Arc<T>) {
        self.skeleton
            .record_provide_ready(self.subsystem, key, port);
    }

    /// 提供依赖别的端口才能构造的端口：闭包在 wire 阶段（拓扑序轮到该
    /// 端口时）执行，参数 [`Ports`] 只暴露**当前子系统 require 过的键**
    /// （未 `require` 直接 `get` 会报错，阻止隐式依赖）。
    pub fn provide_with<T, F>(&self, key: PortKey<T>, f: F)
    where
        T: ?Sized + Send + Sync + 'static,
        F: FnOnce(&Ports<'_>) -> Result<Arc<T>, InitError> + Send + 'static,
    {
        self.skeleton
            .record_provide_with(self.subsystem, key, f);
    }

    /// 声明面板族：`decl` + 工厂构造闭包（wire 阶段注入已构造端口后
    /// 返回 `Arc<dyn core_ui::panel::PanelFactory>`，存为擦除句柄）。
    pub fn declare_panel<F>(
        &self,
        decl: PanelDecl,
        builder: impl FnOnce(&Ports<'_>) -> Result<Arc<F>, InitError> + Send + 'static,
    ) where
        F: ?Sized + super::panel::PanelFactory,
    {
        self.skeleton
            .record_declare_panel(self.subsystem, decl, builder);
    }

    /// 共享 bin 运行时句柄（spawn actor / 后台任务用）。
    pub fn runtime(&self) -> crate::tokio::runtime::Handle {
        self.skeleton.runtime()
    }
}

/// wire 期传给 `provide_with` 闭包的依赖取口。
///
/// 只暴露闭包所属子系统 `require` 过的键：对未声明的键调用 [`Ports::get`]
/// 返回 [`InitError`]（阻止隐式依赖）。
pub struct Ports<'a> {
    pub(crate) subsystem: &'static str,
    pub(crate) requires: &'a [DeclaredRequire],
    pub(crate) resolved: &'a std::collections::HashMap<&'static str, ResolvedSlot>,
}

impl<'a> Ports<'a> {
    /// 当前闭包所属子系统名。
    pub fn subsystem(&self) -> &'static str {
        self.subsystem
    }

    /// 取已构造的依赖端口（键必须已被本子系统 `require`，且类型一致）。
    pub fn get<T: ?Sized + Send + Sync + 'static>(
        &self,
        key: PortKey<T>,
    ) -> Result<Arc<T>, InitError> {
        let Some(req) = self
            .requires
            .iter()
            .find(|r| r.subsystem == self.subsystem && r.key_id == key.id())
        else {
            return Err(InitError::new(format!(
                "子系统 `{}` 未 require 端口 `{}`（禁止隐式依赖）",
                self.subsystem,
                key.id()
            )));
        };
        if req.erased_type != key.erased_type() {
            return Err(InitError::new(type_mismatch_message(
                key.id(),
                key.type_name(),
                req.type_name,
            )));
        }
        let Some(slot) = self.resolved.get(key.id()) else {
            return Err(InitError::new(format!(
                "端口 `{}` 尚未构造（依赖顺序错误或缺提供）",
                key.id()
            )));
        };
        if slot.erased_type != key.erased_type() {
            return Err(InitError::new(type_mismatch_message(
                key.id(),
                key.type_name(),
                slot.type_name,
            )));
        }
        downcast_erased::<T>(&*slot.value).ok_or_else(|| {
            InitError::new(type_mismatch_message(
                key.id(),
                key.type_name(),
                slot.type_name,
            ))
        })
    }
}
