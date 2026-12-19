# Proposal

## Why

`MissiveType::Default` is a type with no business trigger: no injected tool
creates it, so it survives only as the debug entry's fallback and as a legacy
label for untyped rows. Meanwhile agents can hand implementation work to the
operator (`handoff_to_implement`) or ask structured questions
(`ask_questions`), but have no free-text letter to send the operator. This
change turns the leftover `default` type into a real one — `common` — gives it
a tool, and lets the operator act on a common missive from the right-hand
panel: forward it to an idle agent or complete it directly.

## What Changes

- Rename `MissiveType::Default` to `MissiveType::Common` (wire name `common`,
  serde alias `default`). Legacy rows whose stored type is `default` — or any
  unrecognized type string — are read as `common`; new writes store `common`.
  Content stays raw text (no schema check), the chain viewer keeps the
  markdown rendering branch (renamed `common`), and the answer to a common
  question mirrors the type verbatim.
- Add an injected agent tool `common_missive` taking `{title, content}` whose
  model-visible description states it is used only when the user explicitly
  asks to create a CommonMissive. A successful call creates one `common`
  missive from the calling session to the operator with the session's project
  recorded, then ends the turn (`terminate`) so the session idles awaiting the
  operator. Failures store nothing, name the reason, and leave the turn to
  the model.
- Add the `common_missive` switch to the agent template tool switches
  (`ToolSwitches`), enabled by default in the Default template, wired through
  the template configuration panel, the injected-tool filter, and the
  `--tools` allowlist.
- Missive rows declare two actions for `common` rows in `new` status: the
  existing `转发` descriptor (also still on `handoff_to_implement` `new` rows)
  and a new `完成` descriptor. `完成` submits a `complete` operation from the
  view's host seam. `转发` widens the forward pipeline's type check to accept
  `common` (still requiring `new`) and reuses the same delivery and record
  path (`[交付 <id>]` prefix, recipient rewritten to the chosen session,
  `new → PhaseDone`).

## Capabilities

### New Capabilities

- `agent-common-missive`: the `common_missive` tool in agent sessions — its
  model-visible declaration, one-missive-per-call recording, terminate-on-
  success semantics, and the panel's `转发` / `完成` actions on common rows.

### Modified Capabilities

- `missive-subsystem`: the missive type vocabulary (`default` → `common` with
  legacy fallback), content validation by type, and the published row action
  descriptors (`转发` on common new rows, new `完成` on common new rows).
- `agent-ask`: the answer-mirroring rule for free-text questions names the
  `common` type; answering a common question records a verbatim `common`
  answer.
- `detail-content`: the per-type rendering branch formerly called `default`
  is now `common`; unparsable or unknown typed content still falls through to
  it as markdown.
- `agent-templates`: tool switches cover the third injected tool
  `common_missive`; the synthesized Default template enables it; the
  injected manifest filter and `--tools` allowlist include it.
- `missive-view`: the row context menu mirrors the widened action
  descriptors (a `common` `new` row offers `打开`/`转发`/`完成`), and
  activating `完成` submits a complete operation through the host seam.

## Impact

- `crates/missive-subsystem`: `contract.rs` (`MissiveType`, action
  descriptors), `content.rs`, `store/sqlite.rs` (type mapping + legacy read),
  `forward.rs` (type predicate + wording), `view/panel.rs` and `MissiveHost`
  (`request_complete`), `vm` (complete entry).
- `crates/detail-content-subsystem`: missive rendering branch rename and
  dispatch, testkit fixtures.
- `crates/agent-subsystem`: `template.rs` (`ToolSwitches`), configuration
  panel tool list, `rpc_io.rs::filter_injected_tools`.
- `src/vm/ask_tool.rs`: `common_missive` spec + executor; `src/vm/mod.rs`:
  candidate manifest; `src/view/shell/mod.rs`: host seam for completing.
- `src/vm/answer.rs`: mirrors the renamed type.
- Specs: new `agent-common-missive`; deltas for `missive-subsystem`,
  `agent-ask`, `detail-content`, `agent-templates`, `missive-view`.
