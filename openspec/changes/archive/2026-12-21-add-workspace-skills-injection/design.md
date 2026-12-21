# Design

## Context

See `proposal.md` — Why. Current state that shapes the approach:

- The pi process argv is built in `crates/agent-subsystem/src/rpc_io.rs`:
  `RpcSessionIo::spawn_with_bridge_and_bin` prepends the tool-bridge args and
  appends `launch_tail(&recipe)` (trust-report `-e <tmp.ts>` → `--tools` /
  `--no-builtin-tools` → staged `--system-prompt <tmp>` → `--approve` /
  `--no-approve`). `bridge_injection.rs` asserts the **first** `-e` is the
  bridge, so the bridge args stay ahead of the tail.
- Subsystems talk only through core ports (`app_core::contract::*` `PortKey` +
  `Skeleton::declare`), never by depending on each other's crates.
- `workspace-subsystem`'s `WorkspaceService` already owns the bound workspace
  directory (`workspace_dir: Option<PathBuf>`, set on successful `Open`) and
  offloads sync filesystem work with `spawn_blocking`.
- `agent-subsystem`'s `AgentService` is a kameo actor whose `Message<Create>`
  handler is `async`; `core_create` itself is sync and builds the
  `LaunchRecipe` from the chosen template.

## Goals / Non-Goals

**Goals:**

- One clear owner per concern: workspace decides *which directories* are
  skills; agent decides *how* to express that to pi (`--skill <dir>`).
- Injection is workspace-level (same for every session in the workspace) and
  resolved fresh at every session creation.
- Zero impact on existing launch arguments, bridge injection order, and
  session creation success paths.

**Non-Goals:**

- Watching the skills directory, caching its answer, or reacting mid-session.
- Validating `SKILL.md` content or frontmatter (pi already warns/skips bad
  skills).
- Changing pi's own skill discovery (`.agents/skills`, `~/.agents/skills`).
- Per-template skill selection; skills are not part of `AgentTemplate`.
- Project-root or worktree-root `skills` directories; only the workspace root.

## Decisions

### D1 — New core port `WorkspaceSkillsPort` (path list, not argv)

`crates/core/src/contract/workspace.rs` gains:

```rust
pub trait WorkspaceSkillsPort: Send + Sync + Any + 'static {
    fn skill_dirs(&self) -> PortFuture<Vec<PathBuf>>;
}
pub const WORKSPACE_SKILLS_KEY: PortKey<dyn WorkspaceSkillsPort> =
    PortKey::new("workspace.skills");
```

Returns paths, not `--skill` argv tokens: pi CLI vocabulary stays inside
`agent-subsystem` (same discipline as `LaunchRecipe` owning `--tools` /
`--approve`). Alternatives rejected: having the agent require
`WORKSPACE_VM_KEY` and read `snapshot().workspace.path` (pulls the workspace
VM into the agent and puts the "is there a skills dir" rule in the wrong
domain); resolving skills in the host `spawn_pi_session` (violates the agreed
split — agent-subsystem is the requester).

### D2 — Workspace side implementation

- `WorkspaceService`: new typed message `GetSkillDirs` (ask/oneshot reply
  `Vec<PathBuf>`). Handler reads `self.workspace_dir`; the filesystem walk
  (`read_dir` the workspace root, keep entries where `is_dir()` and
  `file_name().eq_ignore_ascii_case("skills")`, sort by file name for
  deterministic order) runs in `spawn_blocking`, matching `open_core`.
- Unbound workspace → `Ok(vec![])`; any IO error on one entry is skipped (not
  fatal).
- `WorkspaceSkillsAdapter(WORKSPACE_ACTOR)` implements `WorkspaceSkillsPort`;
  unreachable actor → `Err` future is avoided — adapter folds "unreachable" to
  an empty list with a `warn!` log, since injection failure must never block
  session creation.
- New assembly participant `workspace.skills` in
  `workspace-subsystem/src/assembly.rs`: `ctx.require(WORKSPACE_ACTOR_KEY)`,
  `ctx.provide_with(WORKSPACE_SKILLS_KEY, …)`. Edge: `workspace.skills` →
  `workspace.actor`.

### D3 — Agent side wiring

- `AgentActorSubsystem::declare` adds `ctx.require(WORKSPACE_SKILLS_KEY)` and
  captures the port handle into `spawn_service_with` (new parameter stored on
  `AgentService`; `None` allowed for direct-construction tests, which behave
  as "no skills").
- `Message<Create>::handle` awaits `port.skill_dirs()` and then calls
  `core_create(root, template_id, location, skill_dirs)`. The template-picker
  confirm path (`Message<AgentMsg>::handle` → `on_dialog_fb`, also a session
  creation path) awaits the same lookup (`resolve_skill_dirs`) before calling
  `core_create`, so both creation paths inject identically.
- `core_create` builds `LaunchRecipe` from `template.recipe()` and sets
  `recipe.skill_dirs = skill_dirs`.
- New edge `agent` → `workspace.skills` (no cycle: workspace never depends on
  the agent actor; `workspace.vm` depends on agent VMs only, not the actor).

### D4 — `skill_dirs` rides in `LaunchRecipe`

`app_core::contract::agent::LaunchRecipe` gains
`pub skill_dirs: Vec<PathBuf>`. It is the carrier consumed by `launch_tail`,
and it is a plain owned core type (no pi types). `AgentTemplate::recipe()`
returns `Vec::new()`; only the service fills it at creation time. Alternative:
a field on `LaunchOpts` — rejected because `launch_tail` takes `&LaunchRecipe`
and would then need a second parameter threaded through every spawn entry
(`spawn_with_bin`, `spawn_with_bridge_and_bin`, test fixtures).

### D5 — Argv placement in `launch_tail`

Order becomes: trust-report `-e <tmp.ts>` → `--tools`/`--no-builtin-tools` →
`--skill <dir>` (once per dir, in returned order) → `--system-prompt <tmp>` →
`--approve`/`--no-approve`. Bridge args remain first, so the "first `-e`" argv
assertion is untouched. `--skill` is repeatable in pi, so one flag per
directory.

### D6 — Fresh lookup per creation, no cache or watcher

Every `Create` asks the workspace port once. Cost is one `read_dir` on the
workspace root; the benefit is that a skills directory added or renamed after
workspace open applies to the next session with no invalidation logic.
Rejected: snapshotting at workspace open or watching the directory (extra
state, invalidation, and no mid-session effect anyway since argv is fixed at
spawn).

### D7 — Failure semantics

Any failure to obtain the answer (actor unreachable, reply dropped, IO error)
folds to "no skill injection" with a `warn!` log. Session creation never
fails because of skills. An existing but malformed skills directory is passed
through as-is; pi reports its own diagnostics.

## Risks / Trade-offs

- [Same-named skill already discovered by pi from `<cwd>/.agents/skills` or
  `~/.agents/skills`] → pi keeps the first discovered skill and warns on
  collision; documented behavior, no extra dedup in balabala.
- [Case-insensitive filesystem (macOS/Windows) can only hold one entry named
  `skills`/`Skills`] → the "multiple matches" case only occurs on
  case-sensitive filesystems; deterministic sort keeps argv stable.
- [Non-UTF-8 workspace paths] → `RpcSession::spawn_with_env` takes
  `&[String]`, so `launch_tail` formats `--skill <dir>` with
  `to_string_lossy` (same as the existing `--system-prompt` path); ordinary
  UTF-8 paths are lossless.
- [Workspace open fails or has not happened when a session is created] →
  workspace answers empty, session still launches without `--skill`.
- [Skeleton ordering] → the new `agent` → `workspace.skills` edge must be
  reflected in the assembly participant order (validate enforces declare
  ordering) and in the plugin registration of both crates.

## Migration Plan

Additive only: no persisted config, no schema, no user-facing setting.
`AgentTemplate` files are unchanged. Rollback = revert the change; sessions
created while it was active simply carried `--skill` in their argv.
