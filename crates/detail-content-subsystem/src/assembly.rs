//! detail-content 子系统装配声明（阶段 B：`Subsystem::declare`）。
//!
//! `detail.vm` 参与者 requires `file.service` / `missive.service` /
//! `answer.delivery`，`provide_with` 内构造 `DetailDomain`（开签口
//! 开签请求入本域 `Effect` 队列，宿主泵经 `TabsPort` 执行）。

use std::sync::Arc;

use app_core::contract::answers::{AnswerDeliveryPort, ANSWER_DELIVERY_KEY};
use app_core::contract::detail::{DetailVm, DETAIL_VM_KEY};
use app_core::contract::file::FILE_SERVICE_KEY;
use app_core::contract::missive::MISSIVE_SERVICE_KEY;
use app_core::skeleton::{InitCtx, InitError, PanelDecl, Subsystem};
use app_core::vocab::{PanelKind, Slot};

use crate::vm::DetailDomain;

/// detail VM 装配参与者。
pub struct DetailVmSubsystem;

impl Subsystem for DetailVmSubsystem {
    fn id(&self) -> &'static str {
        "detail.vm"
    }

    fn declare(&self, ctx: &InitCtx<'_>) -> Result<(), InitError> {
        ctx.require(FILE_SERVICE_KEY);
        ctx.require(MISSIVE_SERVICE_KEY);
        ctx.require(ANSWER_DELIVERY_KEY);
        ctx.provide_with(DETAIL_VM_KEY, move |deps| -> Result<Arc<dyn DetailVm>, InitError> {
            let file = deps.get(FILE_SERVICE_KEY)?;
            let missive = deps.get(MISSIVE_SERVICE_KEY)?;
            let answer = deps.get(ANSWER_DELIVERY_KEY)?;
            let dom = DetailDomain::spawn(Some(file), Some(missive), answer);
            Ok(Arc::new(dom) as Arc<dyn DetailVm>)
        });
        Ok(())
    }
}

/// File 面板工厂（运行期 align 建面；key = 绝对路径）。
struct FileFactory {
    detail: Arc<dyn DetailVm>,
}

impl gpui::panel::PanelFactory for FileFactory {
    fn decl(&self) -> PanelDecl {
        PanelDecl {
            kind: PanelKind::File,
            slot: Slot::Center,
            pinned: false,
            claims: |o: &app_core::vocab::OpenObject| {
                o.kind == app_core::vocab::AssetKind::File
                    && crate::claim_file(&o.path).is_some()
            },
        }
    }

    fn build(&self, ctx: &mut gpui::panel::PanelBuildCtx) -> Option<gpui::panel::BuiltPanel> {
        use gpui::gpui_kit::AppContext;
        let path = std::path::PathBuf::from(&ctx.key.key);
        let view_kind = crate::claim_file(&path)?;
        let detail = self.detail.clone();
        match view_kind {
            crate::FileViewKind::Markdown => {
                let entity = ctx
                    .cx
                    .new(|cx| crate::view::md::MdView::new(path, detail, ctx.window, cx));
                Some(gpui::panel::BuiltPanel::of(entity))
            }
            crate::FileViewKind::Text => {
                let entity = ctx
                    .cx
                    .new(|cx| crate::view::text::PureTextView::new(path, detail, ctx.window, cx));
                Some(gpui::panel::BuiltPanel::of(entity))
            }
        }
    }
}

/// MissiveChain 面板工厂（运行期 align 建面；key = 锚 id 十进制串）。
struct MissiveChainFactory {
    detail: Arc<dyn DetailVm>,
}

impl gpui::panel::PanelFactory for MissiveChainFactory {
    fn decl(&self) -> PanelDecl {
        PanelDecl::new(PanelKind::MissiveChain, Slot::Center, false)
    }

    fn build(&self, ctx: &mut gpui::panel::PanelBuildCtx) -> Option<gpui::panel::BuiltPanel> {
        use gpui::gpui_kit::AppContext;
        let anchor: i64 = ctx.key.key.parse().ok()?;
        let detail = self.detail.clone();
        let entity = ctx.cx.new(|cx| {
            crate::view::missive::MissiveChainView::new(anchor, detail, ctx.window, cx)
        });
        Some(gpui::panel::BuiltPanel::of(entity))
    }
}

/// 详情面板族参与者（File + MissiveChain 两族）。
pub struct DetailPanelSubsystem;

impl Subsystem for DetailPanelSubsystem {
    fn id(&self) -> &'static str {
        "detail.panel"
    }

    fn declare(&self, ctx: &InitCtx<'_>) -> Result<(), InitError> {
        ctx.require(DETAIL_VM_KEY);
        let file_decl = PanelDecl {
            kind: PanelKind::File,
            slot: Slot::Center,
            pinned: false,
            claims: |o: &app_core::vocab::OpenObject| {
                o.kind == app_core::vocab::AssetKind::File
                    && crate::claim_file(&o.path).is_some()
            },
        };
        ctx.declare_panel::<dyn gpui::panel::PanelFactory>(
            file_decl,
            |deps| {
                let detail = deps.get(DETAIL_VM_KEY)?;
                let factory: Arc<dyn gpui::panel::PanelFactory> =
                    Arc::new(FileFactory { detail });
                Ok(factory)
            },
        );
        ctx.declare_panel::<dyn gpui::panel::PanelFactory>(
            PanelDecl::new(PanelKind::MissiveChain, Slot::Center, false),
            |deps| {
                let detail = deps.get(DETAIL_VM_KEY)?;
                let factory: Arc<dyn gpui::panel::PanelFactory> =
                    Arc::new(MissiveChainFactory { detail });
                Ok(factory)
            },
        );
        Ok(())
    }
}

/// 本 crate 的装配参与者列表。
pub fn subsystems() -> Vec<Box<dyn Subsystem>> {
    vec![Box::new(DetailVmSubsystem), Box::new(DetailPanelSubsystem)]
}
