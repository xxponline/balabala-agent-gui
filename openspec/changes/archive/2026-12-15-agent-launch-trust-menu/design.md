# Design

## Context

See proposal.md for motivation. The constraints this design has to respect are
all already in the code:

- **Menu content is declared, never hardcoded.** A row renders exactly the
  `ActionDesc` set its node carries (`project_actions()` /
  `worktree_actions()` in `crates/workspace-service/src/contract.rs`, copied
  verbatim into rows at `vm/mod.rs:176/188/313`). Adding an entry therefore
  means adding a descriptor, and `node-actions` already blesses
  `ExecutedBy::View` entries that send the declaring service nothing.
- **Session creation is a cross-service act.** `[+ agent]` today dispatches
  `WorkspaceOverviewEvent::NewAgent(root)` → `TerminalApp::create_agent` →
  `SessionsVm::create(root)` → `agent_service::contract::Create { root }` →
  `SessionFactory(String, PathBuf)` → `RpcSessionIo::spawn_with_bridge(root,
  injection)`. The workspace service resolves the id, the agent service starts
  the process: no single service owns the whole path.
- **We spawn `pi` ourselves.** `crates/agent-service/src/rpc_io.rs` builds argv
  from `bridge.args` (the ask_user tool bridge's `-e`) or `&[]`. Upstream's
  injection paths never run here, so both the trust-report extension and any
  `--approve` must be appended by us or they do not exist. Local `pi` supports
  `--approve, -a  Trust project-local files for this run`.
- **`GPUIAgentTerminal` has no trust read.** Upstream exposes
  `HostApi::trust_state()` and wires the slot into its own host, but the
  component offers no accessor and the slot's writer is private. Our consoles
  are built with `GPUIAgentTerminal::from_parts`, so the only trust surface
  available to us without an upstream change is the engine's own status cell,
  which already reaches us as pixels in the terminal frame.

## Goals / Non-Goals

**Goals:**

- The trust decision is made where the session is started, by the person
  starting it, in one click, and is visible when it went the wrong way.
- The choice is carried as one value along the existing create path, not as a
  second channel beside it.
- Create-one-session remains a single gesture; nothing about naming, cwd,
  activation, or console attachment changes.

**Non-Goals:**

- Trust state in our own chrome (header, badge, status bar, settings panel).
- Writing or reading `trust.json` — saving a trust decision stays pi's
  `/trust`, invoked inside the console.
- A workspace-wide default. If it is ever wanted, it belongs to the General
  settings panel proposed by the in-flight `add-global-settings` change, not here.
- Renaming `SessionFactory`'s other behavior, and any change to how sessions are
  named, closed, or quit.

## Decisions

### D1 - Two flat menu entries per row, no dialog, no submenu

Project and worktree rows each declare `+ agent` and `+ agent (trust)`.
Activating either creates the session immediately; only the launched process
differs.

*Rejected*: one `+ agent` entry that opens a confirm/dialog asking about trust —
a modal per session is worse than the button it replaces, and the repo has no
dialog precedent for session start (only the interrupt-confirmation box, which
guards a *destructive* action).
*Rejected*: a submenu (`node-actions` supports `children`, used by 从 worktree
同步) — hides the choice behind a second interaction for a decision with only two
answers, and the rows already have at most five entries.
*Deferred*: a keyboard variant that starts the trusted form directly — recorded
in Open Questions.

### D2 - Both entries are `ExecutedBy::View`

The descriptors are declared by the workspace service (it owns the nodes and the
labels) but executed by the view, which turns the activation into
`WorkspaceOverviewEvent::NewAgent(root, trust)` and asks the app to create the
session. This is the same shape as the asset tree's 复制路径 / 在 Finder 显示 and
as the pending `solution-config-panel` "配置…": the view supplies a capability no
service owns.

*Rejected*: declaring them `ExecutedBy::Service` and having workspace-service
forward to agent-service — that invents a service-to-service edge, makes the
workspace service a messenger for another domain's state, and contradicts
`node-actions`' "activating an action messages the declaring service … and that
service carries it out". The consequence is pinned in the new `workspace-service`
requirement: an invoke naming either id is rejected, because nothing here
executes it.

**Implementation correction (task 3.1)**: the event payload is the **row's own
root path**, never `ActionDesc.node`. Project rows carry `node =
project_node_id(root)` — the `project://` namespace the service parses on invoke —
and reusing it as the session cwd silently produced `project:///ws/foo` as the
registry key (caught by the app-level gesture test). Worktree rows happen to use a
bare path as their node id, so the two row kinds would have diverged. The view
takes `root`/`path` from the row and passes it to `activate_view_action`.

### D3 - Ids `agent.create` / `agent.create_trusted`, labels owned by the service

```rust
pub const ACTION_AGENT_CREATE: &str = "agent.create";
pub const ACTION_AGENT_CREATE_TRUSTED: &str = "agent.create_trusted";
```

Domain-prefixed ids match the existing vocabulary (`git.pull`,
`worktree.create`, `project.sync_from_worktree`). Labels stay the operator's
wording: `+ agent` and `+ agent (trust)`, registered in `action_label()` so a
failure names the action by id rather than by whatever text was on screen — the
`node-actions` rule that view-executed failures still route by id.

Two ids rather than one id plus an argument: the menu is built from descriptors
with no argument slot for a click, and a single id would have to learn the
difference later, in the view, which is exactly what "the view encodes nothing"
forbids.

### D4 - The choice is a `LaunchTrust` value threaded through the create path

```rust
pub enum LaunchTrust { Default, Approve }           // agent-service contract
pub struct Create { pub root: PathBuf, pub trust: LaunchTrust }
pub type SessionFactory =
    Arc<dyn Fn(String, LaunchOpts) -> Result<Box<dyn SessionIo>, String> + Send + Sync>;
pub struct LaunchOpts { pub root: PathBuf, pub trust: LaunchTrust }
```

`LaunchOpts` replaces the bare `PathBuf` in the factory signature rather than
adding a third positional parameter: every test factory and both production
closures move once, and a future launch knob (e.g. an explicit
`--no-approve`) is a field, not another arity change. `LaunchTrust::Default`
emits no flag at all — mirroring upstream's rule that the off state adds neither
`--approve` nor `--no-approve`, so the agent's own store decides.

`WorkspaceOverviewEvent::NewAgent` gains the same two-state choice (as a bool,
translated to `LaunchTrust` at the app seam), and `create_agent(root, trust, cx)`
follows.

### D5 - The choice is consumed at spawn and remembered nowhere

`SessionHandle`, the registry projection, and `balabala.*` files do not record
it. The trust state of a running session is knowable from pi itself (its report
cell), and storing a second copy in our state would be a second truth that can
disagree after `/reload` or `/resume`. The value's lifetime ends with the argv
vector.

### D6 - One helper builds the launch tail in `rpc_io.rs`

```rust
fn launch_tail(trust: LaunchTrust) -> Vec<String>  // 信任报告 -e <tmp>.ts，再可选 --approve
```

all four entry points (`spawn`, `spawn_with_bin`, `spawn_with_bridge`,
`spawn_with_bridge_and_bin`) append it, so the no-bridge test path reports
trust exactly like production.
`trust::launch_args()` failure → empty vector plus one `log` line, never an
`Err`: an unstageable report extension costs the hint, not the session
(`agent-shell`: staging failure degrades instead of failing).

Order: **bridge args first, then the report extension, then `--approve`.**
`bridge_injection.rs` locates the tool bridge by the *first* `-e` — putting our
extension ahead of it would leave that assertion passing while no longer
asserting what it means (both files are `.ts` and both exist). Appending keeps
its intent intact and lets a new assertion cover the second `-e`. Pi accepts
multiple `-e`, and `--no-extensions` does not touch CLI `-e`, so the ordering is
safe rather than merely convenient.

### D7 - The console status cell is the only trust surface this round

We add no widget that reads trust. Upstream's engine renders
`project untrusted (/trust)` only in the untrusted state — trusted and unknown
occupy no cell — which is precisely the "don't guess" discipline we would have to
re-implement, and it arrives through the vt100 frame for free. Surfacing it in
our chrome needs an upstream passthrough (`GPUIAgentTerminal::trust_state()`);
that gap is logged in `Docs/pending-decisions.md` rather than worked around by
matching on a label string that upstream owns.

### D8 - Removing the button moves its invariants, not their meaning

The zero-project rule ("if no project exists, no `[+ agent]` button") becomes
moot as a rendering rule and survives as: an empty workspace has no project or
worktree nodes, hence no entries. The collapse rule keeps its teeth — a collapsed
row hides its agent rows — but no longer has a button to hide, and the
button-counting assertions in `src/app.rs` (the worktree-sessions case counts
`+ agent` occurrences per row) become menu-content assertions read off the
snapshot descriptors. Test ids `new-agent-{root}` / `new-agent-label-{root}` and
`test_text("+ agent")` retire with the widget.

## Risks / Trade-offs

- **`--approve` is broader than "trust this project".** Upstream states it
  overrides a stored `false` in `trust.json` and applies to *every* cwd of that
  process. A session that later `/resume`s into another directory carries the
  override with it. Mitigation: the label says "(trust)" for this run, nothing is
  persisted by us, and `/trust` remains the way to make a directory decision
  stick; D5 keeps us from advertising a narrower meaning than the flag has.
- **The menu grows from 3 to 5 entries on git-managed project rows** (pull,
  push, 创建 worktree, + the sync parent when worktrees exist, plus two session
  entries). Crowding is a real cost of moving buttons into menus. Mitigation:
  smoke pass judges it, and the submenu escape hatch (D1) is available without
  touching any other decision.
- **A user can pick `+ agent (trust)` needlessly** — we cannot pre-hide it,
  because `get_state` does not report trust and only a started session's report
  does. Mitigation: the hint only appears when it is actually untrusted, so a
  redundant choice is invisible rather than misleading.
- **Right-click becomes the only way to start a session.** Discoverability drops
  for a first-run user who finds no button. Accepted by the operator's decision;
  the README and glossary entry points are updated in the same change so the
  documented gesture matches the shipped one.
- **Overlapping in-flight work.** `solution-config-panel` edits the same
  `WorkspaceOverviewEvent` enum, the same `contract.rs`, and the same
  `workspace-overview` spec file. Neither change depends on the other, but the
  second to land must rebase its delta onto the first's archived text.
- **Test churn is broad but shallow**: 4 code-anchored `src/app.rs` tests (20
  textual `+ agent` / `new-agent` mentions once doc comments are included), 4
  `Create { root }` literals, 2 factory closures, 1 argv-forensics test, and the
  crate's `dispatched` stub host which today records no create event at all.
- **The crate's stub host cannot simulate a context-menu gesture.** Its snapshot
  is take-once (`SidebarSnapshot` has no `Clone`), while a click sequence draws
  several frames (move/down/up each render one) — from the second frame the panel
  renders an empty tree and the observation registry loses every row, so
  `right_click` on a row panics with a stale path list. Consequence: menu-content
  assertions live at the `TerminalApp` level (where the host recomputes the
  snapshot every frame, as production does), and the crate test covers only the
  id → event routing. Adding a per-frame factory to the stub was tried and did not
  fix it; deriving `Clone` for the row types was rejected as production-shape
  churn for a test convenience.

## Migration Plan

No persisted state changes: nothing in `balabala.solutions.json`, the registry,
or session files records the new value, so there is nothing to migrate and
rollback is a revert. Sessions already running are unaffected by the bump or by
the entries. Ship in one commit series: contract descriptors → create-path
threading → spawn arguments → menu wiring → button removal → docs; the button is
removed **last** so every intermediate commit still has a working way to start a
session.

## Open Questions

- Should a keyboard shortcut start the trusted variant directly (e.g. ⌥-activate
  on the row)? Deferrable: it adds no state and no requirement.
- Should the two entries also appear on solution rows (starting a session at a
  solution's own path)? No evidence yet that solution-level sessions are wanted;
  it is a superset of this design, not a change to it.
