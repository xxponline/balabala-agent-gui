# Spec Delta

## MODIFIED Requirements

### Requirement: Default-open dispatch through a unified backend

中槽(及各槽位)的签 SHALL 有唯一一本账,住在 view-model 侧的槽位账本
(SlotLedger),SHALL 只回答"哪些签该在场"。**面板构造与落位策略 SHALL 由
shell 侧签族注册表决定**:每个签族在启动期登记自身、所在槽位、是否常驻
(pinned)、以及构造器。文件对象 SHALL 经 detail-content 域受理(认领与
md/text 分派归该域),由该域经开签口落到账本;非文件族(debug section、
设置与配置面板、表单签、日志查看器)SHALL 经各自登记入口落账。当无任何
入口认领某对象时,SHALL 不发生任何可见变化。应用内每一次开签 SHALL 经此
唯一账本;SHALL NOT 有任何签族维护平行的"开签加交焦"抄本。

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

<!-- 注: 文件认领谓词（rs/lua/md）与分派已迁至 detail-content 的
     "The domain claims open intents and dispatches by file type";
     本场景保留入口层的“无认领者不开签”语义（两 spec 一致不矛盾）。 -->

## REMOVED Requirements

### Requirement: Read-only Rust viewer handler

- **Reason**: 文件查看行为迁入新 capability `detail-content`——内容数据
  主权、读取生命周期与两个 viewer 归该域统一持有，注册表只留壳策略。
- **Migration**: `detail-content` 的 "The domain claims open intents and
  dispatches by file type"（rs 分派 + 高亮 + 标题）、"Both viewers are
  read-only" 承接本需求全部行为。

### Requirement: Read-only Lua viewer handler

- **Reason**: 同 "Read-only Rust viewer handler"——rs/lua 并为一个 text
  viewer 族，随 viewer 迁入 `detail-content`。
- **Migration**: `detail-content` 的 "The domain claims open intents and
  dispatches by file type"（lua 分派）与 "Both viewers are read-only"
  承接；去重语义留守本 capability 的 "Duplicate objects are not
  reopened"。

### Requirement: Read-only markdown viewer handler

- **Reason**: markdown viewer 及其双模式迁入 `detail-content`，与内容
  状态机（loading/dirty/failed）同域。
- **Migration**: `detail-content` 的 "The domain claims open intents and
  dispatches by file type"（md 分派 + 默认渲染态）、"The markdown viewer
  toggles rendered and source in place"（双模式）、"Both viewers are
  read-only" 承接全部行为。

### Requirement: Markdown view toggle

- **Reason**: 切换钮是 markdown viewer 的内部行为，随 viewer 迁入
  `detail-content`；挂点（签栏 title_suffix）不变。
- **Migration**: `detail-content` 的 "The markdown viewer toggles rendered
  and source in place" 承接（含就地切换、模式不持久、其他签无钮三个
  场景）。
