//! TabsVM —— 签账本域 (task 3.2, design D8/D19/D20)。
//!
//! 分工钉死 (D8/D20):
//! - **VM 只答"该有哪些"**:per-slot `SlotLedger { members }`,不持次序、
//!   不持 active、不持句柄 (次序与 active 的真相在 `PaneTree`,句柄在壳);
//! - **开签的唯一实现 = 记一笔成员** —— 去重在这里,不再靠五张查找表;
//! - **回边只有一条** (D20):`LayoutChanged` 后壳重读 tree 调
//!   [`TabsVM::reconcile`] 对差回写 —— 摘除不在场的成员,幂等 (正向
//!   remove 触发的 `on_removed` 再写回来时集合已等,不递归);
//! - `Slot` 四值镜像库 `DockPlacement` (D19):`From` 一对一,库类型不进
//!   VM crate;将来开底槽 = 壳侧注册表加一行,枚举不动。

use indexmap::IndexSet;

/// 槽位 (D19): 四值直接镜像 `DockPlacement::Center/Left/Bottom/Right`。
///
/// 可序列化稳定名 (serde 同款纪律) —— 布局持久化那天它是要写盘的字段,
/// interned id 方案已整条反转 (D19 追加裁定)。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Slot {
    Center,
    Left,
    Bottom,
    Right,
}

impl Slot {
    /// 全槽遍历 (TabsVM 四分区的迭代基准; 顺序固定 = 数组序)。
    pub const ALL: [Slot; 4] = [Slot::Center, Slot::Left, Slot::Bottom, Slot::Right];
}

/// 签族 (D8): 身份命名空间 + 权威源标签。
///
/// 与壳侧签族注册表 (`KindMeta`) 一对一; `Console` = pinned (三重含义
/// 见 3.1 注册表注释)。变体即"今天开签链路的点名":File (editor 三 handler)
/// / DebugSection / ConfigPanel (settings) / LogViewer / SolutionForm
/// (配置签) / AssetTree / Missives / Console。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum TabKind {
    File,
    DebugSection,
    ConfigPanel,
    LogViewer,
    SolutionForm,
    AssetTree,
    Missives,
    Console,
}

/// 成员键 (D8): `{ kind, key }` —— **不含槽位、不含句柄**。
///
/// `key` = 族内身份字符串 (File = 绝对路径 lossy; DebugSection/
/// ConfigPanel = 节 id; Console/AssetTree/Missives = 固定名)。族前缀
/// 天然隔离: `File:"/a"` 与 `DebugSection:"/a"` 是两个成员。
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct TabKey {
    pub kind: TabKind,
    pub key: String,
}

impl TabKey {
    pub fn new(kind: TabKind, key: impl Into<String>) -> Self {
        Self { kind, key: key.into() }
    }
}

/// 单槽账本: 只答"该有哪些"。
#[derive(Debug, Default)]
pub struct SlotLedger {
    /// 成员集 (插入序 = 追加序; **渲染次序不在此** —— D8 归树)。
    pub members: IndexSet<TabKey>,
}

/// 签账本域: 四槽分区, 一个实体三格共订阅 (D19)。
///
/// 无关那格的唤醒重算差集为空 → 零界面动作 (D5); 代价 O(4) 纯计算,
/// 换来"同一 TabKey 不得跨槽重复"等不变量的单点执行。
#[derive(Debug, Default)]
pub struct TabsVM {
    ledgers: [SlotLedger; 4],
}

impl TabsVM {
    fn ix(slot: Slot) -> usize {
        match slot {
            Slot::Center => 0,
            Slot::Left => 1,
            Slot::Bottom => 2,
            Slot::Right => 3,
        }
    }

    pub fn ledger(&self, slot: Slot) -> &SlotLedger {
        &self.ledgers[Self::ix(slot)]
    }

    /// 记一笔成员 (开签唯一实现)。返回 `true` = 集合有变化 (壳据此
    /// notify/对齐); 族内重复开 = false; **跨槽同键被拒** (D19 不变量,
    /// 返回 false 同"无事")。
    pub fn open(&mut self, slot: Slot, key: TabKey) -> bool {
        if self.contains(&key) {
            return false;
        }
        self.ledgers[Self::ix(slot)].members.insert(key)
    }

    /// 摘一笔成员 (业务关签: 表单自关/投影脱落)。返回是否真摘掉。
    pub fn close(&mut self, key: &TabKey) -> bool {
        for l in &mut self.ledgers {
            if l.members.shift_remove(key) {
                return true;
            }
        }
        false
    }

    /// 成员在场查询 (含跨槽)。
    pub fn contains(&self, key: &TabKey) -> bool {
        self.ledgers.iter().any(|l| l.members.contains(key))
    }

    /// 某槽成员快照 (对齐环 `plan` 的输入; 顺序 = 账本插入序, 渲染序
    /// 由树决定 —— plan 的输出只含增删不含位置)。
    pub fn members(&self, slot: Slot) -> Vec<TabKey> {
        self.ledgers[Self::ix(slot)].members.iter().cloned().collect()
    }

    /// 回边对差 (D20 唯一回边): `present` = 树里实际在场的键集;
    /// 账本中**不在场**的成员被摘除 (用户点 X / zoom / 拖出槽位都汇到
    /// 这里)。正向 add 不经此 —— 建树只由账本驱动。
    ///
    /// 幂等: 同集重复对差 = false (no change), 破"remove → on_removed →
    /// 回写 → 再 remove"的递归。
    pub fn reconcile(&mut self, slot: Slot, present: &IndexSet<TabKey>) -> bool {
        let ledger = &mut self.ledgers[Self::ix(slot)];
        let before = ledger.members.len();
        ledger.members.retain(|k| present.contains(k));
        ledger.members.len() != before
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 3.2 验收面①: 族间同串不撞、族内去重、跨槽同键不重复。
    #[test]
    fn ledger_identity_rules() {
        let mut vm = TabsVM::default();
        // 族间同串 = 两个成员
        assert!(vm.open(Slot::Center, TabKey::new(TabKind::File, "/a")));
        assert!(vm.open(Slot::Right, TabKey::new(TabKind::DebugSection, "/a")));
        assert!(vm.contains(&TabKey::new(TabKind::File, "/a")));
        // 族内去重: 重复开 = false 不增成员
        assert!(!vm.open(Slot::Center, TabKey::new(TabKind::File, "/a")));
        assert_eq!(vm.ledger(Slot::Center).members.len(), 1);
        // 跨槽同键被拒 (同 TabKey 不得在不同槽重复)
        assert!(!vm.open(Slot::Left, TabKey::new(TabKind::File, "/a")));
        assert!(vm.ledger(Slot::Left).members.is_empty());
    }

    /// 3.2 验收面②: 回边幂等 + 只摘不在场者 (正向 close 触发的二次
    /// 对差不再改集合, 也不误伤在场签)。
    #[test]
    fn reconcile_is_idempotent_and_surgical() {
        let mut vm = TabsVM::default();
        let x = TabKey::new(TabKind::File, "x.rs");
        let y = TabKey::new(TabKind::File, "y.rs");
        let z = TabKey::new(TabKind::File, "z.rs");
        for k in [&x, &y, &z] {
            vm.open(Slot::Center, k.clone());
        }
        // 树里只剩 x,y (用户点了 z 的 X)
        let present: IndexSet<TabKey> = [x.clone(), y.clone()].into();
        assert!(vm.reconcile(Slot::Center, &present), "首轮摘 z = 有变化");
        assert!(!vm.reconcile(Slot::Center, &present), "同集重复对差 = 幂等");
        assert_eq!(vm.members(Slot::Center), vec![x.clone(), y]);
        // 他槽不受波及 (无关槽位差集为空 → 零界面动作的数据面前提)
        vm.open(Slot::Right, TabKey::new(TabKind::Missives, "inbox"));
        let right_present: IndexSet<TabKey> =
            [TabKey::new(TabKind::Missives, "inbox")].into();
        assert!(!vm.reconcile(Slot::Right, &right_present), "同集对差 = 零变化");
        assert_eq!(vm.ledger(Slot::Center).members.len(), 2, "center 不被右槽回边踩");
        // 业务关签走 close
        assert!(vm.close(&x));
        assert!(!vm.close(&x), "二次关 = false (关签两次无害的数据面)");
    }

    /// 槽分区与迭代基准固定 (D19: 四值全在, Bottom 空账本 ≠ 缺席)。
    #[test]
    fn slots_are_the_fixed_four() {
        let vm = TabsVM::default();
        assert_eq!(Slot::ALL.len(), 4);
        for s in Slot::ALL {
            assert!(vm.ledger(s).members.is_empty());
        }
    }
}
