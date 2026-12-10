//! TabsVM —— 签账本域 (task 3.2, design D8/D19/D20)。
//!
//! change `retire-router-vml` 3.4 (D5 归位): 住主 crate —— 消费方
//! `crate::vm::tabs::*`, 断言/行为零改写。
//!
//! 分工钉死 (D8/D20):
//! - **VM 只答"该有哪些"**:per-slot `SlotLedger { members }`,不持次序、
//!   不持 active、不持句柄 (次序与 active 的真相在 `PaneTree`,句柄在壳);
//! - **开签的唯一实现 = 记一笔成员** —— 去重在这里,不再靠五张查找表;
//! - **回边只有一条** (D20):`LayoutChanged` 后壳重读 tree 调
//!   [`TabsVM::reconcile`] 对差回写 —— 摘除不在场的成员, 幂等
//!   (历史防 remove→回写递归的解; D20 后回边唯一, 幂等保留);
//! - `Slot` 四值镜像库 `DockPlacement` (D19):`From` 一对一,库类型不进
//!   VM crate;将来开底槽 = 壳侧注册表加一行,枚举不动。

// 归位面读口 (Slot::ALL/Bottom、TabsVM::ledger、apply_to_site) 的
// 壳侧消费方未接 —— 原 vml lib 掩蔽, 归位后显形; 语义保真留待接线,
// 死读告警豁免 (change retire-router-vml 3.4)。
#![allow(dead_code)]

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
/// (配置签) / AssetTree / Missives / MissiveChain (书信链详情签, id 直开)
/// / Console。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum TabKind {
    File,
    DebugSection,
    ConfigPanel,
    LogViewer,
    SolutionForm,
    AssetTree,
    Missives,
    MissiveChain,
    Console,
}

/// 成员键 (D8): `{ kind, key }` —— **不含槽位、不含句柄**。
///
/// `key` = 族内身份字符串 (File = 绝对路径 lossy; DebugSection/
/// ConfigPanel = 节 id; MissiveChain = 锚 id 十进制串; Console/AssetTree/
/// Missives = 固定名)。族前缀天然隔离: `File:"/a"` 与 `DebugSection:"/a"`
/// 是两个成员, `MissiveChain:"42"` 与 `File:"42"` 亦然。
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
    /// 幂等: 同集重复对差 = false (no change) —— 历史 "remove → 回写 →
    /// 再 remove" 递归坑的解; D20 后回边唯一, 幂等保留。
    pub fn reconcile(&mut self, slot: Slot, present: &[TabKey]) -> bool {
        let ledger = &mut self.ledgers[Self::ix(slot)];
        let before = ledger.members.len();
        ledger.members.retain(|k| present.contains(k));
        ledger.members.len() != before
    }
}

/// 对齐编辑 (D21 三): `plan` 的输出, dumb `apply` 的输入。
///
/// **Remove 先于 Add**(同键重开 = 先摘再插, 不与尾插位次打架);
/// 两侧各自按序: Remove 按现场序、Add 按账本序 —— 位次真相在树,
/// 这里只出"增删", 永不出"放哪" (D8: 位置不在 VM)。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TabEdit {
    Remove(TabKey),
    Add(TabKey),
}

/// 纯对齐判决 (D21b: plan 零 window 零 gpui): 账本 vs 现场成员集 →
/// 最小编辑列。现场传参是**键列表**(壳从 `PaneTree` 读出并经 site 映射
/// 翻译; 树上认不出的野签不在列表内, 天然不碰 —— 左槽固定面板同律)。
pub fn plan(members: &[TabKey], present: &[TabKey]) -> Vec<TabEdit> {
    let mut edits = Vec::new();
    for p in present {
        if !members.contains(p) {
            edits.push(TabEdit::Remove(p.clone()));
        }
    }
    for m in members {
        if !present.contains(m) {
            edits.push(TabEdit::Add(m.clone()));
        }
    }
    edits
}

/// `plan` 结果对现场的语义作用 (纯, 供性质测试与壳对账): Remove 摘除、
/// Add 尾插。返回作用后的现场集。
pub fn apply_to_site(present: &[TabKey], edits: &[TabEdit]) -> Vec<TabKey> {
    let mut site: Vec<TabKey> = present.to_vec();
    for e in edits {
        match e {
            TabEdit::Remove(k) => site.retain(|p| p != k),
            TabEdit::Add(k) => {
                if !site.contains(k) {
                    site.push(k.clone());
                }
            }
        }
    }
    site
}

#[cfg(test)]
mod tests {
    use super::*;

    /// add-missive-chain-detail spec: Chain identity is namespaced from
    /// file paths —— 族前缀隔离: 同串不同族 = 两个成员 (MissiveChain:"42"
    /// ≠ File:"42"); 同族同键仍去重。
    #[test]
    fn chain_key_is_namespaced_from_file_key() {
        let mut vm = TabsVM::default();
        assert!(vm.open(Slot::Center, TabKey::new(TabKind::File, "42")));
        assert!(
            vm.open(Slot::Center, TabKey::new(TabKind::MissiveChain, "42")),
            "同串不同族必须是两个成员"
        );
        assert_eq!(vm.members(Slot::Center).len(), 2);
        assert!(
            !vm.open(Slot::Center, TabKey::new(TabKind::MissiveChain, "42")),
            "同族同键仍去重"
        );
    }

    /// 3.3 验收面①: 现场已一致 → plan == [] (零 dock 调用的判据)。
    #[test]
    fn plan_is_empty_when_aligned() {
        let m = vec![TabKey::new(TabKind::Console, "main"), TabKey::new(TabKind::File, "a.rs")];
        assert_eq!(plan(&m, &m), vec![]);
        assert_eq!(plan(&[], &[]), vec![]);
    }

    /// 3.3 验收面②: `align(align(x)) == align(x)` —— 对 (members,
    /// apply_to_site(present, plan)) 再 plan 恒空 (收敛不动点)。
    #[test]
    fn plan_converges_to_a_fixed_point() {
        let members: Vec<TabKey> = ["a", "b", "c"]
            .iter()
            .map(|k| TabKey::new(TabKind::File, *k))
            .collect();
        for present_seed in [
            vec![],
            vec![TabKey::new(TabKind::File, "x")],
            members.clone(),
            vec![TabKey::new(TabKind::File, "b"), TabKey::new(TabKind::File, "zz")],
        ] {
            let once = plan(&members, &present_seed);
            let site1 = apply_to_site(&present_seed, &once);
            let twice = plan(&members, &site1);
            assert!(twice.is_empty(), "二次对齐必须不动: seed={present_seed:?} got={twice:?}");
            // 收敛终点 = 账本**集**; 顺序归现场 (存活者保位 + 尾插),
            // 树才是次序真相 (D8) —— 这里按集合比。
            let mut got = site1.clone();
            got.sort_by(|a, b| a.kind.cmp(&b.kind).then(a.key.cmp(&b.key)));
            let mut want = members.clone();
            want.sort_by(|a, b| a.kind.cmp(&b.kind).then(a.key.cmp(&b.key)));
            assert_eq!(got, want, "收敛终点 = 账本集");
        }
    }

    /// 增删次序纪律: Remove 全在 Add 前; Add 按账本序 (尾插稳定性)。
    #[test]
    fn edits_remove_then_add_in_ledger_order() {
        let a = TabKey::new(TabKind::File, "a");
        let b = TabKey::new(TabKind::File, "b");
        let stale = TabKey::new(TabKind::File, "old1");
        let stale2 = TabKey::new(TabKind::File, "old2");
        let edits = plan(&[a.clone(), b.clone()], &[stale.clone(), a.clone(), stale2.clone()]);
        assert_eq!(
            edits,
            vec![
                TabEdit::Remove(stale),
                TabEdit::Remove(stale2),
                TabEdit::Add(b.clone()),
            ]
        );
    }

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
        let present = vec![x.clone(), y.clone()];
        assert!(vm.reconcile(Slot::Center, &present), "首轮摘 z = 有变化");
        assert!(!vm.reconcile(Slot::Center, &present), "同集重复对差 = 幂等");
        assert_eq!(vm.members(Slot::Center), vec![x.clone(), y]);
        // 他槽不受波及 (无关槽位差集为空 → 零界面动作的数据面前提)
        vm.open(Slot::Right, TabKey::new(TabKind::Missives, "inbox"));
        let right_present = vec![TabKey::new(TabKind::Missives, "inbox")];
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
