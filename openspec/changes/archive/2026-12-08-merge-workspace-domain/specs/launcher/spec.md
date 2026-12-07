# Spec Delta

## MODIFIED Requirements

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

## ADDED Requirements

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
