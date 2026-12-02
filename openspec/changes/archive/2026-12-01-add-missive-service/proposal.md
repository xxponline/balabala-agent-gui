# Proposal

## Why

The app needs a missive medium through which agents and humans hand work to
each other: an agent asks a human for a decision, a human answers with a
follow-up missive, a code agent opens a review and the review agent returns
its verdict. Nothing today carries these exchanges — sessions are ephemeral,
and the right slot only shows the asset tree. A missives service on the bus
gives AgentEntity (future) and the human operator a shared, persistent,
causally-linked work medium, with a debug surface to operate it before any
agent consumer exists.

## What Changes

- New `missive-service` crate — an internal (non-DLL) bus service owning the
  missive domain: missive records (`title`, `content`, `from`/`to` with
  `type: agent|user` and opaque string ids, `status`, `solution`, `project`,
  `prev` causal link), the four-state lifecycle
  (`new → processing → PhaseDone → Done`), and its server-enforced
  invariants (linear causal chain, create requires predecessor in
  `PhaseDone` with no successor, `finalize` only on the tail missive,
  `delete` only from `Done` with cascading removal of all predecessors).
- Persistence behind a store abstraction: a synchronous `MissiveStore` trait
  with a SQLite (rusqlite) implementation writing
  `<workspace>/.balabala.missive.db`; future backends plug in without
  touching the handler. Bus handler does no blocking I/O (off-thread, then
  push the published view).
- Contract verbs `missive.create`, `missive.finalize`, `missive.delete`,
  `missive.watch`, `missive.changed`, plus reserved `claim`/`complete`
  placeholders (fields first, verbs later). View publishing follows the
  existing watch-handshake + snapshot-carrying event pattern.
- New neutral `op-schema` crate — structured-operation vocabulary: `OpSpec`
  (operation id, description, JSON Schema document) and a field-level
  `validate` that turns handwritten JSON into typed requests. Missive request
  types derive the schema; the debug surface and future agent tooling share
  the same specs and the same validator.
- Right slot becomes a tab group carrying `asset-overview` and a new
  `missive-view` panel that shows all `new`/`processing` missives of the
  workspace (fully visible, no filtering yet; isolation fields are stored
  but not applied), with a header toggle that additionally reveals
  `PhaseDone`/`Done` missives as history.
- Debug build gets a missive debug section: verb picker + raw JSON textbox,
  validated against the operation schema before dispatch, field-level errors
  shown inline; create/modify/delete/finalize all go through the same
  validated path with no bypass around service-side invariants.
- View menu gains `Assets` and `Missives` items that open or focus the
  right-slot panels — including reopening a closed right dock (**BREAKING**
  the current restart-only reopen rule).

## Capabilities

### New Capabilities

- `missive-service`: The missives bus service — domain model, state machine
  and invariants, contract verbs, watch-based view publishing, and persisted
  storage behind the store abstraction.
- `missive-view`: The right slot's missive panel — displays the workspace's
  `new`/`processing` missives as published by the service, plus an opt-in
  finished (`PhaseDone`/`Done`) view behind a header toggle.
- `op-schema`: Neutral structured-operation layer — operation specs with
  JSON Schema documents and field-level validation shared by debug tooling
  and future agent invocation.

### Modified Capabilities

- `dock-layout`: The right dock renders a tab group (asset-overview +
  missive-view) instead of a single panel, and a closed right dock can be
  reopened in-session through the View menu instead of only by restarting.
- `app-menu-bar`: The View menu carries `Assets` and `Missives` items that
  open or focus the right-slot panels, reopening the right dock when closed.
- `debug-console`: A missive debug section offers structured invocation —
  handwritten JSON validated against the operation schema, then dispatched
  to the corresponding missive verb, with inline field-level errors and no
  bypass of service invariants.

## Impact

- New crates: `crates/missive-service`, `crates/op-schema` (workspace
  members via `crates/*`), wired in `src/service_layer.rs` bootstrap
  (`register_internal` + load + state subscription) like asset/lua/cpp.
- GUI: `src/shell/mod.rs` (right slot tab group), `src/menu.rs` (View menu
  items + action listeners), `src/app.rs` (open/focus/reopen entry points),
  debug registry wiring in `src/debug/mod.rs`.
- Dependencies: `rusqlite` (new download surface, bundled SQLite);
  `schemars`/`serde`/`serde_json` already in the lockfile.
- Specs: three new capability specs; three existing specs revised
  (`dock-layout` restart-only reopen rule is intentionally broken).
- Not affected: `service-routing`, `service-lifecycle` (the internal-service
  registration and bus semantics already cover this change).
