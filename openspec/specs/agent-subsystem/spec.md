# agent-subsystem Specification

## Purpose

Owns the in-process agent session service's contract: how sessions are
created and named within their container, plus the lifecycle control and
projection surface the GUI drives. Session runtime rendering stays in
`agent-shell`; tree-row affordances and row display stay in
`workspace-overview`.

## Requirements

### Requirement: Per-container session naming

On create, the agent session service SHALL assign the session an
auto-incrementing name `pi-N` within its root container — a project root
and each worktree root are distinct containers — with N starting at 1 and
never reused within a container, yielding the display name
`<root-last-segment>/pi-N`.

#### Scenario: First session in a project

- **WHEN** a session is created for project root `/Users/me/code/foo`
- **THEN** the session is named `foo/pi-1`

#### Scenario: Counters are independent per container

- **WHEN** one session is created for project `foo` and one for its
  worktree `feat-x`
- **THEN** each root counts on its own, so the two sessions are named
  `foo/pi-1` and `feat-x/pi-1`

#### Scenario: Counter is never reused after close

- **WHEN** all sessions rooted at `/p3` are closed and a new session is
  then created for that same root
- **THEN** the new session is named `p3/pi-2`, not `p3/pi-1`

### Requirement: Session display name is independent of identity
每个会话 SHALL 持有一个可选的显示名，未设置时展示名回落为自动分配名 `<root-last-segment>/pi-N`；显示名 SHALL NOT 参与也不得改变会话的复合身份（`composite_id(root, name)`）、自动名本身或书信/提问/交接路由。显示名 SHALL 随会话投影送达 GUI，且随会话生命周期存在（会话关闭即消失）。

#### Scenario: Unset display name falls back to the auto name

- **WHEN** 会话创建后未被重命名
- **THEN** 投影与展示面的显示名为该会话的自动名（如 `foo/pi-1`）

#### Scenario: Renaming changes only the displayed label

- **WHEN** 会话的显示名被设为 `后端重构`
- **THEN** 展示面显示 `后端重构`，而会话的复合身份与自动名逐字不变，既有书信与提问的发送方身份仍能匹配该会话

#### Scenario: Display name lives with the session

- **WHEN** 会话被关闭
- **THEN** 其显示名一并消失，不在后续会话上复用

### Requirement: Renaming a session is confirmed through an input dialog
服务 SHALL 提供会话重命名入口：针对存在且未处于退出态的会话发起文本输入弹框，预填当前展示名；确认且文本去空白后非空时 SHALL 更新显示名并发布投影，确认且文本为空时 SHALL 清除自定义显示名（回落自动名），取消或超时 SHALL 保持显示名与会话状态不变。针对不存在会话的重命名请求 SHALL 被拒绝且不发起弹框。

#### Scenario: Confirming sets the display name
- **WHEN** 用户确认重命名弹框并提交 `后端重构`
- **THEN** 会话显示名变为 `后端重构`，随投影送达各展示面

#### Scenario: Confirming an empty text clears the custom name
- **WHEN** 用户清空重命名弹框的输入并确认
- **THEN** 自定义显示名被清除，展示名回落为该会话的自动名

#### Scenario: Cancelling or timing out leaves the name unchanged
- **WHEN** 用户在重命名弹框上取消，或弹框超时无人操作
- **THEN** 会话显示名、会话状态与投影均保持不变

#### Scenario: Unknown session is rejected
- **WHEN** 重命名请求点名一个不存在的会话
- **THEN** 请求被拒绝，不发起任何弹框

### Requirement: Idle sessions of a project are queryable
The service SHALL answer a query naming a project node id and an idle flag with the sessions whose recorded owning project is that project and whose state is idle — running and not busy. Sessions created at that project's root or at any of its worktrees belong to that project. Each match SHALL be identified by its opaque composite identity, the same string its missives use as sender id, together with its display name (the custom display name when set, otherwise the auto name). Sessions of other projects, or starting, exited, or busy sessions, SHALL NOT appear. Answering the query SHALL NOT disturb the sessions.

#### Scenario: Only idle sessions of the named project match

- **WHEN** a query names project `project:///p` while `/p` holds one idle session, one busy session, and one exited session, and `/q` holds one idle session
- **THEN** exactly the one idle session of `/p` is returned, identified by its composite identity and display name

#### Scenario: Worktree sessions of the same project match

- **WHEN** a query names project `project:///p` while `/p` holds one idle session created at the project root, a session created at the project's worktree `/p/.balabala.worktrees/feat` is idle, and `/q` holds one idle session
- **THEN** the idle session of `/p` and the idle session created at its worktree are returned, and the idle session of `/q` is not

#### Scenario: A forwarded-to identity routes like a sender identity

- **WHEN** a returned composite identity is later used to address that session
- **THEN** it matches the session the same way a missive sender id does

#### Scenario: Renamed session reports its display name

- **WHEN** a query matches a session whose display name was set to `后端重构`
- **THEN** that session is returned with its unchanged composite identity and the display name `后端重构`

#### Scenario: The query is read-only

- **WHEN** the query is answered
- **THEN** no session changes state and no session control operation is triggered

### Requirement: Sessions record their location at creation
On create, the service SHALL record each session's location — solution identity when created from a workspace entry, owning project node id, optional worktree path, and working directory — and SHALL carry it in the session projection for the session's lifetime. Closing the session SHALL discard it. The recorded location SHALL NOT alter the session's composite identity.

#### Scenario: Session created at a project root
- **WHEN** a session is created from project `project:///p` under solution `solution://s` with no worktree
- **THEN** the projection shows solution `solution://s`, project `project:///p`, no worktree, and the project root as its working directory

#### Scenario: Session created at a worktree
- **WHEN** a session is created from worktree `/p/.balabala.worktrees/feat` of project `project:///p` under solution `solution://s`
- **THEN** the projection shows solution `solution://s`, project `project:///p`, worktree `/p/.balabala.worktrees/feat`, and that worktree path as its working directory

#### Scenario: Session created without workspace context
- **WHEN** a session is created for root `/p` without solution or worktree information
- **THEN** the projection shows project `project:///p`, no solution, no worktree, and `/p` as its working directory

#### Scenario: Location travels with session lifetime
- **WHEN** the session is closed
- **THEN** its recorded location disappears with it and is not reused by later sessions
