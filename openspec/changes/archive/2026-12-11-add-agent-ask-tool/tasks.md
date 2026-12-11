# Tasks

## 1. Tool surface and executor (host side)

- [x] 1.1 Add the session-identity composite builder and rebuild-compare
      matcher (`<project_root>` + unit separator + `<name>`; routing
      rebuilds candidates from `SessionInfo`, splitting only for display)
      and verify with unit tests: two roots sharing a basename yield
      distinct composites, the matcher finds exactly the owning session, a
      separator inside the root still matches, display split round-trips.
- [x] 1.2 Add the `ask_user` `ToolSpec` (name, description,
      `{title, content}` JSON schema, `prompt_snippet`/`prompt_guidelines`
      carrying the batching guidance) and verify with a test that the name
      passes `reserved_tool_name`, the schema requires both fields, and
      the guidance states coupled-vs-independent question batching.
- [x] 1.3 Implement the executor (shape-validate → build `CreateReq` with
      composite agent sender, `user:"operator"` recipient, no predecessor →
      `OpCall` with a deadline → outcome mapping: success text names the
      missive id and the wait and carries `terminate`; failures are error
      results with the `OpError` text and no `terminate`) and verify with
      tests against a spawned missive service: success stores exactly one
      `new` chain-head missive; unbound workspace returns an error naming
      `no workspace bound` with nothing stored; a stopped service returns
      an error promptly instead of hanging.

## 2. Spawn path and bootstrap wiring

- [x] 2.1 Reorder `Domains::bootstrap` so the missive service spawns
      before the agent session factory, and make the production factory
      capture the missive `ActorRef` clone; verify
      `cargo test -p balabala-agent-gui` passes (existing bootstrap and
      service tests unchanged).
- [x] 2.2 Add `RpcSessionIo::spawn_with_bridge(cwd, injection)` that runs
      `prepare_launch`, spawns via `RpcSession::spawn_with_env`, and holds
      the `LaunchBridge` for the session lifetime (plain `spawn` keeps its
      no-tools behavior for existing callers); verify with an
      agent-service test using the stub-pi argv/env dump: child argv
      carries `-e <bridge file>`, env carries
      `PI_SHELL_TOOL_BRIDGE_ADDR`/`PI_SHELL_TOOL_BRIDGE_TOKEN`, and
      dropping the io stops accepting bridge connections.
- [x] 2.3 Wire the production factory: build the `ask_user` injection from
      1.2/1.3, route session creation through `spawn_with_bridge`, and
      surface bridge-preparation failure as the existing `Err(String)`
      create failure; verify `cargo build -p balabala-agent-gui` compiles
      the cfg(not(test)) factory and `cargo test -p agent-service` stays
      green.

## 3. Answer flow (host port)

- [x] 3.1 Add the `AnswerPort` seam and inject it into `DetailDomain` at
      bootstrap (QueueOpener pattern, inert test stub by default); verify
      with a detail-content test that the domain dispatches
      `(missive id, answer text)` through the port without touching held
      content.
- [x] 3.2 Implement delivery: resolve the question's sender by
      rebuild-compare, take the injection channel from the
      factory-registered outbox (composite → `FeedbackSink`; registered at
      session creation because `Attach` is a mount-time one-shot rejected
      while the console pairing is alive), inject
      `feedback_message(question_id, text)` as a `prompt` with
      `streamingBehavior: "followUp"` (15s, RequireSuccess); verify with
      stub tests: a live session's sink receives exactly
      `[反馈 <id>] <answer>` with followUp, and an outbox miss or send
      failure yields a delivery-failed outcome with **no missive
      operation sent** (question still `new`).
- [x] 3.3 Implement the record sequence and the dead path: after
      successful delivery run `Complete(question)` → `Create(answer,
      prev=question, title "Re: <question title>")` → `Complete(answer)`;
      an unknown or exited sender skips delivery, records anyway, and
      pushes the red-bar notice naming the session; verify with tests: the
      full sequence leaves question and answer both `PhaseDone` with the
      predecessor link and swapped from/to, and the exited-sender test
      asserts no send attempt, records present, and a notice containing
      the session name and 未送达.

## 4. Chain viewer answer box (detail-content)

- [x] 4.1 Render the answer box in the chain viewer when the held chain
      contains a `new` missive (absent otherwise) with single-flight
      submit disable; verify with view tests (existing chain_viewer
      `TestAppContext` pattern): a `new` member shows the box, a
      `PhaseDone`-only chain shows none, and a second submit while one is
      in flight dispatches nothing.
- [x] 4.2 On submit dispatch `(id, text)` through the port leaving held
      content unchanged; on success fetch the chain fresh so the answer
      member renders and the box disappears; on failure show an error
      naming the reason and keep the box text; verify with domain/view
      tests: content unchanged at dispatch, success replaces the chain and
      removes the box, failure shows the reason with text preserved.
- [x] 4.3 Pin the read-only amendment: typing in the answer box never
      modifies the displayed chain; verify with a test that types into the
      box and asserts the held chain and its display are unchanged (MODIFIED
      requirement scenarios).

## 5. Integration checks

- [x] 5.1 End-to-end host test: a question created through the executor
      appears in the published missive snapshot the panel reads, and the
      full answer flow (deliver → record → fresh chain read) moves it to
      the finished side with the answer member in the chain; verify the
      test passes against a real missive service with stub sessions and
      commander.
- [x] 5.2 Full regression: `cargo test --workspace` green and
      `cargo clippy --workspace --all-targets` reports no new warnings
      (the print lint gate stays denied).

## Workflow follow-up

- Archive the change after the project's review requirements are satisfied.
- Verify the archived result.
