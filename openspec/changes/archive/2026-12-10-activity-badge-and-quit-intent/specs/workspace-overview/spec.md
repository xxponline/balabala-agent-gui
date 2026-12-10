# Spec Delta

## REMOVED Requirements

### Requirement: Session item display
**Reason**: 徽章语义换源——状态点由生命周期三态（starting/running/exited）
改为活动三态（等待输入绿 / 执行中黄 / 已退出红）；其中 "starting" 与
"running" 两个徽章行为场景随新语义不复存在，整块重写而非修补。
**Migration**: 由同 delta 的 ADDED 需求「Agent item display」承接：行结构
行为（缩进、前缀名、hover 关闭按钮）原样保留，徽章条款与场景全部换新。

## ADDED Requirements

### Requirement: Agent item display

Each agent item in the solution-overview SHALL be indented under its parent
project row and SHALL display the session's prefixed name (e.g. `foo/pi-1`),
a status badge, and a close button visible on hover. The badge SHALL reflect
activity under lifecycle: red for `exited` regardless of the last observed
activity; otherwise yellow while the agent executes (a run is active —
streaming, tool calling, or compaction) and green while waiting for user
input, including a just-created session.

#### Scenario: Waiting session shows green

- **WHEN** a session is alive and its agent is waiting for user input,
  including a session just created that has not begun executing
- **THEN** the sidebar item shows the prefixed name with a green badge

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
