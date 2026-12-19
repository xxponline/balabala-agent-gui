# Design

## Context

See proposal.md — Why. Relevant current state:

- `MissiveType::Default` exists only as the serde default of `CreateReq`
  (debug structured call without `type`), the SQLite v2 column default for
  pre-type rows, and an answer-mirroring catch-all in `src/vm/answer.rs`.
- Injected tools are assembled in `src/vm/mod.rs` from
  `ask_tool::{ask_user_spec, handoff_spec}`, filtered by
  `agent_subsystem::rpc_io::filter_injected_tools` against
  `LaunchRecipe.tools` (`ToolSwitches` in `agent-subsystem::template`).
  `ask_tool::host_overrides` overwrites host-owned fields; `ask_user` writes
  `project = Null`, `handoff_to_implement` writes `project = ctx.project`.
- Row actions come from `missive_subsystem::contract::missive_actions`
  (service-owned labels, `ExecutedBy::View`, carried in the published
  snapshot). The panel (`view/panel.rs`) renders the descriptors and routes
  activation through `MissiveHost`.
- Forwarding (`missive-subsystem::forward` + `MissiveVM::begin_forward`)
  queries idle sessions of the missive's recorded `project`, asks the
  operator to pick one, injects `[交付 <id>]\n<content>` (deliver first), then
  rewrites `to` to the chosen session and completes (`new → PhaseDone`).
  `fresh_new_handoff` currently hard-checks `HandoffToImplement`.

## Goals / Non-Goals

**Goals:**

- `common` is the single free-text missive type, backward compatible with
  legacy `default`/unrecognized stored type strings.
- `common_missive` tool behaves like the other missive tools (host-owned
  identity, terminate on success, zero record on failure).
- Operator can forward or complete a `new` common missive from the panel
  row menu with the same delivery/record guarantees as handoff forwarding.

**Non-Goals:**

- No UI for finalize/delete; completion only moves `new → PhaseDone`.
- No change to `ask_questions`/`ack_questions`; they never get `转发` or
  `完成` actions.
- No schema version bump; no rewrite of existing database rows.

## Decisions

**D1 — Type rename with lenient legacy reads.**
`MissiveType::Default` → `MissiveType::Common`; serde
`#[serde(rename = "common", alias = "default")]` so old JSON still
deserializes and new serialization emits `common`. SQLite `type_to_db`
writes `"common"`; `type_from_db` maps `ask_questions`, `ack_questions`,
`handoff_to_implement` explicitly and treats every other string (`common`,
`default`, unknown legacy values) as `Common`. The v2 column default
`'default'` is left untouched — no v3 migration, old rows read as
`common`. Alternative rejected: a new variant alongside `default` (keeps a
type with no trigger alive and doubles the dispatch arms).

**D2 — Tool contract and identity.**
Tool name `common_missive`, parameters `{title, content}` (flat markdown,
raw text, not schema-checked). Description: creates a common missive for
the operator and must be used only when the user explicitly requests
creating a CommonMissive. No `prompt_snippet` / `prompt_guidelines` (same
as `handoff_to_implement`: driven by explicit user request, not model
initiative). Execution reuses `host_overrides` with
`project = ctx.project` — required because `begin_forward` resolves
candidate idle sessions from the missive's recorded project — and sets
`type = common`. Success returns a result naming the new id and
`.with_terminate()`; failures return `ToolExecResult::error` without
terminate and without storing anything (inherited from `submit_create`).

**D3 — Template tool switch.**
Add `pub common_missive: bool` to `ToolSwitches`; include it in
`injected_tool_names()` (stable order: `ask_user`,
`handoff_to_implement`, `common_missive`), in the configuration panel's
tool list and `tool_on`, in `filter_injected_tools`, and enable it in the
synthesized Default template. Existing custom templates deserialize with
the field defaulting to off (serde `#[serde(default)]` on the struct or an
explicit default impl update — keep missing-field load tolerant so old
`.balabala.agent.json` files do not fail validation).

**D4 — Row actions: 转发 and 完成.**
`contract::ACTION_COMPLETE = "complete"`, descriptor label `完成`. In
`missive_actions`: every row gets `打开`; `(HandoffToImplement | Common) &&
New` adds `转发`; `Common && New` adds `完成`. All descriptors stay
`ExecutedBy::View` — activating one sends the service no invoke message.
`转发` keeps routing through `MissiveHost::request_forward` (dialog +
delivery in the missive domain). `完成` adds `MissiveHost::request_complete`
implemented in `src/view/shell/mod.rs` by submitting `ParsedRequest::Complete`
through the existing missive op path; a failed complete is logged and
surfaced as a notice. Alternative rejected: marking `完成` as
`ExecutedBy::Service` — the missive service has no generic action-invoke
endpoint and the existing descriptor contract states activation sends no
invoke.

**D5 — Forward pipeline widening.**
The `fresh_new_handoff` predicate becomes `new && (Common |
HandoffToImplement)` (internal rename allowed, e.g. `fresh_new_forwardable`);
delivery payload (`[交付 <id>]\n<content>`), idleness checks, record
(`to` rewrite + `Complete`) are unchanged, so common missives get the same
deliver-first-record-second and zero-change-on-failure guarantees. Forward
prompt/dialog wording drops the handoff-specific word (`交接书信` →
`书信`) since it now covers both types. `Common` content is raw text, so
injecting it verbatim is well-formed; `ask_questions`/`ack_questions` stay
excluded to avoid injecting structured JSON.

**D6 — Rendering and answer mirroring.**
`detail-content` keeps one markdown branch for `common` (module renamed
`view/missive/common.rs`); unparsable typed content still falls through to
it. `vm/answer.rs` keeps `AskQuestions => AckQuestions, other => other`,
which now mirrors `Common → Common` verbatim.

**D7 — Spec deltas for renamed scenario titles.**
OpenSpec's MODIFIED does not permit renaming scenario titles, so the three
requirements whose titles carried `default` are reissued via
REMOVED + ADDED (same behavior, updated names); each REMOVED block carries
the reason and migration pointer.

## Risks / Trade-offs

- [Old binary reading new `"common"` rows errors on unknown type] →
  accepted (forward-only application); document in migration plan.
- [Collapsing unknown type strings into `common` hides corrupted data] →
  log at warn level on unrecognized stored type while reading, still report
  `common` per requirement.
- [`.balabala.agent.json` saved before this change lacks `common_missive`] →
  give the field a serde default so old configs load with the switch off.
- [Forwarding a `common` missive with no recorded project] → tool always
  records `project`; legacy rows without project keep the existing
  "no project recorded" notice path.
- [Complete action on a row whose status changed after snapshot] → the
  complete op's state machine rejects backward/duplicate transitions with
  an explicit error, surfaced as a notice; no local optimistic mutation.

## Migration Plan

- No database migration: existing rows keep their stored strings
  (`default` or unknown) and read back as `common`; new writes emit
  `common`.
- No config migration: missing `common_missive` switch loads as disabled.
- Rollback: restoring the old binary requires its `type_from_db` to tolerate
  `"common"` (it does not); acceptable for a local desktop app — revert
  both code and any rows written in the interim if a rollback is needed.
