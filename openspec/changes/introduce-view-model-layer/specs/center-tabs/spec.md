# Spec Delta

## Purpose

把中槽(及各槽位)开签链路的归属从"TerminalApp 手抄五处"改为
**签族注册表 + 每槽 surface 对齐**的单点模型:签的**成员**判决在 view-model,
签的**次序与 active** 真相在布局树,位置与面板构造策略在 shell 侧注册表。

> 2026-12-02 修订说明:原第三条需求 "Tab bookkeeping survives tab close
> through the model" 及其场景 "Ledger self-corrects when a queued effect
> misses" 依赖"排队工单与真实布局竞态"这一前提;该前提随工单机制一并
> 取消(design.md D5/D6/D8/D20),故重写为双向对齐与现场回边的合同,
> 并新增槽位枚举与位置策略两条需求。

## MODIFIED Requirements

### Requirement: Default-open dispatch through a unified backend

中槽(及各槽位)的签 SHALL 有唯一一本账,住在 view-model 侧的槽位账本
(SlotLedger),SHALL 只回答"哪些签该在场"。**面板构造与落位策略 SHALL 由
shell 侧签族注册表决定**:每个签族在启动期登记自身、所在槽位、是否常驻
(pinned)、以及构造器。当无已登记签族认领某对象时,SHALL 不发生任何可见
变化。应用内每一次开签——文件对象、debug section、设置与配置面板、表单签
——SHALL 经此唯一入口;SHALL NOT 有任何签族维护平行的"开签加交焦"抄本。

#### Scenario: .rs file opens a viewer tab

- **WHEN** a wrapped object for `/a/proj/src/main.rs` is submitted to the
  entry
- **THEN** the ledger gains that identity, the slot surface builds the
  first claiming kind's panel, and it becomes the active tab of its slot

#### Scenario: Unclaimed object opens nothing

- **WHEN** a wrapped object for a directory or for a file no registered
  kind claims is submitted
- **THEN** the ledger does not change, no tab is created, no existing tab
  changes, and the slot looks unchanged

#### Scenario: Non-file tab families share the same entry

- **WHEN** a debug section, a settings panel, or a form tab is opened while
  the console is the only tab in the slot
- **THEN** it opens through the same ledger entry and the console remains
  the first tab, because console's kind is registered as pinned

#### Scenario: No position is decided in the model

- **WHEN** the ledger records a newly opened tab
- **THEN** it stores no index and no ordering claim; the placement comes
  from the kind's registered slot and pinned policy at alignment time

## ADDED Requirements

### Requirement: Tab identities are one namespaced model

签的身份 SHALL 在一个模型内被区分表达(文件路径、section id、配置面板 id、
表单 id 或等价物),使身份空间不可能相撞;去重语义 SHALL 由签族声明,而非
由"各自一张查找表"暗示。

#### Scenario: Equal strings from different families stay distinct

- **WHEN** a file path and a section identifier happen to be the same
  string and both are opened
- **THEN** two independent tabs exist, each deduped within its own family

#### Scenario: Dedup is per tab family

- **WHEN** an object is submitted whose identity already has an open tab in
  the same family
- **THEN** the existing tab is selected instead of a second tab being
  created

### Requirement: Slots mirror the dock placements and each has its own surface

界面槽位 SHALL 是构建期枚举,且 SHALL 与库的 `DockPlacement`
(center / left / bottom / right)逐值镜像,身份为可序列化的稳定名字
(而非每运一次就变的运行时 id)。每格 SHALL 由自己的 surface 对齐;一个槽位
的账本变更 SHALL NOT 在任何其它槽产生界面调用。签族 SHALL 声明它属于
哪一格;新开一格 SHALL 是在注册表指向一个已存在的枚举值,而非扩枚举。

#### Scenario: An unrelated slot performs no layout call

- **WHEN** the center slot's ledger changes while the left and right slots
  are untouched
- **THEN** the left and right surfaces produce an empty diff and make no
  dock call, even though their alignment routine runs

#### Scenario: Pinned kinds are not user-openable

- **WHEN** the user attempts to open a tab whose kind is registered as
  pinned
- **THEN** no second instance appears, because pinned kinds are installed
  once when the surface is built and are not part of the openable set

#### Scenario: The console tab is pinned

- **WHEN** the application has no agent session at all
- **THEN** the console tab is present, unclosable, first in its slot, and
  no bus fact can remove it

### Requirement: Layout truth flows both ways and the model stays the single ledger

签的**存在** SHALL 以模型账本为唯一真相;签的**次序与 active** SHALL 以
现场布局树为真相(模型侧 SHALL NOT 记住索引或自行声明顺序)。两条边 SHALL
都在:模型变更 → 对齐落进布局;布局自发变更(用户关闭、点选、拖拽换位、
缩放)→ 现场通知回读并对齐回模型。
由模型侧发起的移除 SHALL 同样真的关闭界面上的签,使业务层能够改变视图层。
回边 SHALL 幂等:对已不存在的条目重复报告 SHALL 静默无事。

#### Scenario: The model can close a tab the user did not touch

- **WHEN** business logic removes a tab identity from the ledger (a form
  tab closing itself after a successful create, or a session row leaving
  the projection)
- **THEN** the corresponding tab disappears from the slot on the same
  turn, without any user action and without an explicit close command

#### Scenario: A user close drops the ledger entry

- **WHEN** the user closes any family's tab with the tab strip's close
  affordance
- **THEN** the ledger drops that entry, a reopen creates a fresh tab, and
  no stale or phantom entry remains

#### Scenario: A drag reorders without being fought

- **WHEN** the user drags a tab to a new position or into another group
- **THEN** the new order is what the next alignment pass sees and respects;
  the model does not re-assert a remembered index

#### Scenario: A close reported twice is harmless

- **WHEN** the layout reports a removal for a tab the model has already
  dropped
- **THEN** nothing further happens and no error surfaces

### Requirement: Focus is handed over on a change of the active tab only

激活某签 SHALL 在同一步内把键盘与 IME 焦点一并交给该签的面板(组件在场则
交给组件的输入焦点),SHALL NOT 需要用户二次点击。该交焦 SHALL 是**翻转
触发**:仅当本槽 active 发生变化时执行一次;现场已与 active 一致时 SHALL
NOT 重复移交,以便用户在树、表单输入框或 debug 命令行中的焦点不被夺回。

#### Scenario: One step from selection to typing

- **WHEN** the user selects a session or a tab that was not active
- **THEN** that pane is active and holds keyboard focus in the same turn

#### Scenario: Existing focus elsewhere is respected

- **WHEN** focus sits in a non-tab control while an unrelated alignment
  runs and the slot's active tab has not changed
- **THEN** focus stays where the user put it
