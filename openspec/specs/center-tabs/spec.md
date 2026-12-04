# center-tabs Specification

## Purpose

Owns the center slot's tab structure and the default-open system: a single
backend entry point that receives wrapped objects from other slots, dispatches
them to registered handlers, and opens deduplicated tabs while the agent
console remains the permanent first tab.

## Requirements

### Requirement: Console is the permanent first center tab

The center slot SHALL render as a tab group whose first tab is the agent
console. The console tab SHALL NOT be closable, SHALL remain present for the
application session, and every tab opened by the default-open system SHALL be
appended after it. The center slot SHALL keep a top bar visible at all
times: while the console is the only tab it SHALL show a title bar carrying
the console's title; once at least one other tab exists the tab bar SHALL
show all tabs.

#### Scenario: Opening a tab keeps console first

- **WHEN** the default-open system opens a viewer tab
- **THEN** the tab bar shows the console tab at index 0 followed by the
  viewer tab, and the console tab has no close affordance

#### Scenario: Closing a viewer tab leaves console alone

- **WHEN** the user closes the only viewer tab
- **THEN** the console tab remains as the sole center tab, the terminal
  is displayed again, and the tab bar still shows the console tab

#### Scenario: Top bar stays visible with only the console tab

- **WHEN** the center slot holds no viewer tabs
- **THEN** the top bar is visible showing the console title, and the
  console carries no close affordance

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

### Requirement: Duplicate objects are not reopened

The backend SHALL identify open objects by their absolute path. Submitting an
object whose tab is already open SHALL NOT create a second tab; the backend
SHALL instead select the existing tab. Closing a tab SHALL remove its entry so
the same object can be opened again later.

#### Scenario: Same file twice yields one tab

- **WHEN** the user opens `/a/proj/src/main.rs`, switches to the console tab,
  then opens the same file again
- **THEN** still exactly one `main.rs` tab exists and it becomes the active
  tab

#### Scenario: Reopen after close creates a fresh tab

- **WHEN** the user closes the `main.rs` tab and later opens the same file
  again
- **THEN** a new `main.rs` tab opens

### Requirement: Read-only Rust viewer handler

The first registered handler SHALL claim files whose extension is `rs` and
open them in a read-only code editor tab titled with the file's name. The
editor SHALL display the file's contents with Rust syntax highlighting and
SHALL NOT permit modifying the buffer or saving.

#### Scenario: Viewer shows file content highlighted

- **WHEN** the user opens `/a/proj/src/main.rs` containing Rust source
- **THEN** a tab titled `main.rs` displays the file content with Rust syntax
  highlighting

#### Scenario: Viewer is read-only

- **WHEN** the user types printable characters while the viewer tab is active
- **THEN** the displayed file content is unchanged

#### Scenario: Non-rs file has no viewer

- **WHEN** the user left-clicks a `.toml` file row (neither `rs` nor `md`)
- **THEN** no viewer tab opens

### Requirement: Read-only markdown viewer handler

A registered handler SHALL claim files whose extension is `md` and open them
in a read-only viewer tab titled with the file's name. The viewer SHALL offer
two modes: a rendered view that displays the file's markdown as formatted
content, and a source view that displays the raw markdown with syntax
highlighting. The rendered view SHALL be the mode shown when the tab opens.
Neither mode SHALL permit modifying the buffer or saving.

#### Scenario: md file opens rendered

- **WHEN** the user opens `/a/proj/README.md` containing markdown source
- **THEN** a tab titled `README.md` displays the content as formatted
  markdown (headings, lists, and code blocks rendered), not as raw source

#### Scenario: Source mode shows raw markdown highlighted

- **WHEN** the user switches the open `README.md` tab to source view
- **THEN** the raw markdown source is displayed with markdown syntax
  highlighting and remains unchanged from the file on disk

#### Scenario: Viewer is read-only

- **WHEN** the user types printable characters in either mode of the viewer
- **THEN** the displayed file content is unchanged

### Requirement: Markdown view toggle

The markdown viewer tab SHALL provide a single toggle control in the center
tab bar that switches between rendered and source mode. Toggling SHALL
replace the visible representation in place without reopening the tab or
losing the tab's position. The mode SHALL NOT persist: reopening the file
(after closing its tab) SHALL start in rendered mode again.

#### Scenario: Toggle switches representation in place

- **WHEN** the user clicks the toggle control on the open `README.md` tab
- **THEN** the view switches from rendered to source (or back), the tab
  stays in place and remains active, and no second tab is created

#### Scenario: Reopen resets to rendered

- **WHEN** the user toggles `README.md` to source view, closes the tab, and
  opens the same file again
- **THEN** the new tab shows the rendered view

#### Scenario: Console and non-md tabs have no toggle

- **WHEN** the user looks at the console tab or a `.rs` viewer tab
- **THEN** no markdown toggle control is shown for that tab

### Requirement: Debug section tabs open through the section entry point

The system SHALL provide a center-tab entry point separate from the
file-object backend that accepts a debug section's id and opens the section's
panel as a new center tab appended after the console. Debug section tabs SHALL
be closable, and their dedup identity SHALL be the section id, independent of
the file-path identity used by the file-object backend.

#### Scenario: Section opens after the console

- **WHEN** a debug section is opened while only the console tab exists
- **THEN** the section tab appears at index 1 after the console and the console remains unclosable

#### Scenario: Section identity is independent of file identity

- **WHEN** a debug section whose id happens to equal an open file path is opened
- **THEN** a separate section tab is created; no file tab is focused or replaced

#### Scenario: Closing a section tab removes its dedup entry

- **WHEN** the user closes an open debug section tab and then reopens the same section
- **THEN** a fresh section tab opens rather than an error or a focus of a removed tab

#### Scenario: File backend does not claim section ids

- **WHEN** a debug section id is submitted to the file-object backend
- **THEN** no file tab opens, since the file backend only claims path-plus-kind objects

### Requirement: SolutionConfig tab opens through the add-solution entry

The left-slot add-solution entry SHALL open the SolutionConfig form as a
center slot tab through an entry point separate from the file-object
backend. Its dedup identity SHALL be a fixed form id, independent of file
paths and section ids. While a SolutionConfig tab is open, activating the
entry SHALL select it instead of opening a second one; the tab SHALL be
closable and SHALL reopen fresh after closing.

#### Scenario: Entry opens the form as a center tab

- **WHEN** the user activates the add-solution entry while the console is
  the only center tab
- **THEN** a SolutionConfig tab opens after the console and becomes active,
  and no system file picker appears

#### Scenario: Re-entry selects the single tab

- **WHEN** a SolutionConfig tab is open and the user activates the
  add-solution entry again
- **THEN** the existing SolutionConfig tab becomes active and exactly one
  SolutionConfig tab exists

#### Scenario: Closing the form reopens fresh

- **WHEN** the user closes the SolutionConfig tab and later activates the
  add-solution entry again
- **THEN** a fresh SolutionConfig tab opens

### Requirement: Read-only Lua viewer handler

A registered handler SHALL claim files whose extension is `lua` and open
them in a read-only code editor tab titled with the file's name. The
editor SHALL display the file's contents with Lua syntax highlighting
and SHALL NOT permit modifying the buffer or saving.

#### Scenario: Opening a Lua file highlights it

- **WHEN** a wrapped object for `/a/proj/src/net.lua` containing Lua
  source is submitted to the default-open backend
- **THEN** a read-only editor tab titled `net.lua` opens displaying the
  contents with Lua syntax highlighting

#### Scenario: Lua tab is read-only and deduplicated

- **WHEN** the `net.lua` tab is open and the same object is submitted
  again
- **THEN** no second tab is created, the existing tab is selected, and
  the buffer remains unmodifiable

### Requirement: Log viewer tab opens through its own entry point

The system SHALL provide a center-tab entry point for the log viewer,
separate from both the file-object backend and the debug-section entry
point, and it SHALL work in release builds. Its dedup identity SHALL be a
fixed viewer id independent of file paths and section ids. Selecting it
SHALL append the viewer after the console and activate it; while the viewer
tab is open, re-selection SHALL focus it instead of opening a second tab;
the tab SHALL be closable and SHALL reopen fresh after closing.

#### Scenario: Viewer opens after the console

- **WHEN** the log viewer entry point is selected while only the console
  tab exists
- **THEN** the viewer tab appears at index 1 after the console and becomes
  active, and the console remains unclosable

#### Scenario: Re-selection focuses the single viewer tab

- **WHEN** the viewer tab is open and its entry point is selected again
- **THEN** the existing viewer tab becomes active and exactly one viewer
  tab exists

#### Scenario: Closing the viewer allows a fresh reopen

- **WHEN** the user closes the viewer tab and later activates its entry
  point again
- **THEN** a fresh viewer tab opens rather than an error or a focus of a
  removed tab

#### Scenario: Entry point is independent of the debug-section registry

- **WHEN** a release build opens the log viewer
- **THEN** the tab opens through this entry point with no debug-section
  registry involved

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
