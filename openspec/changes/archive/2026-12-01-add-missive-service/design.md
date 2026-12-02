# Design

## Context

See proposal.md for motivation. What shapes the approach:

- The bus already carries internal (non-DLL) services end to end:
  `register_internal` + `ContractId::of::<T>()` + load + state subscription
  in `src/service_layer.rs`, contract types living host-side in each
  service crate's `contract.rs`, watch handshake + snapshot-carrying events
  (`TreeChanged(TreeSnapshot)`) for view publishing, `spawn_blocking` for
  synchronous I/O off the handler (asset-service precedent).
- The right dock currently renders exactly one panel (asset-overview) and
  `dock-layout` forbids in-session reopen. gpui-base's `add_panel_inner`
  inserts a second panel into an existing dock as a tab (`first_tab_group`
  → `InsertTarget::Tabs`), so a tab group is mechanically reachable.
- Persistence precedent is JSON files (`service-config`, workspace
  history); there is no SQLite anywhere yet. `schemars` (1.2.3) and
  `serde`/`serde_json` are already in the lockfile; `rusqlite` is new.
- The debug section registry (`src/debug/mod.rs`, `cfg(debug_assertions)`)
  plus `register_builtin` is the established path for debug-only tooling.
- The domain rules were settled in exploration: four-state forward-only
  lifecycle, linear causal chain enforced at create time, finalize only on
  the tail, delete only from `Done` with cascade, opaque `from`/`to` ids,
  solution/project recorded but not yet filtered on.

## Goals / Non-Goals

**Goals:**

- A missives service that is a normal internal bus service, indistinguishable
  in lifecycle from asset/lua/cpp services.
- Storage behind a narrow trait so the SQLite implementation is swappable
  without touching handler logic.
- One schema source per operation, shared by the debug surface now and
  agent tool invocation later.
- Right-slot missive visibility plus a menu path to reach both right-slot
  panels, including reopening a closed right dock.

**Non-Goals:**

- Filtering the missive view by solution/project (fields are stored; the
  isolation rules come later).
- Implementing `claim`/`complete` as anything beyond thin status moves —
  the verbs exist so the contract vocabulary is complete for agents, but no
  agent consumer is wired in this change.
- A JSON-Schema form renderer in the debug section (handwritten JSON only).
- Multi-workspace missive sharing, missive editing UI outside debug builds,
  or any agent-side tool bridge.

## Decisions

### D1: Two new crates — `missive-service` and `op-schema`

`missive-service` follows the asset/lua/cpp shape exactly: `contract.rs`,
`service.rs`, `store/`, workspace member via `crates/*`, registered with
`register_internal("missive", …, ContractId::of::<MissiveContract>())`.

`op-schema` is a separate neutral crate rather than living in `contracts`
or `service-core` because both of those are deliberately zero-dependency
(declared in their Cargo.toml descriptions); schema/validation needs
`serde` + `serde_json`. Splitting keeps the zero-dep discipline intact and
gives future services (solution, agent) a dependency-free-of-GUI home for
their operation specs. `schemars` derives stay in the crate that owns the
request types (`missive-service`), so `op-schema` only carries `OpSpec`
data and the generic `validate<T>` helper — near-zero dependency surface.

*Alternative considered:* putting `validate` in `service-core`. Rejected:
it would break the zero-dependency contract and couple framework vocabulary
to serde.

### D2: Contract shape — snapshot events, ask verbs, opaque ids

Kinds follow the `asset.*` family: `missive.create`, `missive.update`,
`missive.finalize`, `missive.delete`, `missive.claim`, `missive.complete`,
`missive.watch`, `missive.changed`, `missive.get_state`. Requests are typed
payloads (`Payload::Typed`) as everywhere on the bus; `missive.changed`
carries the full published snapshot in-band (agent-service `SessionsChanged`
precedent), so subscribers never poll.

`from.id`/`to.id` are `String` and never parsed by the service — SQLite
stores them verbatim; identity resolution belongs to a future AgentEntity.
`solution`/`project` are stored as the existing `solution://<path>` /
`project://<path>` node ids (solution-service convention) so the fields are
ready for isolation rules without inventing a new identity scheme.

### D3: Invariants enforced in the service, one hop at a time

All chain rules are checked server-side in `handle()` (the debug section
has no special path):

- create with `prev`: predecessor exists, is `PhaseDone`, has no successor
  (one-hop queries: `get(prev)` + `exists(successor_of=prev)`),
- `finalize`: target has no successor and is `PhaseDone`,
- `delete`: target is `Done`, then walk `prev` links removing each
  predecessor — a plain traversal, since create-time checks guarantee every
  predecessor is `PhaseDone` and the chain is linear,
- status transitions validated against the forward-only order.

Because `Done` missives can never gain successors (create requires
`PhaseDone`), the `Done` tail is always the chain's last node — delete
never has to consider forward references.

*Alternative considered:* enforcing linearity with a unique index on
`prev`. Rejected as insufficient alone: the index prevents two successors
but not a predecessor in the wrong state; the state check is required
anyway, and the explicit check produces the required error messages.

### D4: Storage — synchronous `MissiveStore` trait, SQLite implementation

```text
trait MissiveStore {
    fn create(&mut self, rec: NewMissive) -> Result<Missive, StoreError>;
    fn get(&self, id: i64) -> Result<Option<Missive>, StoreError>;
    fn list_active(&self) -> Result<Vec<Missive>, StoreError>;
    fn set_status(&mut self, id: i64, to: Status) -> Result<(), StoreError>;
    fn successor_of(&self, id: i64) -> Result<Option<i64>, StoreError>;
    fn delete_chain(&mut self, tail: i64) -> Result<usize, StoreError>;
    // ...
}
```

The trait is synchronous because SQLite is synchronous and the handler
never touches it directly (D5); an async backend later can adapt inside
its own implementation without changing callers. `SqliteStore` uses
`rusqlite` (bundled) — new download surface, but no runtime, no connection
pool, no executor coupling, unlike `sqlx`.

Database file: `<workspace>/.balabala.missive.db`, matching the
`service-config` convention (`<workspace>/.balabala.<service>.json`) and
keeping workspace data in the workspace. The dot prefix means the asset
tree's default dot-exclusion hides it from enumeration for free. Workspace
scoping falls out of the file location: switching workspaces switches
databases, satisfying the per-workspace persistence requirement without a
filter clause anywhere.

Schema versioning: a `schema_version` row (or `PRAGMA user_version`);
migrations run at store open, off the handler thread.

*Alternative considered:* `<ProjectDirs>/missives/<hash>.db`. Rejected:
breaks the "data lives in the workspace" stance and needs a hash indirection
to express workspace scoping.

### D5: Handler never blocks — off-thread execution + self-tell

Every verb that touches the store follows the asset enumeration pattern:
`handle()` validates cheaply (or defers validation that needs reads),
hands the work to `spawn_blocking`/`spawn_task`, returns immediately; the
closure performs the store operation and tells the service its own
instance; the follow-up message applies the result, updates the in-memory
published snapshot, and pushes `missive.changed` to the watcher. Reads that
feed validation ride the same path — no store call happens on the handler
thread.

The published snapshot (`Arc<[MissiveInfo]>` of `new`/`processing` missives)
is held in the service struct; `missive.get_state` answers cold-start reads
like `asset.get_state`.

### D6: Right slot becomes a tab group; spike the tab chrome

`src/shell::build` adds the missive panel with `add_panel_view(…,
DockPlacement::Right, …)` after the asset panel; gpui-base inserts it into
the existing tab group. Panels keep their own headers (the spec requires
per-panel chrome: title + controls).

**Spike required before committing tasks:** the right slot has
`title_bar=false` today and its close button belongs to the dock. Verify in
a spike (1) that a tab bar renders at all with `title_bar=false`, (2) that
both tabs are reachable and closable semantics don't fight the dock close
button, (3) focus behavior when switching tabs (the `close_right_dock`
focus-return lesson). If the tab bar is unusable, fall back to a segmented
header inside a wrapper panel — the specs only require "a tab group
carrying" the two panels' content and per-panel chrome, so the fallback
keeps them satisfiable.

### D7: View menu items follow the Logs/Settings action pattern

Two items (`Assets`, `Missives`) in `menu::build`'s View menu, each a
typed action with an `App::on_action` listener using the established
`cx.defer` → window update → weak-entity chain. The handler:
`is_dock_open(Right)` ? `select_panel(tab)` : reopen dock + select tab.
Reopen uses `toggle_dock(DockPlacement::Right, …)` (already used by
`close_right_dock`). This is what makes the `dock-layout` REMOVED/ADDED
pair in the spec delta necessary.

### D8: op-schema usage — derive in missive-service, validate at the edge

Request types (`CreateReq`, `UpdateReq`, `FinalizeReq`, `DeleteReq`,
`ClaimReq`, `CompleteReq`) derive `Serialize`/`Deserialize` +
`schemars::JsonSchema`. `op-schema` exposes:

- `OpSpec { op: &'static str, description: &'static str, schema: serde_json::Value }`
  built via `schemars::schema_for!(T)`,
- `validate<T: DeserializeOwned>(op: &OpSpec, raw: &str) -> Result<T, Vec<FieldError>>`
  — deserialization against the *type* is the validator; `FieldError`
  carries the serde path/message. No `jsonschema` evaluator crate: the
  schema document is for humans and future agent tool definitions, the
  type is the executable truth, and they cannot drift because both derive
  from the same type.

Validation is shape-only (spec: `op-schema` "Schema validation is
shape-only"); business invariants stay in the service (D3).

### D9: Debug section — verb picker + JSON textbox, single dispatch path

`src/debug/mod.rs` registers a `missives` section (debug builds only, like
lua-index/cpp-index). The view lives in `missive-service` (crate-held view
precedent) behind a narrow host trait (snapshot read + ask dispatch), with
the GUI adapter in `src/shell/mod.rs`. Replies are asynchronous (the ask
settles through the bus pump), so the view runs a short 100 ms polling tick
that pulls the host's latest reply and published-view generation and calls
`notify` on change. Without it the outcome only appears when some unrelated
redraw happens (for example a focus switch). UI: operation dropdown (from the
`OpSpec` table), raw JSON textarea pre-filled with a template, Validate +
Call button, inline `FieldError` list, service-rejection line. Create,
update, delete, finalize, claim, complete all dispatch through the same
`validate → ask` path — no direct state mutation exists in the view layer
(the `service-config` single-writer discipline, applied to missives).

### D10: View panel reads the mirror, not the service

The missive panel follows `asset-overview`: a host trait over
`service_layer`'s missive snapshot mirror, `notify_panels` fan-out on
pump cycles, render-gated on `right_dock_open`. The GUI never asks the
service synchronously during render.

The snapshot carries two sides, `missives` (active) and `finished`
(`PhaseDone`/`Done`), so the panel can reveal history on demand without a
second ask. The finished toggle is panel-local view state: toggling it
neither changes what the service publishes nor filters by
solution/project/sender. Finished rows therefore stay live — a
`PhaseDone → Done` transition arrives through the same published snapshot.

## Risks / Trade-offs

- **[Right-slot tab chrome may not render with `title_bar=false`]**
  → D6 spike first; fallback to a wrapper panel with a segmented header
  keeps the specs satisfiable.
- **[`rusqlite` bundled adds build weight and a new download surface]**
  → Accepted; it is the only new dependency, and bundled SQLite avoids
  requiring a system library on any platform.
- **[Cascading delete walks the chain in one transaction but a very long
  chain could be slow]** → Chains are expected short (causal dialogues);
  `delete_chain` runs inside a single transaction off the handler thread,
  so even a pathological chain cannot stall the bus.
- **[Two crates for a first consumer looks like over-abstraction]** →
  `op-schema` is ~`OpSpec` + `validate`; its API is the one the user
  explicitly wants reusable (debug view + future agents), and moving it
  later would churn both consumers.
- **[`claim`/`complete` exist with no real consumer]** → Intentional
  "fields first, verbs later"; they are thin status moves (D3) and cost
  almost nothing, but they complete the vocabulary agents will need.
- **[Workspace-scoped DB means missives vanish from view when the
  workspace changes]** → By design (spec: storage scoped per workspace);
  revisit only if cross-workspace missives become a requirement.

## Migration Plan

No existing data migrates. Startup path: open/create the workspace DB and
run `PRAGMA user_version` migrations inside `spawn_blocking` before the
service reports `available`. Rollback: the service is additive; removing
the crate and its registration lines restores prior behavior, and the
`.balabala.missive.db` file is inert without the service. The
`dock-layout` spec change ships with the code that reopens the dock — no
staged rollout.

## Open Questions

- Tab-group chrome in the right slot (D6) — resolved by spike during
  implementation; does not change the specs, only the mechanism.
- `missive.update` field list — resolved: title, content, from, to,
  solution, project only; status changes go exclusively through
  claim/complete/finalize/delete (pinned in tasks 2.1 and 6.3).
