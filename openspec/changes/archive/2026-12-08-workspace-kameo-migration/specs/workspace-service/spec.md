# Spec Delta

## MODIFIED Requirements

### Requirement: Git operations complete out of band and report by action id

Because git subprocesses exceed the request deadline, the service SHALL
acknowledge a pull, push, worktree create, worktree delete, worktree sync,
or project sync invoke immediately — the accepted reply settles the
request/reply exchange at once — and run the tracked-clean gate and the
git work off the service's sequential message-handling path. On completion
the service SHALL publish an outcome notification carrying the action id,
the status observed for each repository the run examined, and, on failure,
the refusal or failure reason; the notification SHALL NOT depend on the
original request/reply exchange, which is already settled. The outcome
SHALL surface as a notice naming the action, including gate refusals
discovered during the background run.

#### Scenario: Slow pull does not time out the invoke

- **WHEN** the user invokes pull and the network operation runs longer than
  the request deadline
- **THEN** the invoke is acknowledged immediately, the service keeps
  processing other messages while it runs, and no late-reply failure is
  recorded

#### Scenario: Failed push surfaces its reason

- **WHEN** a background push is rejected by the remote
- **THEN** a notice appears naming the push action with the rejection
  reason, and no repository state changed

#### Scenario: Tracked changes refuse out of band

- **WHEN** the user invokes pull on a project with uncommitted tracked
  changes and the background tracked-clean check finds them
- **THEN** the invoke is acknowledged immediately, a failure notice naming
  the pull action arrives once the check completes, and the repository is
  untouched

#### Scenario: Worktree creation completes out of band

- **WHEN** the user creates a worktree for a git-managed project and the
  git worktree add runs long
- **THEN** the invoke is acknowledged immediately, the worktree appears in
  the snapshot with a change notification once the add completes, and other
  messages are processed while it runs

### Requirement: Git work does not delay other services

System git subprocesses SHALL NOT run on the service's message-handling
execution flow: the work SHALL be handed off so that messages for other
services continue to be processed while a git command runs. A git command
against a repository with hundreds of thousands of files in flight SHALL
NOT delay a message sent to another service by more than normal handler
latency.

#### Scenario: Another service stays responsive during a large-repo status

- **WHEN** the tracked-clean check of a large repository is in flight
- **THEN** messages sent to other services are processed with normal
  handler latency, agent output keeps flowing, and the layer's timers keep
  firing while the check runs

#### Scenario: Snapshot assembly does not hold the handler thread

- **WHEN** a snapshot is produced for a workspace whose projects need git
  worktree listing
- **THEN** messages to other services are processed while the listing
  runs, and the listing result still reaches the snapshot that requested it

（措辞改道注记：两条需求的机制绑定词随整对迁移换面——"request timeout /
driver's sequential dispatch path / original request correlation" →
"request deadline / accepted reply / request/reply exchange"；"the layer's
handler thread" → "the service's message-handling execution flow"。行为
合同逐字保留：即答、后台完成、action_id 归因、完成通知不依赖已结清的回执、
不阻塞他人。lua-language-service 迁移同款先例。）

## ADDED Requirements

### Requirement: Workspace open is one bounded operation

Opening a workspace SHALL be a single bounded operation from the caller's
perspective: one open request carries the chosen directory through marker
validation and solution loading to either a published workspace snapshot or
a named failure. The caller SHALL own the operation's deadline; when no
outcome arrives before it, the pending open SHALL be dropped and the user
SHALL see the open named as failed. When a newer open supersedes an
in-flight one, only the newest target SHALL take effect — a stale outcome
SHALL NOT overwrite the newer attempt's state, raise a dialog, or publish a
snapshot. A failed open SHALL NOT publish partial workspace state, and a
failed reload SHALL leave the previously open workspace untouched.

#### Scenario: Two opens settle on the latest target

- **WHEN** a second workspace open starts while the first is still in
  flight
- **THEN** the outcome of the first open is discarded without a dialog or
  snapshot, and the workspace that lands is the second target

#### Scenario: Open deadline names the failure

- **WHEN** an open produces no outcome before the caller's deadline
- **THEN** the pending open is dropped, no workspace is published, and the
  failure surface names the open operation

#### Scenario: Marker failure aborts the same operation

- **WHEN** the chosen directory's marker is missing or corrupt
- **THEN** the single open operation ends in the marker failure — the
  error surface describes it and no workspace opens — with no separate
  validation round-trip visible to the caller

#### Scenario: Failed reload keeps the previous workspace

- **WHEN** a reload of the open workspace fails
- **THEN** the previously open workspace and its published state remain
  intact, and the failure is surfaced without partial replacement