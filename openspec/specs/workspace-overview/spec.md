# workspace-overview Specification

## Purpose

Renders the workspace's left-dock tree — solution / project / worktree /
agent rows — and the add-solution form: presentation and UI interaction
only, reaching data and actions exclusively through its injected
view-models. Row rendering, grouping, collapse, context menus and the
session-creation affordances on tree rows live here (moved from
`agent-shell`, which keeps session runtime behavior).

## Requirements

### Requirement: Agent item display

Each agent item in the solution-overview SHALL be indented under its parent
project row and SHALL display the session's display name — the custom
display name when one is set, otherwise the prefixed auto name (e.g.
`foo/pi-1`) — a status badge, and a close button visible on hover. The badge
SHALL reflect activity under lifecycle: red for `exited` regardless of the
last observed activity; otherwise yellow while the agent executes (a run is
active — streaming, tool calling, or compaction) and green while waiting for
user input, including a just-created session.

#### Scenario: Waiting session shows green

- **WHEN** a session is alive and its agent is waiting for user input,
  including a session just created that has not begun executing
- **THEN** the sidebar item shows the display name (the prefixed auto name
  when unset) with a green badge

#### Scenario: Renamed session shows the custom display name

- **WHEN** a session's display name is set to `后端重构`
- **THEN** its sidebar item shows `后端重构` in place of the prefixed auto
  name, with its badge unchanged

#### Scenario: Executing session shows yellow

- **WHEN** a session is alive and its agent is streaming, calling tools, or
  compacting
- **THEN** the sidebar item shows a yellow badge, and the badge flips back
  to green when execution ends and the session returns to waiting for input

#### Scenario: Exited session shows red

- **WHEN** a session's `pi` process ends its agent connection
- **THEN** the sidebar item switches its badge to red (`exited`), regardless
  of the activity observed before the exit, and remains in the sidebar until
  the user closes it

#### Scenario: Close button on hover

- **WHEN** the user hovers the pointer over a sidebar agent item
- **THEN** a close button (`x`) becomes visible on that item

### Requirement: Agent row rename entry
Right-clicking an agent row in the solution-overview SHALL open a context
menu offering a rename entry alongside no other entry that mutates the
session; activating it SHALL request a rename confirmation for that session
through the dialog flow without changing the active session, the session
state, or its displayed name by itself.

#### Scenario: Rename entry opens the input dialog
- **WHEN** the user right-clicks an agent row and activates the rename entry
- **THEN** the rename input dialog is requested for that session, prefilled
  with its current display name, and the session's active state and name are
  unchanged until the dialog is confirmed

#### Scenario: Right-click does not select the session
- **WHEN** the user right-clicks an agent row that is not the active session
- **THEN** the active session and the main pane are unchanged


### Requirement: Project session creation via the template picker

The system SHALL offer session creation through a project row's context menu
with a single session entry. Activating it SHALL open the agent template
picker; confirming a template SHALL create a session in that project with that
template's recipe, named by the agent session service, displayed as
`<project>/pi-N`, driving an embedded `pi` process, and made the active
session. The project row SHALL NOT render a session-creation button.

#### Scenario: First session

- **WHEN** the user right-clicks an empty project `foo` rooted at
  `/Users/me/code/foo`, activates the session entry, and confirms Default in
  the picker
- **THEN** a new item labelled `foo/pi-1` appears indented under the project,
  the main pane shows that session's output area, and the session's `pi`
  process runs with cwd `/Users/me/code/foo`

#### Scenario: Multiple sessions

- **WHEN** the user activates the project's session entry twice in a row and
  confirms a template each time
- **THEN** the sidebar contains `foo/pi-1` and `foo/pi-2`, and `foo/pi-2` is
  the active session shown in the main pane

#### Scenario: Independent counters per project

- **WHEN** the user creates one agent in project `foo` and one agent in
  project `bar`
- **THEN** the sidebar shows both `foo/pi-1` and `bar/pi-1` as separate items

#### Scenario: No button remains where the project block is

- **WHEN** the user expands a project that already has agent sessions
- **THEN** the block renders its agent rows and no session-creation button,
  and starting another session goes through the project row's menu

#### Scenario: No project renders no button

- **WHEN** the workspace has zero projects
- **THEN** no `[+ agent]` button is rendered anywhere in the sidebar, and
  with no project row there is also no project session entry to activate

#### Scenario: Project session entry opens the template picker

- **WHEN** the user right-clicks a project row and activates its session entry
- **THEN** the template picker opens and no session is created until a
  template is confirmed
### Requirement: Worktree session creation via the template picker

The system SHALL offer session creation for a worktree through that worktree
row's context menu with the same single session entry as a project row.
Confirming a template in the picker SHALL create a session rooted at that
worktree's path using the template's recipe, displayed as `<worktree>/pi-N`
indented under the worktree row and made active. The row SHALL NOT render a
session-creation button.

#### Scenario: First session in a worktree

- **WHEN** the user right-clicks the worktree row `feat-x`, which has no
  sessions, activates its session entry, and confirms Default in the picker
- **THEN** an item labelled `feat-x/pi-1` appears indented under the
  worktree row `feat-x`, and the session's `pi` process runs with cwd
  `/Users/me/ws/.balabala.worktrees/feat-x`

#### Scenario: Counters are independent per container

- **WHEN** the user creates one session in project `foo` and one session
  in its worktree `feat-x`
- **THEN** the sidebar shows `foo/pi-1` under the project row and
  `feat-x/pi-1` under the worktree row as separate items

#### Scenario: Worktree session renders under its worktree row

- **WHEN** a session exists with a root equal to a registered worktree
  path while the owning project also has its own sessions
- **THEN** the worktree's session renders beneath the worktree row, not
  among the project-level agent rows

#### Scenario: Project block precedes worktree blocks

- **WHEN** a project has agent sessions and one or more worktree rows with
  agent sessions
- **THEN** the project's agent rows render immediately after the project row,
  and each worktree row with its agent rows renders after the project block

#### Scenario: Empty worktree layer renders no button

- **WHEN** the workspace has a project with an empty worktree layer
- **THEN** no worktree row renders, so no worktree-level session entry exists,
  while the project row's own session entry remains available
### Requirement: Project row and session selection focus model

The center slot SHALL render as a tab group whose content is the active tab;
the console tab SHALL always render the currently selected agent session.
Clicking an agent item in the solution-overview SHALL switch to the console
tab, display that session, and make it the recipient of keyboard input.
Clicking a project row SHALL switch only that row's expanded state and SHALL
NOT switch the active tab.

#### Scenario: Click sidebar item switches active session

- **WHEN** the user clicks sidebar item `bar/pi-1` while `foo/pi-1` is active
- **THEN** the console tab becomes the active tab rendering `bar/pi-1`,
  subsequent keystrokes are sent to `bar/pi-1`, and the status bar shows
  bar's project root path followed by `— pi-1 [Running]`

#### Scenario: Click sidebar item returns from a viewer tab

- **WHEN** the user views `main.rs` in a viewer tab and then clicks sidebar
  item `foo/pi-1`
- **THEN** the center slot switches back to the console tab, which renders
  `foo/pi-1`, and keystrokes are delivered to that session

#### Scenario: Click project row does not switch main pane

- **WHEN** the user clicks a project row while an agent of a different
  project is active
- **THEN** the active tab continues to display what it displayed before, and
  only the clicked project row's expansion state changes

#### Scenario: Active session visual emphasis

- **WHEN** a session is active
- **THEN** its sidebar item is visually highlighted, and the console tab
  shows a highlighted border or status bar indicating which session is
  displayed


### Requirement: Project row collapse toggle

Each project row SHALL expose a collapse toggle that hides or reveals its
agent rows. Toggling SHALL NOT change the active session, SHALL NOT switch
the active tab, and SHALL NOT steal keyboard focus from the current pane.

#### Scenario: Collapsed project hides its agents

- **WHEN** the user collapses a project row that lists two agent items
- **THEN** the two agent items are hidden while the project row remains
  visible

#### Scenario: Toggle preserves active session

- **WHEN** the user collapses the project owning the active session
- **THEN** the main pane still renders that session and keystrokes still
  reach it


### Requirement: Solution rows group their projects

Each solution SHALL render as a row above its projects in the
solution-overview, and rows SHALL be ordered by their position in the
solution configuration. Within a solution, project rows SHALL follow the
order of the solution's path list.

#### Scenario: Solution row sits above its project

- **WHEN** the workspace has one `simple` solution at `/Users/me/code/foo`
  resolving to project `foo`
- **THEN** a solution row renders directly above the project row `foo`

#### Scenario: Multiple solutions order by configuration

- **WHEN** the solutions file lists two solutions
- **THEN** their rows appear in the same order as the file lists them

#### Scenario: Projects follow the path list order

- **WHEN** a solution lists its project paths in the order `ui`, `ui-kit`,
  `api`
- **THEN** its project rows render in that same order beneath the solution
  row

### Requirement: Solution row identity and label

A solution row SHALL be labelled with the solution's name and its type
marker — `name · simple` — and its identity SHALL be the solution's name in
a namespace distinct from any path-based row identity, so a solution and its
projects never collide as tree entries. A solution and a project may carry
the same display text without colliding.

#### Scenario: Type marker distinguishes the twin rows

- **WHEN** a solution named `web` with projects `ui` and `ui-kit` is
  rendered
- **THEN** the solution row's label `web · simple` carries a type marker the
  project rows do not, while the project rows read `ui` and `ui-kit`

#### Scenario: Label carries the solution name

- **WHEN** a `simple` solution named `web` resolving to projects `ui` and
  `ui-kit` is rendered
- **THEN** the solution row's label is derived from `web`, not from any of
  the project paths

#### Scenario: Solution and project rows are distinct entries

- **WHEN** a solution named `foo` and its project `foo` are both rendered
- **THEN** they occupy separate rows with distinct identities, and neither
  shadows the other's selection, expansion, or menu
### Requirement: Solution row collapse toggle

Each solution row SHALL toggle the visibility of its projects (and their
agent rows) when clicked. Toggling SHALL NOT change the active session,
SHALL NOT switch the active tab, and SHALL NOT steal keyboard focus from the
current pane. Collapse state SHALL be held per solution in the view and SHALL
NOT be persisted across restarts.

#### Scenario: Collapsed solution hides its projects

- **WHEN** the user collapses a solution row whose projects list agent items
- **THEN** those project and agent rows are hidden while the solution row
  remains visible

#### Scenario: Toggle preserves active session

- **WHEN** the user collapses the solution owning the active session
- **THEN** the main pane still renders that session and keystrokes still
  reach it

#### Scenario: Collapse state does not survive restart

- **WHEN** the user collapses a solution row and restarts the application
- **THEN** the solution row is expanded again after the workspace opens


### Requirement: Solution row context menu offers declared actions

Right-clicking a solution row SHALL open a context menu whose entries are
the actions the solution service declared for that node, built from the
snapshot without contacting the service. The set a solution declares SHALL
be a single configuration entry, declared as executed by the view:
activating it SHALL open that solution's configuration tab and SHALL send
the service no invoke message. The solution row SHALL have no
default-open behavior on left click beyond the collapse toggle.

#### Scenario: Menu comes from the service's declarations

- **WHEN** the user right-clicks a solution row
- **THEN** a menu lists exactly the actions the service declared for that
  node, with the service's labels, and no message is sent to build it

#### Scenario: Configuration entry opens the tab and messages nothing

- **WHEN** the user activates the configuration entry of a solution row
- **THEN** that solution's configuration tab opens or gains focus, and the
  solution service receives no invoke message for the activation

#### Scenario: No configuration toggle entries remain in the menu

- **WHEN** the user right-clicks a solution row whose flags are currently
  enabled
- **THEN** the menu carries no checked per-flag toggle entries and activating
  any entry writes nothing by itself

#### Scenario: Left click toggles rather than opens

- **WHEN** the user left-clicks a solution row
- **THEN** its collapse state toggles and no tab, viewer, or external
  program is opened

### Requirement: Project and worktree row path actions

Right-clicking a project row or a worktree row SHALL list, after its existing
entries, a copy-path entry and a reveal-in-file-manager entry, both declared
view-executed. Activating copy-path SHALL write the row's absolute path to the
clipboard; activating reveal SHALL locate that path in the system file manager.
Neither entry SHALL send the service an invoke message. Solution and agent rows
SHALL NOT carry these entries.

#### Scenario: Menu lists both path entries

- **WHEN** the user right-clicks a project row or a worktree row
- **THEN** the menu lists its existing entries followed by 「复制路径」 and
  「在 Finder 显示」, built from the snapshot with no message sent to the service

#### Scenario: Copy path writes the row's absolute path

- **WHEN** the user activates 「复制路径」 on project row `foo` rooted at
  `/Users/me/code/foo`
- **THEN** the clipboard holds `/Users/me/code/foo`

#### Scenario: Copy path on a worktree writes the worktree path

- **WHEN** the user activates 「复制路径」 on worktree row `feat-x` at
  `/Users/me/ws/.balabala.worktrees/feat-x`
- **THEN** the clipboard holds `/Users/me/ws/.balabala.worktrees/feat-x`

#### Scenario: Reveal locates the row's path in the file manager

- **WHEN** the user activates 「在 Finder 显示」 on a project or worktree row
- **THEN** the system file manager opens with that row's directory selected,
  matching the behavior of the asset tree's entry of the same label

#### Scenario: Path entries send no invoke message

- **WHEN** the user activates either path entry on a project or worktree row
- **THEN** the workspace service receives no invoke message and no action
  notice is raised

#### Scenario: Solution and agent rows carry no path entries

- **WHEN** the user right-clicks a solution row or an agent row
- **THEN** its menu carries no copy-path or reveal entry
