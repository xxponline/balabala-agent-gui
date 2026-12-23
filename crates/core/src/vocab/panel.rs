//! 面板族 / 槽位 / 打开对象 / 资产种类 —— 跨域纯数据（serde owned）。
//!
//! 迁自宿主 `src/vm/tabs.rs`（`Slot`/`TabKind`/`TabKey`）、
//! `src/view/center/mod.rs`（`OpenObject`）与 `asset-subsystem::contract`
//! （`AssetKind`）；宿主旧路径保留 re-export 缝（`TabKind`/`TabKey` 为
//! 历史名别名）。

use serde::{Deserialize, Serialize};

/// 槽位：四值直接镜像 dock 的 `DockPlacement`（center / left / bottom /
/// right）。可序列化稳定名（布局持久化写盘字段）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub enum Slot {
    Center,
    Left,
    Bottom,
    Right,
}

impl Slot {
    /// 全槽遍历（顺序固定 = 数组序）。
    pub const ALL: [Slot; 4] = [Slot::Center, Slot::Left, Slot::Bottom, Slot::Right];
}

/// 签族（面板族）：身份命名空间 + 权威源标签。
///
/// 与装配期注册的 `PanelFactory` 声明（kind/slot/pinned/claims）一对一；
/// `Console` = pinned（建槽安装 / 不可关 / 排首三重含义）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub enum PanelKind {
    File,
    DebugSection,
    ConfigPanel,
    LogViewer,
    SolutionForm,
    AssetTree,
    Missives,
    MissiveChain,
    Mcp,
    Console,
}

/// 成员键（面板标识）：`{ kind, key }` —— 不含槽位、不含句柄。
///
/// `key` = 族内身份字符串（File = 绝对路径 lossy；DebugSection/ConfigPanel
/// = 节 id；MissiveChain = 锚 id 十进制串；Console/AssetTree/Missives =
/// 固定名）。族前缀天然隔离。
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct PanelKey {
    pub kind: PanelKind,
    pub key: String,
}

impl PanelKey {
    pub fn new(kind: PanelKind, key: impl Into<String>) -> Self {
        Self {
            kind,
            key: key.into(),
        }
    }
}

/// 资产种类。
///
/// `Dir`/`File` 是普通树行；`Project`/`Module` 是模型层行。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum AssetKind {
    /// Project 行（分组头）。
    Project,
    /// Module 行（id = 模块根的绝对路径）。
    Module,
    Dir,
    File,
}

impl AssetKind {
    /// 可展开行（folder 图标 + 折叠集合兜底）：Project/Module/Dir。
    pub fn is_folder(self) -> bool {
        matches!(
            self,
            AssetKind::Project | AssetKind::Module | AssetKind::Dir
        )
    }
}

/// 待打开对象的中立封装——不含 gpui 类型，可跨插件边界。
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct OpenObject {
    /// 对象的绝对路径（去重 key = 其字符串形式）。
    pub path: std::path::PathBuf,
    /// 对象种类（Dir 在认领阶段被天然拒绝）。
    pub kind: AssetKind,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn panel_key_and_slot_serde_roundtrip() {
        let k = PanelKey::new(PanelKind::File, "/a/main.rs");
        let json = serde_json::to_string(&k).unwrap();
        assert_eq!(serde_json::from_str::<PanelKey>(&json).unwrap(), k);
        let slot = Slot::Right;
        let json = serde_json::to_string(&slot).unwrap();
        assert_eq!(serde_json::from_str::<Slot>(&json).unwrap(), slot);
    }

    #[test]
    fn open_object_serde_roundtrip_and_asset_folder() {
        let o = OpenObject {
            path: std::path::PathBuf::from("/a"),
            kind: AssetKind::Dir,
        };
        let json = serde_json::to_string(&o).unwrap();
        assert_eq!(serde_json::from_str::<OpenObject>(&json).unwrap(), o);
        assert!(AssetKind::Dir.is_folder());
        assert!(!AssetKind::File.is_folder());
    }
}
