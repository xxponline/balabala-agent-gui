# Design

## Context

See proposal.md — Why. Current forward candidate lookup lives in
`missive-subsystem/src/vm/mod.rs` (`begin_forward` → `land_forward_agents`):
it reads the missive's `project`, refuses when absent, and calls
`AgentServicePort::query_agents` with `AgentFilter { project: Some(p), idle:
Some(true) }`. `AgentInfo` (core contract) carries only `{ id, name }`, where
`id` is `composite_id(working_dir, name)`. A session's owning project lives in
`SessionLocation::project` and can differ from `working_dir` for worktree
sessions, so the project cannot be recovered reliably from the composite id.
Delivery validation in `forward.rs` performs no project check, so cross-project
delivery already works once the candidate is chosen.

## Goals / Non-Goals

**Goals:**
- Common missives can list and forward to any idle agent across projects.
- Candidates know their owning project for display/order decisions.
- Handoff forwarding behavior is untouched.

**Non-Goals:**
- Changing delivery-time re-validation (fresh idle, injection channel,
  record-after-delivery).
- Reordering handoff candidates or changing handoff labels.
- Changing the agent query filter API beyond the added `AgentInfo` field.

## Decisions

### D1: Carry owning project on `AgentInfo` (route B)

Add `project: Option<String>` to `AgentInfo`, populated from
`h.location.project` in `AgentService::core_query`. The missive domain
compares it against the missive's recorded project.

- Alternative A: two queries (global idle + project-scoped idle) and set
  difference by id — no contract change, but a session created between the two
  queries could be mislabeled, and only the working directory is available for
  display (wrong for worktrees). Rejected in favor of exact project identity.
- `project: Option<String>` keeps backward compatibility for deserialized
  payloads and lets non-session callers leave it `None`.

### D2: Common skips project filtering and the project-missing refusal

For `MissiveType::Common`, `begin_forward` queries with `project: None,
idle: Some(true)` and does not bail out when the missive has no recorded
project. For `HandoffToImplement`, the existing project requirement and
query filter stay identical. The missive type is read from the same snapshot
entry as the project.

### D3: Label extension and stable reordering in `land_forward_agents`

When a source project is recorded:
- same project → `label = name`, ordered first;
- other project → `label = "{name} — {project_path}"`, where `project_path`
  is the recorded project id with the `project://` prefix stripped, ordered
  after.

Ordering is a stable partition of the returned list, preserving the original
relative order inside each group. With no recorded project, no label
extension and no reordering (all plain names, original order). A candidate
with no owning project is treated as other-project whenever a source project
exists.

The empty-list notice for common becomes project-neutral (e.g. "当前没有空闲
会话，无法转发。"); the handoff path keeps its project-specific notice.

### D4: Spec deltas in `agent-common-missive` only

`agent-handoff` wording already scopes project-filtered candidate listing to
handoff missives, and its delivery/invalid-target requirements are unchanged,
so no delta is needed there.

## Risks / Trade-offs

- [Display-only mismatch] A candidate's project is judged from the path
  prefix; if `project://<path>` formatting ever diverges from the stored
  project id, extension/ordering degrades to "treat as other-project". →
  Compare full project id strings, and strip the prefix only for the display
  text.
- [`AgentInfo` is a shared serde struct] Adding a field touches all
  construction sites. → Only two exist (`core_query` and one service test);
  compile errors will surface any others.
