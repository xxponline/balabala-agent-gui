# Spec Delta

## MODIFIED Requirements

### Requirement: Default-open dispatch through a unified backend

中槽(及各槽位)的签 SHALL 有唯一一本账,住在 view-model 侧的槽位账本
(SlotLedger),SHALL 只回答"哪些签该在场"。**面板构造与落位策略 SHALL 由
装配期注册的面板工厂声明决定**:每个签族在装配期由声明方(子系统或宿主)
注册其声明(kind、所在槽位、是否常驻 pinned、认领谓词)与工厂,工厂在装配
期获注端口。启动期常驻族(Console/AssetTree/Missives)SHALL 由 shell 在
启动期经已注册工厂预建并入槽,其余族 SHALL 在对齐建面时按需调工厂构造。
文件对象 SHALL 经 detail-content 域受理(认领与 md/text 分派归该域),由
该域经开签口落到账本;非文件族(debug section、设置与配置面板、表单签、
日志查看器)SHALL 经各自登记入口落账。当无任何入口认领某对象时,SHALL
不发生任何可见变化。应用内每一次开签 SHALL 经此唯一账本;SHALL NOT 有
任何签族维护平行的"开签加交焦"抄本。

#### Scenario: .rs file opens a viewer tab

- **WHEN** a file object for `/a/proj/src/main.rs` is submitted and the
  detail content domain claims it
- **THEN** the ledger gains that identity and the built viewer becomes the
  active tab of its slot

#### Scenario: Unclaimed object opens nothing

- **WHEN** a wrapped object for a directory or for a file no entry
  claims is submitted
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

#### Scenario: Boot families are prebuilt through their registered factories

- **WHEN** the application starts
- **THEN** the console, asset-tree, and missives panels are built by the
  shell at startup through their registered factories (not hand-named view
  types), installed into their slots, and seeded into the ledger, so startup
  layout and first-tab order are unchanged

#### Scenario: Unknown kind is rejected by assembly validation

- **WHEN** two families register the same kind, or a family's claim
  predicate overlaps another's
- **THEN** assembly validation fails naming the kind before the window
  opens
