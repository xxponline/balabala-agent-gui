# Tasks

## 1. AgentInfo carries owning project

- [x] 1.1 Add `project: Option<String>` to `AgentInfo` in
  `crates/core/src/contract/agent.rs` and populate it from
  `h.location.project` in `AgentService::core_query`
  (`crates/agent-subsystem/src/service.rs`); update existing `AgentInfo`
  construction sites; verify `cargo test -p agent-subsystem query_agents`
  compiles and passes
- [x] 1.2 Extend the agent-subsystem query tests to assert `project` is
  reported for a project-root session, a worktree session of the same project,
  and a session of another project; verify `cargo test -p agent-subsystem
  query_agents` passes

## 2. Common forward candidate lookup and presentation

- [x] 2.1 In `missive-subsystem/src/vm/mod.rs` `begin_forward`, read the
  missive type alongside project: for `Common` skip the project-missing
  refusal and query `AgentFilter { project: None, idle: Some(true) }`, leaving
  `HandoffToImplement` behavior unchanged; verify with vm tests that a common
  missive with no recorded project still opens the selection dialog while a
  handoff missive with no recorded project still shows the info notice
- [x] 2.2 In `land_forward_agents`, implement design D3: extended label
  `显示名 — 项目路径` for other-project candidates, stable partition placing
  same-project candidates first, no extension/reorder when no project is
  recorded, and project-neutral empty-list notice for common; verify with vm
  tests covering same-project-first ordering, label extension, and the
  no-project case
- [x] 2.3 Update existing missive-subsystem forward tests whose expectations
  change and run `cargo test -p missive-subsystem` to confirm all pass

## 3. Integration verification

- [x] 3.1 Run the workspace test suite for touched crates
  (`cargo test -p agent-subsystem -p missive-subsystem`) and
  `openspec validate relax-common-missive-forward --strict`; verify handoff
  forwarding tests still pass unchanged

## Workflow follow-up

- Archive the change after implementation is reviewed.
