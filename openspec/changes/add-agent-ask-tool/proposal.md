# Proposal

## Why

When the model needs an operator decision it can only stall, guess, or bury
the question in a transcript nobody is watching. Both halves of a proper
answer already exist in the tree but are unwired: the missive bus (record,
four-state lifecycle, causal chains, published panel) and pi-shell-rs's host
tool bridge (`ToolInjection` → loopback JSONL → executor, pinned rev
`76022e5`). This change connects them so "the agent needs to ask" becomes a
first-class, visible, answerable object.

## What Changes

- **New `ask_user` tool, injected into every agent session** via the
  pi-shell-rs tool bridge. The model calls it with a title and a content
  body; one calling event = one missive, and the content body may carry
  several coupled questions (a numbered list) — batching is the point,
  guidance in the tool's prompt surface tells the model to split independent
  questions into separate calls.
- **A successful call ends the turn**: the missive is recorded (sender =
  the asking session, recipient = the operator, status `new`, chain head)
  and the tool reports the missive id and that the session now waits; the
  session goes idle without a further model generation (`terminate`).
- **The missive chain detail gains an answer affordance**: while a chain
  holds an unanswered question (`new`), the viewer carries a bottom answer
  box. The panel itself stays a pure queue (row activation keeps only its
  open-intent meaning).
- **Answering delivers first, then records**: the operator's reply is
  injected into the asking session as a `[反馈 <id>] …` followUp prompt,
  then the question moves to `PhaseDone` and an answer missive
  (`user → agent`, predecessor = the question) is created and completed —
  the chain detail then renders the whole exchange and the active queue
  clears.
- **Delivery outcomes are explicit**: a send failure against a live session
  aborts with the answer box intact (nothing recorded, retryable); a dead or
  missing session skips delivery, records the answer anyway, and surfaces an
  "undelivered" notice naming the session — the record is the promise,
  delivery is best effort.
- **Deferred (挂账, `Docs/pending-decisions.md`)**: attention on arrival
  (auto-opening the missive panel). v1's known gap: a question is invisible
  while the right dock is closed; the console tool card is the only fallback.

## Capabilities

### New Capabilities

- `agent-ask`: the operator-question loop — the model-visible `ask_user`
  contract and its availability in agent sessions, one-missive-per-asking-
  event recording, the idle-after-asking turn end, answer recording as a
  successor missive, and delivery outcomes including the dead-session
  boundary.

### Modified Capabilities

- `detail-content`: the missive chain viewer gains an answer affordance for
  an unanswered question — the read-only requirement is scoped to displayed
  content (typing in the answer box never modifies it; submission records a
  new answer instead of editing), and the viewer gains submit/refresh/error
  behavior for the answer flow.

## Impact

- **Code**: `crates/agent-service/src/rpc_io.rs` (bridge launch,
  `spawn_with_env`, `LaunchBridge` lifetime); `src/vm/mod.rs` (bootstrap
  order — missive service before the session factory — and a factory
  closure holding the missive actor plus session identity); a new host-side
  tool executor module (tool spec + `OpCall` submission); 
  `crates/detail-content/src/view/missive` and its domain (answer box,
  dispatch port, post-answer chain refresh); `src/view/shell/mod.rs` /
  `src/app.rs` (answer host port: sender→session routing, liveness check,
  prompt injection, undelivered notice).
- **Specs**: new `agent-ask`, delta on `detail-content`.
- **Dependencies**: none — the pinned pi-shell-rs revision already ships
  the tool bridge, `spawn_with_env`, and the `[反馈]` feedback helpers.
- **Out of scope**: arrival attention (挂账 until notice-system),
  auto-chaining a session's follow-up questions onto its previous answer,
  inbox pickup of undelivered answers by a later session.
