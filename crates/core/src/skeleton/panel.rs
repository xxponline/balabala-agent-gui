//! 面板声明与只读注册表（GUI 无关半边）。
//!
//! `PanelFactory` trait 的可建面半边住 `core-ui`（含 gpui 类型）；本模块
//! 只承载装配期元数据与擦除工厂句柄，使 `core::skeleton` 不依赖
//! `gpui-kit`（core 不得引 GUI 依赖）。
//!
//! 擦除方式与端口一致：`Arc<dyn core_ui::panel::PanelFactory>` 以
//! `Erased<T>` 存成 `Arc<dyn Any + Send + Sync>`，按**擦除后的 trait
//! object 类型**取回。`PanelFactory` 标记 trait 有 blanket impl，故
//! `core-ui` 的 `PanelFactory` 以它为 supertrait 不增加实现负担。

use std::any::Any;
use std::sync::Arc;

use crate::vocab::{AssetKind, OpenObject, PanelKey, PanelKind, Slot};

use super::key::{downcast_erased, erase};
use super::{GapReason, PortGap};

/// 面板族声明（kind / slot / pinned / claims）。
#[derive(Clone, Copy)]
pub struct PanelDecl {
    pub kind: PanelKind,
    pub slot: Slot,
    pub pinned: bool,
    /// 认领谓词（纯函数；当前仅 File 族有真谓词）。
    pub claims: fn(&OpenObject) -> bool,
}

impl PanelDecl {
    /// 无认领谓词的常规声明。
    pub const fn new(kind: PanelKind, slot: Slot, pinned: bool) -> Self {
        Self {
            kind,
            slot,
            pinned,
            claims: |_| false,
        }
    }
}

/// 面板工厂标记 trait（blanket impl 覆盖所有 `Send + Sync + 'static`
/// 类型，包括 `dyn core_ui::panel::PanelFactory`）。
pub trait PanelFactory: Send + Sync + 'static {}
impl<T: ?Sized + Send + Sync + 'static> PanelFactory for T {}

/// 面板族的人读静态名（报错/对账点名用）。
pub fn panel_kind_name(kind: PanelKind) -> &'static str {
    match kind {
        PanelKind::File => "File",
        PanelKind::DebugSection => "DebugSection",
        PanelKind::ConfigPanel => "ConfigPanel",
        PanelKind::LogViewer => "LogViewer",
        PanelKind::SolutionForm => "SolutionForm",
        PanelKind::AssetTree => "AssetTree",
        PanelKind::Missives => "Missives",
        PanelKind::MissiveChain => "MissiveChain",
        PanelKind::Mcp => "Mcp",
        PanelKind::Console => "Console",
    }
}

/// 声明失败的诊断键（`panel.<Kind>`，满足 `PortGap.key_id` 静态要求）。
pub fn panel_key_id(kind: PanelKind) -> &'static str {
    match kind {
        PanelKind::File => "panel.File",
        PanelKind::DebugSection => "panel.DebugSection",
        PanelKind::ConfigPanel => "panel.ConfigPanel",
        PanelKind::LogViewer => "panel.LogViewer",
        PanelKind::SolutionForm => "panel.SolutionForm",
        PanelKind::AssetTree => "panel.AssetTree",
        PanelKind::Missives => "panel.Missives",
        PanelKind::MissiveChain => "panel.MissiveChain",
        PanelKind::Mcp => "panel.Mcp",
        PanelKind::Console => "panel.Console",
    }
}

type PanelBuilderFn = Box<
    dyn FnOnce(&super::Ports<'_>) -> Result<Arc<dyn Any + Send + Sync>, super::InitError>
        + Send
        + 'static,
>;

pub(crate) struct DeclaredPanel {
    pub(crate) subsystem: &'static str,
    pub(crate) decl: PanelDecl,
    pub(crate) builder: Option<PanelBuilderFn>,
}

impl DeclaredPanel {
    pub(crate) fn new<F>(
        subsystem: &'static str,
        decl: PanelDecl,
        f: impl FnOnce(&super::Ports<'_>) -> Result<Arc<F>, super::InitError> + Send + 'static,
    ) -> Self
    where
        F: ?Sized + PanelFactory,
    {
        let builder: PanelBuilderFn = Box::new(move |ports| {
            let factory = f(ports)?;
            Ok(erase::<F>(factory))
        });
        Self {
            subsystem,
            decl,
            builder: Some(builder),
        }
    }
}

/// 封表后的只读面板注册表。
pub struct PanelRegistry {
    entries: Vec<RegisteredPanel>,
}

pub(crate) struct RegisteredPanel {
    pub(crate) subsystem: &'static str,
    pub(crate) decl: PanelDecl,
    pub(crate) factory: Arc<dyn Any + Send + Sync>,
}

impl PanelRegistry {
    pub(crate) fn new(entries: Vec<RegisteredPanel>) -> Self {
        Self { entries }
    }

    /// 按 kind 取声明。
    pub fn decl(&self, kind: PanelKind) -> Option<PanelDecl> {
        self.entries
            .iter()
            .find(|e| e.decl.kind == kind)
            .map(|e| e.decl)
    }

    /// 全表声明枚举（注册序）。
    pub fn decls(&self) -> impl Iterator<Item = PanelDecl> + '_ {
        self.entries.iter().map(|e| e.decl)
    }

    /// 按 kind 查擦除工厂并按 trait object 类型取回。
    pub fn factory<T: ?Sized + PanelFactory>(&self, kind: PanelKind) -> Option<Arc<T>> {
        let entry = self.entries.iter().find(|e| e.decl.kind == kind)?;
        downcast_erased::<T>(&*entry.factory)
    }

    /// 按 key 的 kind 查工厂（kind 未注册 → 点名错误）。
    pub fn factory_for_key<T: ?Sized + PanelFactory>(
        &self,
        key: &PanelKey,
    ) -> Result<Arc<T>, PortGap> {
        self.validate_key(key)?;
        self.factory::<T>(key.kind).ok_or_else(|| PortGap {
            subsystem: "<panels>",
            key_id: panel_key_id(key.kind),
            reason: GapReason::UnknownPanelKind(panel_kind_name(key.kind)),
        })
    }

    /// 校验 key 的 kind 已注册（装配期校验口）。
    pub fn validate_key(&self, key: &PanelKey) -> Result<(), PortGap> {
        if self.entries.iter().any(|e| e.decl.kind == key.kind) {
            Ok(())
        } else {
            Err(PortGap {
                subsystem: "<panels>",
                key_id: panel_key_id(key.kind),
                reason: GapReason::UnknownPanelKind(panel_kind_name(key.kind)),
            })
        }
    }

    /// 认领查询：注册序第一个 true 胜出。
    pub fn claim(&self, obj: &OpenObject) -> Option<PanelKind> {
        self.entries
            .iter()
            .find(|e| (e.decl.claims)(obj))
            .map(|e| e.decl.kind)
    }

    /// 声明提供方（对账点名用）。
    pub fn subsystem_of(&self, kind: PanelKind) -> Option<&'static str> {
        self.entries
            .iter()
            .find(|e| e.decl.kind == kind)
            .map(|e| e.subsystem)
    }

    #[allow(dead_code)]
    pub(crate) fn entries(&self) -> impl Iterator<Item = (&'static str, PanelDecl)> + '_ {
        self.entries.iter().map(|e| (e.subsystem, e.decl))
    }
}

pub(crate) fn claim_probe_objects() -> Vec<OpenObject> {
    let mut out = Vec::new();
    for kind in [
        AssetKind::File,
        AssetKind::Dir,
        AssetKind::Project,
        AssetKind::Module,
    ] {
        for p in [
            "/a/b.rs",
            "/a/b.lua",
            "/a/b.md",
            "/a/b.txt",
            "/a/b",
            "/a/42",
            "/proj/src/main.rs",
        ] {
            out.push(OpenObject {
                path: std::path::PathBuf::from(p),
                kind,
            });
        }
    }
    out
}
