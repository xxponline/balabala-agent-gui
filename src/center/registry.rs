//! 签族注册表 (task 3.1, design D8/D19; specs/center-tabs)。
//!
//! 取代 `property_detail_manager::HANDLERS` 静态表: **八族一条 `KindMeta`
//! 行**, 槽位/钉死/认领/建面全在此 (3.9 后 pdm 目录整体退役, handler 结构
//! 并入本模块)。**注册表是实体字段非 static** —— 测试可注入自己的表,
//! 互不串扰 (静态表的前科: 进程级共享注册表让并发测试互相踩)。
//!
//! `pinned` 的**三重含义** (D8 定案, 一行字段三个效果, 缺一不可写死):
//! 1. **建槽时安装** —— `shell::build` 期即入槽, 不经运行期 `open`;
//! 2. **`closable() = false`** —— tab bar 不画 X, 用户无从手关;
//! 3. **排首** —— 建槽先于一切尾插, 天然 index 0 (console 恒第一签的
//!    纪律从注释升级为结构)。
//!
//! 与账本 (TabsVM/`SlotLedger`) 的分工: 本表是**族→策略**的静态知识
//! (槽位、钉死、怎么建), 账本是**运行期成员集** (该有哪些)。开签的
//! 唯一实现 = 账本记一笔 (D8); 建面由 `build` 在 align 差集时执行。

use std::path::PathBuf;
use std::sync::Arc;

use gpui_kit::base::dock::PanelView;
use gpui_kit::{AppContext, Context, Entity, Window};

use view_model_layer::{Slot, TabKey, TabKind};

use crate::app::TerminalApp;
use crate::property_detail_manager::OpenObject;
use gpui_kit::component::dock::panel_handle;
use asset_service::contract::AssetKind;

/// 建面器: 由账本成员键还原面板。返回 `None` = 建不出 (id 未登记 /
/// 扩展名不在族内), 调用方按"无事"处理 —— 与今天"未认领 no-op"同语义。
///
/// 双通道形参 (gpui 结构所迫): `&mut TerminalApp` 写实体字段 (句柄回挂/
/// 清陈错), `&mut Context<TerminalApp>` 建实体与取 weak —— `Context` 的
/// Deref 指向 `App` 而非实体 (gpui-pre context.rs:25), 缺前者就摸不到字段。
pub type Builder = fn(
    &TabKey,
    &mut Window,
    &mut TerminalApp,
    &mut Context<TerminalApp>,
) -> Option<Arc<dyn PanelView>>;

/// 认领谓词 (纯函数): OpenObject 管线用; 非对象管线 (id 直开) 恒 false。
pub type Claims = fn(&OpenObject) -> bool;

/// 一族签的全部静态知识 (D8)。
pub struct KindMeta {
    pub kind: TabKind,
    /// 槽位是**签族的属性**, 不是独立轴 (D8) —— 开签方无从指定落点,
    /// 用户拖拽改的是树, 账本与对齐都不插手。
    pub slot: Slot,
    /// 钉死族 (三重含义见模块头) —— 当前只有 Console。
    pub pinned: bool,
    pub claims: Claims,
    pub build: Builder,
}

/// 实体字段版注册表 (构造期 `builtin` 装八族)。
pub struct TabRegistry {
    metas: Vec<KindMeta>,
}

impl TabRegistry {
    /// 八族全表。**认领顺序与退役前的 `HANDLERS` 一致** (rust → lua → md
    /// 现并为一族 `File`, 族内按扩展名分支建面, 判定逐字同今); 其余族的
    /// 表内顺序只影响 `metas()` 枚举, 不影响行为 (各族互不认领)。
    pub fn builtin() -> Self {
        let mut metas = vec![
            KindMeta {
                kind: TabKind::Console,
                slot: Slot::Center,
                pinned: true, // ①建槽安装 ②closable=false ③排首
                claims: |_| false,
                build: build_console,
            },
            KindMeta {
                kind: TabKind::File,
                slot: Slot::Center,
                pinned: false,
                claims: claims_file,
                build: build_file,
            },
            KindMeta {
                kind: TabKind::LogViewer,
                slot: Slot::Center,
                pinned: false,
                claims: |_| false,
                build: build_log_viewer,
            },
            KindMeta {
                kind: TabKind::SolutionForm,
                slot: Slot::Center,
                pinned: false,
                claims: |_| false,
                build: build_solution_form,
            },
            KindMeta {
                kind: TabKind::ConfigPanel,
                slot: Slot::Center,
                pinned: false,
                claims: |_| false,
                build: build_config_panel,
            },
            KindMeta {
                kind: TabKind::AssetTree,
                slot: Slot::Right,
                pinned: false, // 启动期入槽但可关 (右槽第一签的位次由建槽序保证)
                claims: |_| false,
                build: build_asset_tree,
            },
            KindMeta {
                kind: TabKind::Missives,
                slot: Slot::Right,
                pinned: false,
                claims: |_| false,
                build: build_missives,
            },
        ];
        #[cfg(debug_assertions)]
        metas.push(KindMeta {
            kind: TabKind::DebugSection,
            slot: Slot::Center,
            pinned: false,
            claims: |_| false,
            build: build_debug_section,
        });
        Self { metas }
    }

    pub fn metas(&self) -> &[KindMeta] {
        &self.metas
    }

    pub fn meta(&self, kind: TabKind) -> Option<&KindMeta> {
        self.metas.iter().find(|m| m.kind == kind)
    }

    /// OpenObject 管线的认领查询: 表序第一个 true 胜出 (同今 HANDLERS)。
    pub fn claim(&self, obj: &OpenObject) -> Option<&KindMeta> {
        self.metas.iter().find(|m| (m.claims)(obj))
    }
}

// ---------- 认领谓词 (纯) ----------

/// `File` 族认领 = 退役前三 handler 的并集: `.rs` ∪ `.lua` ∪ `.md`
/// (editor 管线两扩展同面板类, md 走 viewer; 判定逐字同 `claims_rust` /
/// `claims_lua` / `claims_markdown`)。
fn claims_file(obj: &OpenObject) -> bool {
    obj.kind == AssetKind::File
        && obj
            .path
            .extension()
            .is_some_and(|ext| ext == "rs" || ext == "lua" || ext == "md")
}

// ---------- 建面器 ----------

/// `.rs` / `.lua` → EditorPanel; `.md` → MdPanel (同今两 handler 类)。
fn build_file(
    spec: &TabKey,
    window: &mut Window,
    _app: &mut TerminalApp,
    cx: &mut Context<TerminalApp>,
) -> Option<Arc<dyn PanelView>> {
    let path = PathBuf::from(&spec.key);
    let ext = path.extension().and_then(|e| e.to_str()).map(|s| s.to_string()).unwrap_or_default();
    let obj = OpenObject { path, kind: AssetKind::File };
    let app = cx.weak_entity();
    if ext == "md" {
        let panel = cx.new(|cx| {
            crate::property_detail_manager::md_panel::MdPanel::new(&obj, app, window, cx)
        });
        Some(panel_handle(panel))
    } else {
        let panel = cx.new(|cx| {
            crate::property_detail_manager::editor_panel::EditorPanel::new(
                &obj, app, window, cx,
            )
        });
        Some(panel_handle(panel))
    }
}

/// LogViewer: 固定单例 (dedup 在账本, 这里只建); 句柄字段回挂同今
/// (`log_viewer_panel` 供 remove_panel 用, 3.5 由账本句柄位取代)。
fn build_log_viewer(
    _spec: &TabKey,
    window: &mut Window,
    app: &mut TerminalApp,
    cx: &mut Context<TerminalApp>,
) -> Option<Arc<dyn PanelView>> {
    let weak = cx.weak_entity();
    let panel_entity: Entity<crate::log_viewer::LogViewerPanel> =
        cx.new(|cx| crate::log_viewer::LogViewerPanel::new(weak, window, cx));
    app.log_viewer_panel = Some(panel_entity.clone());
    Some(panel_handle(panel_entity))
}

/// SolutionForm: 应用内创建表单签 (开签清陈错的副作用留在建面器, 同今)。
fn build_solution_form(
    _spec: &TabKey,
    window: &mut Window,
    app: &mut TerminalApp,
    cx: &mut Context<TerminalApp>,
) -> Option<Arc<dyn PanelView>> {
    let weak = cx.weak_entity();
    let panel_entity = cx.new(|cx| {
        crate::solution_config::SolutionConfigPanel::new(weak, window, cx)
    });
    app.sol_config_panel = Some(panel_entity.clone());
    app.sol_config_error = None; // 打开即清陈错 (错误不跨签存续, 同今)
    Some(panel_handle(panel_entity))
}

/// ConfigPanel (settings): spec.key = 面板 id; 未登记 → None (同今 no-op)。
fn build_config_panel(
    spec: &TabKey,
    _window: &mut Window,
    _app: &mut TerminalApp,
    cx: &mut Context<TerminalApp>,
) -> Option<Arc<dyn PanelView>> {
    let registered = crate::settings::panel_by_id(&spec.key)?;
    let view = (registered.factory)(registered.id, cx);
    let app = cx.weak_entity();
    let panel = cx.new(|cx| crate::settings::panel::SettingsPanel::new(registered.title, view, app, cx));
    Some(panel_handle(panel))
}

/// DebugSection: 同 `open_debug_section` 的建面段; release 模块空壳,
/// 本器随 cfg 消失 (表里也不挂该行)。
#[cfg(debug_assertions)]
fn build_debug_section(
    spec: &TabKey,
    _window: &mut Window,
    _app: &mut TerminalApp,
    cx: &mut Context<TerminalApp>,
) -> Option<Arc<dyn PanelView>> {
    let section = crate::debug::section_by_id(&spec.key)?;
    let view = (section.factory)(section.id, cx);
    let app = cx.weak_entity();
    let panel = cx.new(|cx| {
        crate::debug::panel::DebugSectionPanel::new(section.title, view, app, cx)
    });
    Some(panel_handle(panel))
}

#[cfg(not(debug_assertions))]
fn build_debug_section(
    _spec: &TabKey,
    _window: &mut Window,
    _app: &mut TerminalApp,
    _cx: &mut Context<TerminalApp>,
) -> Option<Arc<dyn PanelView>> {
    None
}

// pinned 三族: 建面 = 交回启动期实体 (align 重建场景; Console 的
// "换底"另议 —— set_center 已知问题挂账, 见 design Risks/决策 14)。

fn build_console(
    _spec: &TabKey,
    _window: &mut Window,
    app: &mut TerminalApp,
    _cx: &mut Context<TerminalApp>,
) -> Option<Arc<dyn PanelView>> {
    Some(panel_handle(app.console_surface.clone()))
}

fn build_asset_tree(
    _spec: &TabKey,
    _window: &mut Window,
    app: &mut TerminalApp,
    _cx: &mut Context<TerminalApp>,
) -> Option<Arc<dyn PanelView>> {
    Some(panel_handle(app.asset_overview.clone()))
}

fn build_missives(
    _spec: &TabKey,
    _window: &mut Window,
    app: &mut TerminalApp,
    _cx: &mut Context<TerminalApp>,
) -> Option<Arc<dyn PanelView>> {
    Some(panel_handle(app.missives_panel.clone()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn obj(path: &str, kind: AssetKind) -> OpenObject {
        OpenObject { path: PathBuf::from(path), kind }
    }

    /// 认领表与退役前 `HANDLERS` 等幂: rs/lua/md 三扩展全中, 其余全否
    /// (Dir / 无扩展 / 未知扩展 / 非 File 种)。
    #[test]
    fn file_family_claims_match_retired_handlers() {
        let reg = TabRegistry::builtin();
        for p in ["/a/b.rs", "/a/b.lua", "/a/b.md"] {
            let m = reg.claim(&obj(p, AssetKind::File));
            assert!(m.is_some_and(|m| m.kind == TabKind::File), "{p} 应被 File 族认领");
        }
        for p in ["/a/b.txt", "/a/b", "/a/b.rs.bin"] {
            assert!(reg.claim(&obj(p, AssetKind::File)).is_none(), "{p} 不认领");
        }
        assert!(reg.claim(&obj("/a/b.rs", AssetKind::Dir)).is_none());
    }

    /// 八族齐挂、槽位与 pinned 定案就位 (Console 唯一 pinned;
    /// AssetTree/Missives 在右槽; DebugSection 随 cfg 存在)。
    #[test]
    fn builtin_registers_all_eight_families() {
        let reg = TabRegistry::builtin();
        for kind in [
            TabKind::Console,
            TabKind::File,
            TabKind::DebugSection,
            TabKind::ConfigPanel,
            TabKind::LogViewer,
            TabKind::SolutionForm,
            TabKind::AssetTree,
            TabKind::Missives,
        ] {
            let m = reg.meta(kind).unwrap_or_else(|| panic!("{kind:?} 已注册"));
            match kind {
                TabKind::AssetTree | TabKind::Missives => {
                    assert_eq!(m.slot, Slot::Right, "{kind:?} 右槽")
                }
                _ => assert_eq!(m.slot, Slot::Center, "{kind:?} 中槽"),
            }
            assert_eq!(m.pinned, matches!(kind, TabKind::Console), "Console 唯一钉死");
        }
    }
}
