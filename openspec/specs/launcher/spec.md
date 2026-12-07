# launcher Specification

## Purpose

Acts as the application's startup gate: it is the only window present before a
workspace is opened, presents the workspace history and the open/create
entries, and refuses to be skipped — closing it interrupts startup outright.

## Requirements

### Requirement: Startup opens the Launcher before any workspace

On startup the application SHALL open the Launcher window as its only window
and SHALL NOT open a workspace or construct the main window until the user
chooses one. Startup SHALL NOT automatically open the most recently used
workspace, whatever the history contains.

#### Scenario: Startup with existing history

- **WHEN** the application starts and workspace history names a valid
  workspace
- **THEN** the Launcher opens with that history available, no workspace is
  loaded, and the main window is not yet constructed

#### Scenario: Startup with no history

- **WHEN** the application starts with no stored workspace history
- **THEN** the Launcher opens with an empty history list and no workspace is
  loaded

### Requirement: Launcher presents workspace history

The Launcher SHALL list previously opened workspaces from the workspace
history, most recently opened first, and SHALL let the user choose one of
them to open.

#### Scenario: History listed most recent first

- **WHEN** the workspace history holds `/a`, then `/b`, then `/a` again
- **THEN** the Launcher lists `/a` ahead of `/b`, with no duplicate entry for
  `/a`

#### Scenario: Choosing a history entry opens that workspace

- **WHEN** the user chooses a history entry whose directory holds a valid
  workspace marker
- **THEN** that workspace opens in the main window

#### Scenario: Deleted history entry falls back to empty state

- **WHEN** the application starts and the most recent history entry names a
  directory that no longer exists
- **THEN** the Launcher opens listing that entry, and no error dialog
  appears, because no workspace was opened

(吸收自 `workspace-management` → `Startup workspace restore` 的去重合并:
"启动不自动恢复最近工作区"已有 `Startup opens the Launcher before any
workspace` 覆盖,唯"启动期历史条目失效不弹错"场景并入此条。)

### Requirement: The Launcher validates a choice before handing it off

Before opening the main window for a chosen directory — whether chosen
from history or through the directory picker — the Launcher SHALL check
that directory's marker file `.balabala.workspace.json`. A missing
directory, a missing marker, or a marker that cannot be parsed SHALL be
reported inside the Launcher as an error, SHALL leave the Launcher open
with no workspace opened, and SHALL NOT terminate the application. A
directory without a marker SHALL be offered the same creation confirmation
it would receive from the picker. A valid marker SHALL hand the directory
off: that workspace opens and its solution configuration loads.

#### Scenario: Dead history entry stays in the Launcher

- **WHEN** the user chooses a history entry whose directory no longer exists
- **THEN** the error is shown inside the Launcher, the Launcher stays open,
  and the application keeps running

#### Scenario: Unparseable marker stays in the Launcher

- **WHEN** the user chooses a directory whose `.balabala.workspace.json`
  cannot be parsed
- **THEN** the error is shown inside the Launcher, the Launcher stays open,
  and the application keeps running

#### Scenario: Marker-less directory offers creation

- **WHEN** the user chooses an existing directory that has no workspace
  marker
- **THEN** the Launcher offers to create a workspace there, and declining
  leaves the Launcher open with no workspace opened

#### Scenario: Valid workspace opens

- **WHEN** the user picks a directory containing a valid
  `.balabala.workspace.json`
- **THEN** that workspace opens and its solution configuration loads

(吸收自 `workspace-management` → `Workspace opening via directory picker`
的去重合并:选择入口从"历史条目"泛化为"历史或选择器",成功路径场景并入;
marker 校验/创建的**数据语义**由 workspace 域纯函数承担,流程合同在此不变。)

### Requirement: A workspace lost after validation aborts startup

If the directory the Launcher has already validated becomes unusable before
the main window finishes opening it — it is deleted, or its marker file is
removed or corrupted in that interval — the system SHALL show an error
dialog and exit. This is the only startup path that terminates the
application for an unusable workspace; failures the Launcher can still see
for itself are handled without leaving it.

#### Scenario: Workspace deleted during handoff

- **WHEN** the Launcher validates a directory, opens the main window, and
  that directory is deleted before the workspace load completes
- **THEN** an error dialog describes the failure and the application exits

### Requirement: Launcher offers open and create entries

The Launcher SHALL offer a means to open an existing workspace directory and
a means to create a new workspace, so that a first-time user reaches a usable
workspace without any prior history.

#### Scenario: First-run user creates a workspace

- **WHEN** a user with no history creates a workspace through the Launcher
- **THEN** the workspace is created and opened, and subsequent starts list it
  in the Launcher history

### Requirement: Closing the Launcher interrupts startup

Closing the Launcher before a workspace is chosen SHALL interrupt startup:
no workspace is opened and the application exits. The Launcher SHALL NOT be
skippable — there is no path that reaches the main window without choosing a
workspace through it.

#### Scenario: Closing the Launcher exits the application

- **WHEN** the user closes the Launcher window without choosing a workspace
- **THEN** no workspace is opened and the application process exits

#### Scenario: No path bypasses the Launcher

- **WHEN** the application is started and inspected before any choice is made
- **THEN** no workspace is open and the main window does not exist

### Requirement: No other subsystem starts during the Launcher

Until a workspace is chosen, the application SHALL NOT load services, SHALL
NOT assemble the main window layout, and SHALL NOT open a workspace. Startup
work other than presenting the Launcher is deferred to the moment a workspace
is chosen.

#### Scenario: Services are not loaded while the Launcher is open

- **WHEN** the application is sitting at the Launcher with no choice made
- **THEN** no service instance has been loaded and no workspace is open

#### Scenario: Choosing a workspace starts the rest of startup

- **WHEN** the user chooses a workspace in the Launcher
- **THEN** the main window is constructed and its startup work runs, opening
  that workspace
### Requirement: Legacy .workspaces.json migration

The legacy `.workspaces.json` SHALL be used as a one-time migration source:
its list seeds workspace history (completion recorded in the history
store). The application SHALL NOT rewrite the legacy file. Seeding SHALL
complete before the Launcher presents history.

#### Scenario: Legacy file seeds history once

- **WHEN** the application starts and an app-root `.workspaces.json` lists
  previously used workspaces
- **THEN** those paths seed the workspace history presented by the Launcher,
  and the legacy file is not rewritten

(自 `workspace-management` 迁入——legacy 源与历史均为 app 级数据(B 类,
workspace 边界外),随 P2 归 launcher 区。**注**:原文含
"`file_tree` rules SHALL be copied into workspace config" 条款与
"Legacy filter rules copied into workspace config" 场景——该行为已随
change `file-filter-prune` D9 退役(legacy 规则补拷删除,marker 残留键
被 serde 忽略,见 `src/workspace/store.rs` 模块注记),原文为陈旧漂移;
本迁入按现状行为收录,不含已退役的补拷条款。)
