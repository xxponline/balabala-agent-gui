# Proposal

## Why

A common missive is free-text handed by the operator to an agent; the operator
may want any idle agent to pick it up, not only agents of the project recorded
on the missive. Today forwarding a `common` missive reuses the handoff rule —
candidate agents are restricted to the recorded project, and a missive with no
recorded project is refused outright — which needlessly blocks cross-project
forwarding.

## What Changes

- Forwarding a `common` missive resolves **any idle agent** through the agent
  service, regardless of the missive's recorded project; a common missive with
  no recorded project is no longer refused and still lists all idle agents.
- Candidate agent info carries its owning project so the missive domain can
  tell whether an agent belongs to the missive's project.
- In the common forward selection dialog, candidates from other projects get
  their project path appended to the visible label; same-project candidates
  keep the plain display name. Candidates are stably reordered so
  same-project agents come first, other-project agents after.
- The empty-candidate notice for a common missive no longer claims "该项目下".
- Unchanged: `handoff_to_implement` forwarding still restricts candidates to
  the recorded owning project; delivery-time re-validation (fresh idle target,
  injection channel, record-after-delivery) is identical for both types.

## Capabilities

### New Capabilities

### Modified Capabilities

- `agent-common-missive`: the forward-candidate requirement changes from "an
  idle agent session of the project recorded on it" to "any idle agent
  session", with display extension and ordering for other-project candidates.

## Impact

- `crates/core/src/contract/agent.rs`: `AgentInfo` gains an owning-project
  field.
- `crates/agent-subsystem/src/service.rs`: agent query fills the new field.
- `crates/missive-subsystem/src/vm/mod.rs`: common forward candidate query,
  label extension/ordering, empty-list notice.
- Tests in `agent-subsystem` and `missive-subsystem`.
