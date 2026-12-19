# Tasks

## 1. Rename Default to Common with legacy compatibility

- [x] 1.1 Rename `MissiveType::Default` to `MissiveType::Common` in `crates/missive-subsystem/src/contract.rs` with wire name `common` and serde `alias = "default"`, updating `Display` and docs; verify contract tests: `"common"` round-trips, legacy `"default"` deserializes to `Common`, a `CreateReq` without `type` yields `Common`.
- [x] 1.2 Update `crates/missive-subsystem/src/content.rs` arms so `Common` and `HandoffToImplement` are raw-text (no schema); verify content tests: arbitrary text validates under `Common`, `content_spec(Common)` is none.
- [x] 1.3 Update `crates/missive-subsystem/src/store/sqlite.rs`: `type_to_db` writes `common`; `type_from_db` maps `common`, `default`, and any unrecognized string to `Common` (warn-log on unknown); verify store tests: legacy row stored as `type = 'default'` and a row with an unknown type string both read as `Common`, newly written rows store `common`.
- [x] 1.4 Rename the `detail-content` rendering branch `view/missive/default.rs` to `common.rs` and update dispatch plus testkit fixtures; verify rendering tests: a `common` member renders markdown, unparsable typed content falls back to the common branch.

## 2. Row actions, forward widening, and direct complete

- [x] 2.1 In `crates/missive-subsystem/src/contract.rs` add `ACTION_COMPLETE = "complete"` and its view-executed `完成` descriptor; change `missive_actions` so `转发` appears on `new` `handoff_to_implement` and `common` rows and `完成` on `new` `common` rows; verify tests cover the full label matrix across types and statuses and that every descriptor is view-executed.
- [x] 2.2 In `crates/missive-subsystem/src/forward.rs` widen the fresh-read predicate to `new` and (`Common` or `HandoffToImplement`) and generalize forward wording off `交接书信`; verify tests: a `new` common missive forwards with `[交付 <id>]` + content verbatim and records recipient + `PhaseDone`, failed forward leaves it `new` unchanged, and `ask_questions`/`ack_questions` are rejected by the fresh read.
- [x] 2.3 Add `MissiveHost::request_complete(&self, missive_id, cx)` in `crates/missive-subsystem/src/view/panel.rs`, route `ACTION_COMPLETE` in the row context menu, implement the seam in `src/view/shell/mod.rs` to submit `ParsedRequest::Complete` through the missive op path (failure logged and shown as a notice), and generalize the `MissiveVM::begin_forward` notice/dialog wording; verify panel tests: `new` common row menu offers 打开/转发/完成, other rows omit 完成, activating 完成 invokes the seam, and a VM/app test moves a `new` common missive to `PhaseDone`.
- [x] 2.4 In `crates/missive-subsystem/src/vm/answer.rs` update the renamed variant arms; verify the answer test records a `common` answer with the submitted text verbatim.

## 3. Template tool switch

- [x] 3.1 Add `common_missive: bool` to `ToolSwitches` in `crates/agent-subsystem/src/template.rs` (serde-default so old `.balabala.agent.json` files load with it off), include it in `injected_tool_names`, enable it in the synthesized Default template, add it to `rpc_io.rs::filter_injected_tools`, and add it to the Agent Templates configuration panel's tool list and `tool_on`; verify tests: eleven-switch round-trip, legacy config loading without the field, Default's recipe enables it, and disabled templates drop it from both the allowlist and the injected manifest.

## 4. common_missive tool

- [x] 4.1 In `src/vm/ask_tool.rs` add `COMMON_MISSIVE = "common_missive"`, `common_spec()` (`{title, content}`, description restricting use to explicit CommonMissive requests, no prompt snippet/guidelines), executor dispatch, and `execute_common` (host-overridden identity, `type = common`, `project = ctx.project`, success names id + `terminate`, failure names reason + no terminate + stores nothing); verify tests mirror the handoff suite: spec shape, one recorded missive with all fields, terminate on success, zero records and no terminate on failure, prompt error on stopped service.
- [x] 4.2 Add `common_spec()` to the candidate manifest in `src/vm/mod.rs` so the template switch filters it; verify the spawn/bridge test asserts an enabling template's session declares `common_missive` and a disabling template omits it.

## 5. Integration checks

- [x] 5.1 Add an integration test flowing template → tool creation → published row actions → complete/forward: a `common_missive` call yields a `new` `common` row carrying 转发 and 完成, completing it moves it to the finished side, and forwarding another to an idle session injects `[交付 <id>]` plus content verbatim and records `PhaseDone`; verify the test passes.
- [x] 5.2 Verify `cargo test --workspace` passes and `openspec validate add-common-missive --strict` is clean.

## Workflow follow-up

- Archive the change after implementation and review are complete.
