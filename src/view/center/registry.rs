//! 签族注册表 (task 3.1, design D8/D19; specs/center-tabs)。
//!
//! 取代旧打开系统的 `HANDLERS` 静态表 (目录已随 3.9 退役): **九族一条 `KindMeta`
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

use gpui::gpui_kit::{AppContext, Window};

use crate::vm::tabs::{Slot, TabKey, TabKind};

use crate::view::center::surface::{BuiltPanel, TabSurface};
use crate::view::center::OpenObject;
use asset_subsystem::contract::AssetKind;

/// 建面器: 由账本成员键还原面板 (task 3.4 定型: 在 surface 的上下文里
/// 跑 —— 实体创建走 surface 的 `Context`, 启动期常驻实体从 `TabSurface::boot`
/// 取; **不摸 TerminalApp 的 lease** —— D18 审计门"align 内不得
/// app.update", 面板宿主需要的 weak 句柄是构造期存好的)。
/// 返回 `None` = 建不出 (id 未登记 / 扩展名不在族内), 调用方按"无事"
/// 处理 —— 与今天"未认领 no-op"同语义。
pub type Builder = fn(
    &mut TabSurface,
    &TabKey,
    &mut Window,
    &mut gpui::gpui_kit::Context<TabSurface>,
) -> Option<BuiltPanel>;

/// 认领谓词 (纯函数): OpenObject 管线用; 非对象管线 (id 直开) 恒 false。
pub type Claims = fn(&OpenObject) -> bool;

/// 一族签的全部静态知识 (D8)。
pub struct KindMeta {
    pub kind: TabKind,
    /// 槽位是**签族的属性**, 不是独立轴 (D8) —— 开签方无从指定落点,
    /// 用户拖拽改的是树, 账本与对齐都不插手。
    pub slot: Slot,
    /// 钉死族 (三重含义见模块头) —— 当前只有 Console。
    /// (D19: 建槽仍走 shell::build, 此位的运行期消费随签序冒烟销。)
    #[allow(dead_code)]
    pub pinned: bool,
    pub claims: Claims,
    pub build: Builder,
}

/// 实体字段版注册表 (构造期 `builtin` 装九族)。
pub struct TabRegistry {
    metas: Vec<KindMeta>,
}

impl TabRegistry {
    /// 九族全表。**认领顺序与退役前的 `HANDLERS` 一致** (rust → lua → md
    /// 现并为一族 `File`, 族内按扩展名分支建面, 判定逐字同今); 其余族的
    /// 表内顺序只影响 `metas()` 枚举, 不影响行为 (各族互不认领)。
    pub fn builtin() -> Self {
        // mut 只为 debug 行的 push 存在 — release 无该语句
        #[cfg_attr(not(debug_assertions), allow(unused_mut))]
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
            KindMeta {
                // add-missive-chain-detail D6: id 直开族 (DebugSection 同款
                // —— 不经 OpenObject 认领), 中槽可关。
                kind: TabKind::MissiveChain,
                slot: Slot::Center,
                pinned: false,
                claims: |_| false,
                build: build_missive_chain,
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

    /// 全表枚举 (D19 构建期按表产出 surface 的读口; 接线批消费)。
    #[allow(dead_code)]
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

/// `File` 族认领 —— **委托 detail-content 的认领门**（决议 #4: 一份知识
/// 一处收口 —— `rs`/`lua`/`md` 谓词只住 `detail_content_subsystem::claim_file`，
/// 本函数只剩 `File` 种门面）。
fn claims_file(obj: &OpenObject) -> bool {
    obj.kind == AssetKind::File && detail_content_subsystem::claim_file(&obj.path).is_some()
}

// ---------- 建面器 ----------

/// typed 摘除闭包三件套 (见 surface 模块头"typed 墙")。
fn built<P: gpui::gpui_kit::component::dock::Panel + 'static>(panel: gpui::gpui_kit::Entity<P>) -> BuiltPanel {
    BuiltPanel::of(panel)
}

/// 分派建面（决议 #4: 分派纯函数归 detail-content —— registry 只借它）：
/// `md` → `MdView`、`rs`/`lua` → `PureTextView`；构造期**零读盘**（内容
/// 经 `DetailDomain` 快照落地 —— task 3.1/3.2）。
fn build_file(
    this: &mut TabSurface,
    spec: &TabKey,
    window: &mut Window,
    cx: &mut gpui::gpui_kit::Context<TabSurface>,
) -> Option<BuiltPanel> {
    let path = PathBuf::from(&spec.key);
    let view = detail_content_subsystem::claim_file(&path)?;
    let detail = this
        .handles
        .detail
        .clone()
        .expect("装配期注入 detail 句柄 (spec R2; 两态同注入)");
    match view {
        detail_content_subsystem::FileViewKind::Markdown => {
            let panel = cx.new(|cx| {
                detail_content_subsystem::view::md::MdView::new(path, detail, window, cx)
            });
            Some(built(panel))
        }
        detail_content_subsystem::FileViewKind::Text => {
            let panel = cx.new(|cx| {
                detail_content_subsystem::view::text::PureTextView::new(path, detail, window, cx)
            });
            Some(built(panel))
        }
    }
}

/// LogViewer: 固定单例 (dedup 在账本; 句柄字段已随 3.5 退役, site 表
/// 就是句柄位)。
fn build_log_viewer(
    this: &mut TabSurface,
    _spec: &TabKey,
    window: &mut Window,
    cx: &mut gpui::gpui_kit::Context<TabSurface>,
) -> Option<BuiltPanel> {
    let app = this.app.clone();
    let panel_entity =
        cx.new(|cx| crate::view::log_viewer::LogViewerPanel::new(app, window, cx));
    Some(built(panel_entity))
}

/// SolutionForm: 应用内表单签 ("打开即清陈错"上移到开签入口
/// `open_solution_config_tab` —— 建面器不再需要实体通道)。
///
/// change solution-config-panel 4.3: 读 `spec.key` 分派模式 — 以
/// `SOLUTION_NODE_PREFIX` 开头 = edit 签 (key = 节点 id 逐字, D2);
/// 否则 = create 表单 (固定 key)。**建面器而非调用方解模式**。
fn build_solution_form(
    this: &mut TabSurface,
    spec: &TabKey,
    window: &mut Window,
    cx: &mut gpui::gpui_kit::Context<TabSurface>,
) -> Option<BuiltPanel> {
    let app = this.app.clone();
    let handles = this.handles.clone();
    let host = crate::view::shell::AppWorkspaceHost::new(app, handles);
    let panel_entity = cx.new(|cx| {
        // change workspace-view-crate-move 3.2: host 注入 (design D4 —
        // AppWorkspaceHost 一载体两 trait, 落 src/shell)。
        if spec.key.starts_with(workspace_subsystem::contract::SOLUTION_NODE_PREFIX) {
            crate::view::solution_config::SolutionConfigPanel::new_for_solution(
                spec.key.clone(),
                host,
                window,
                cx,
            )
        } else {
            crate::view::solution_config::SolutionConfigPanel::new(host, window, cx)
        }
    });
    Some(built(panel_entity))
}

/// ConfigPanel (settings): spec.key = 面板 id; 未登记 → None (同今 no-op)。
fn build_config_panel(
    this: &mut TabSurface,
    spec: &TabKey,
    _window: &mut Window,
    cx: &mut gpui::gpui_kit::Context<TabSurface>,
) -> Option<BuiltPanel> {
    let registered = crate::view::settings::panel_by_id(&spec.key)?;
    let view = (registered.factory)(registered.id, cx, this.app.clone(), &this.handles);
    let app = this.app.clone();
    let panel = cx.new(|cx| {
        crate::view::settings::panel::SettingsPanel::new(registered.title, view, app, cx)
    });
    Some(built(panel))
}

/// DebugSection: 同 `open_debug_section` 的建面段; 仅 debug 编译 —
/// release 表里不挂该行, 建面器也整支不编 (无消费方)。
#[cfg(debug_assertions)]
fn build_debug_section(
    this: &mut TabSurface,
    spec: &TabKey,
    _window: &mut Window,
    cx: &mut gpui::gpui_kit::Context<TabSurface>,
) -> Option<BuiltPanel> {
    let section = crate::view::debug::section_by_id(&spec.key)?;
    let view = (section.factory)(section.id, cx, this.app.clone(), &this.handles);
    let app = this.app.clone();
    let panel = cx.new(|cx| {
        crate::view::debug::panel::DebugSectionPanel::new(section.title, view, app, cx)
    });
    Some(built(panel))
}

/// MissiveChain: spec.key = 锚 id 十进制串; id 直开 (不经 OpenObject
/// 认领)。构造期零取链 —— 链经 `DetailDomain` 快照落地 (task 3.1 同纪律)。
fn build_missive_chain(
    this: &mut TabSurface,
    spec: &TabKey,
    window: &mut Window,
    cx: &mut gpui::gpui_kit::Context<TabSurface>,
) -> Option<BuiltPanel> {
    let anchor: i64 = spec.key.parse().ok()?;
    let detail = this
        .handles
        .detail
        .clone()
        .expect("装配期注入 detail 句柄 (spec R2; 两态同注入)");
    let panel = cx.new(|cx| {
        detail_content_subsystem::view::missive::MissiveChainView::new(anchor, detail, window, cx)
    });
    Some(built(panel))
}

// pinned/boot 三族: 建面 = 交回启动期实体 (surface 构造期存好的 boot
// 句柄; 换底后的 console 由 rebind 重绑, build 不参与)。

fn build_console(
    this: &mut TabSurface,
    _spec: &TabKey,
    _window: &mut Window,
    _cx: &mut gpui::gpui_kit::Context<TabSurface>,
) -> Option<BuiltPanel> {
    Some(built(this.boot.console.clone()))
}

fn build_asset_tree(
    this: &mut TabSurface,
    _spec: &TabKey,
    _window: &mut Window,
    _cx: &mut gpui::gpui_kit::Context<TabSurface>,
) -> Option<BuiltPanel> {
    Some(built(this.boot.asset.clone()))
}

fn build_missives(
    this: &mut TabSurface,
    _spec: &TabKey,
    _window: &mut Window,
    _cx: &mut gpui::gpui_kit::Context<TabSurface>,
) -> Option<BuiltPanel> {
    Some(built(this.boot.missives.clone()))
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

    /// 九族齐挂、槽位与 pinned 定案就位 (Console 唯一 pinned;
    /// AssetTree/Missives 在右槽; MissiveChain 中槽; DebugSection 随 cfg
    /// 存在)。
    #[test]
    fn builtin_registers_all_families() {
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
            TabKind::MissiveChain,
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

    /// MissiveChain 是 id 直开族 (claims 恒 false —— 不经 OpenObject)。
    #[test]
    fn missive_chain_family_is_id_direct() {
        let reg = TabRegistry::builtin();
        let m = reg.meta(TabKind::MissiveChain).expect("已注册");
        assert!(!(m.claims)(&obj("/a/42", AssetKind::File)), "不经认领管线");
        assert_eq!(m.slot, Slot::Center, "中槽");
        assert!(!m.pinned, "可关");
    }
}
