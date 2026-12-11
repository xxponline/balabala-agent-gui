# Design

## Context

- The missive service already provides everything the loop needs on the
  record side: `CreateReq`/`CompleteReq` verbs behind `OpCall` (embedded
  oneshot receipt), server-enforced chain invariants (predecessor must be
  `PhaseDone`, linear chains), and published snapshots that reach the panel
  (see specs/agent-ask for the required behavior).
- pi-shell-rs at the pinned rev `76022e5` ships the host tool bridge:
  `ToolInjection { tools, executor }` → `prepare_launch()` →
  `RpcSession::spawn_with_env(bin, args, cwd, env)` with `bridge.ts`
  embedded at compile time; each tool call runs on its own bridge thread
  and may block. It also ships the feedback convention
  (`[反馈 <id>] <body>` prompt with `streamingBehavior: "followUp"`).
  Upstream's `gpui_agent/window.rs` and `message_box.rs` (`test_wait`) are
  the reference wirings. **The GUI uses none of it**: `RpcSessionIo::spawn`
  calls `RpcSession::spawn(bin, &[], cwd)` with no `-e`, no bridge env.
- Assembly order in `Domains::bootstrap` (`src/vm/mod.rs`): the agent
  service (and its `SessionFactory = Fn(String, PathBuf)`) is spawned
  before the missive service, so the factory cannot currently reach
  `missive_actor`.
- Routing facts: the sessions projection is `SessionInfo { id, name,
  project_root, status, busy }`; the console's attach flow yields
  `AttachOk { rpc_actor, commander, probe }`. The chain viewer is
  domain-owned read-only content (detail-content spec) with no input.
- Existing narrow-host patterns to imitate: `MissiveHost` (panel → app),
  `QueueOpener` (detail open intents), `push_notice` red bar.

## Goals / Non-Goals

**Goals:**

- Wire the ask→answer loop end to end with **no new dependencies**.
- Keep the panel a pure queue and chain content domain-owned: the viewer
  expresses intent, the host performs operations.
- One source of truth for "unanswered": the missive's `new` status.

**Non-Goals:**

- Arrival attention (auto-opening the panel) — 挂账 in
  `Docs/pending-decisions.md` until notice-system lands.
- Auto-chaining a session's follow-up question onto its previous answer
  (v1 asking events are chain heads).
- Inbox pickup of undelivered answers by a later session.
- pi-shell-rs wait-file machinery (`<session>.wait.json`) and console
  input gating while waiting.

## Decisions

### D1 — Ask = create + terminate; no wait files

The executor creates the missive and returns
`ToolExecResult::ok(...).with_terminate()`: the tool result names the id
and states the wait, the agent loop issues no further model request, and
the session goes idle. Alternatives considered: (A) a blocking executor
that holds the call in flight until answered — rejected: in-flight calls
die with the bridge connection, restart leaves a dangling call, and the
record plus an in-flight call would be two truths; (C) fire-and-forget —
rejected: the missive state machine becomes decoration. The full wait-file
variant of (B) is skipped because this GUI neither resumes sessions nor
gates console input — `deliver`'s core is the single prompt injection, so
the missive status alone carries the waiting state.

### D2 — Tool surface: `ask_user(title, content)`, content carries the list

One missive per calling event; the content body holds the (possibly
multiple) questions as a numbered list, per the model guidance shipped in
`prompt_snippet` / `prompt_guidelines` ("coupled questions in one call,
independent questions in separate calls"). The argument shape is exactly
`{ title, content }` — a subset of `CreateReq` — so the host reuses the
existing shape validator (`op_schema`) instead of inventing a second
schema. Alternative considered: a structured `questions: [{title, content}]`
array — rejected: the host would have to join entries into content (a
formatting convention for no behavioral gain) and lose validator reuse;
the model formats the numbered list under guidance instead. The name
`ask_user` passes `reserved_tool_name` (no builtin collision, no `mcp__`
prefix); the bridge's `sanitize_manifest` remains the enforcement point —
a rejected name is logged and the session starts without it.

### D3 — Bootstrap order: missive service before the session factory

`Domains::bootstrap` spawns the missive service first and the agent
factory closure captures a clone of `ActorRef<MissiveService>` plus the
ask timeout. The services are independent at spawn time, so reordering is
a pure move. Alternative: an `Arc<OnceLock<...>>` holder written later —
rejected: extra synchronization machinery to avoid a one-line reorder. The
cfg(test) factory is unchanged (it never builds a real injection).

### D4 — Spawn path carries the bridge; bridge failure fails session create

Inside the production factory (which receives `name` and `root`), build
the `ToolInjection`, call `prepare_launch(injection, BridgeConfig::default())`,
spawn via `RpcSession::spawn_with_env`, and store the whole `LaunchBridge`
in `RpcSessionIo` so the `BridgeServer` lives exactly as long as the
session (Drop stops the listener). If `prepare_launch` fails, session
creation fails through the existing `Err(String)` path with a named
reason. Alternative: degrade to a tool-less session — rejected: the spec
requires `ask_user` in every session; a session silently missing the tool
turns "ask" into "guess". (A handshake miss after a successful launch —
pi-side extension not connecting — is only warn-able today; see Risks.)

### D5 — Executor: sync closure, `OpCall` with a deadline

The bridge runs each call on a fresh plain thread, so the executor is a
sync closure: shape-validate `{title, content}`, build `CreateReq` with
`from = agent:<session identity>`, `to = user:"operator"`, `prev: None`,
`solution/project: None` (both are record-only fields; the workspace
already scopes storage), then `tell(OpCall { op, reply })` (`try_send`,
mailbox-full → immediate error result) and wait on the oneshot **with a
deadline** — via the domain `ActorRuntime` handle
(`Handle::block_on(timeout(...))`, safe from a non-async bridge thread);
fallback if the handle context is unsuitable: a recv-timeout helper
thread. No deadline is not an option: a hung service must not strand the
model without a result. Failures map to `ToolExecResult::error` carrying
the `OpError` display text (e.g. `no workspace bound`), which reaches the
model as an error result and does not terminate the turn.

### D6 — Answer host port: deliver first, then the record triple

The viewer dispatches `(question id, answer text)` through a new
`AnswerPort` injected into `DetailDomain` at bootstrap (QueueOpener
pattern); the main crate implements it:

1. **Resolve the sender**: rebuild the composite identity (D8) from every
   `SessionInfo { project_root, name }` and compare with the question's
   `from.id` — equality on host-built candidates, never parsing the opaque
   id. No match → dead path (step 5).
2. **Liveness + channel**: `status == Exited` (or no projection at all) →
   dead path; otherwise look `from.id` up in the **factory-registered
   outbox** (`composite → FeedbackSink`). The outbox is registered at
   session creation — the factory's `RpcSessionIo::attach_handles()` is a
   pure read of the session's command handle — because `Attach` is a
   mount-time one-shot: the pairing table rejects any second attach while
   the console's pairing is alive, so an attach-based query can never
   succeed for a mounted session (implementation-time discovery, this
   step supersedes the original "ask for Attach handles"). A registry miss
   on a live session → delivery-failed (abort, retryable).
3. **Deliver**: `commander.send_command({ type: "prompt", message:
   feedback_message(question_id, text), streamingBehavior: "followUp" },
   15s, RequireSuccess)`. Failure → abort with an error to the viewer;
   **nothing is recorded**, the box stays for retry (a duplicated delivery
   on retry is tolerated per spec — upstream's own stance on feedback).
4. **Record**: `Complete(question)` → `Create(answer { from: user
   "operator", to: agent:<composite>, prev: question, title:
   "Re: <question title>", content: text })` → `Complete(answer)`.
   Deliver-before-record means a partial record failure converges on
   retry (the state machine rejects the second `Complete`); the
   alternative order (record first) would clear the queue while the agent
   never heard the answer and would need a resend affordance that does
   not exist.
5. **Dead path**: skip delivery, run the record sequence, then surface
   the red bar (`push_notice`): "答案已记录但未送达 — 会话 <name>".
   The record is the promise; delivery is best effort (spec:
   Dead-session answers …).
6. **Outcome → detail**: success → fresh `GetChain` so the answer member
   renders; failure → error display with the reason.

### D7 — Box state and refresh stay domain-owned

The chain viewer shows the answer box iff its held chain contains a
`new` member (per service invariants at most one), disables submit until
the outcome lands (single-flight), and never mutates held content:
submission is intent only; the recorded answer arrives through the fresh
chain read. A late outcome after the tab closed is discarded under the
existing "late chain reply" discipline.

### D8 — Session identity is a composite, routed by rebuild-and-compare

`from.id = <project_root>\u001f<name>` (unit separator). The service
keeps treating it as opaque; the host never parses it for routing — it
rebuilds the same composite from each session and compares, so separator
content cannot break routing; it splits only for human-readable notice
text. Alternatives: raw `name` — rejected: names are unique only within
their container (`/a/foo` and `/b/foo` both yield `foo/pi-1`), and
delivery to the wrong session is worse than a composite; widening
`SessionFactory` to receive `SessionId` — rejected: it changes the
agent-service contract for no gain over a composite the factory can build
itself from the arguments it already has.

### D9 — Undelivered notice reuses the red bar; attention stays 挂账

The undelivered notice goes through the existing failure-echo red bar
(`push_notice` / `with_notice_mut`) — it is a failure-shaped fact (a
delivery did not happen), so the failure semantics of the bar are not
diluted. Arrival attention (auto `ShowMissivesPanel`) is explicitly out of
this change and tracked in `Docs/pending-decisions.md`.

## Risks / Trade-offs

- [Bridge handshake miss leaves a session without `ask_user`] → the
  embedded `bridge.ts` + loopback env make this unlikely and
  `BridgeConfig`'s 5s watchdog already warns loudly; failing the session
  retroactively is not possible, accept the warning (future: fail-fast).
- [Double-click submit duplicates the delivery] → surface single-flight
  (spec) + service state machine backstop for the record; duplicate
  feedback is spec-tolerated.
- [Routing races the sessions projection right after create] → answers
  happen minutes later; the worst case degrades to the dead path
  (record + notice), never a wrong-session delivery.
- [Reordering bootstrap regresses spawn wiring] → existing bootstrap
  tests plus a new assertion that the production factory captures the
  missive handle; the cfg(test) path is untouched.
- [`Handle::block_on` misuse panics the bridge call thread] → executor
  threads are plain sync threads by construction; the recv-timeout helper
  is the designated fallback, both covered by executor unit tests.
- [Stale outbox entry after a session closes] → the projection gates
  first (unknown/exited → dead path before the outbox is touched); a race
  in between degrades to delivery-failed, and the retry converges to the
  dead path once the projection catches up — never a wrong-session send.

## Migration Plan

None: no schema change, no data migration, no dependency bump. Rollback is
a plain revert — the tool disappears with it and missives created by it
remain ordinary records.
