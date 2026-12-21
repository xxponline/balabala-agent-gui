# Proposal

## Why

Pi supports skills (directories containing `SKILL.md`) and can be pointed at
extra skill locations with `--skill <path>`, but a balabala workspace has no
way to carry its own shared skill set. Project-local skills are only
discovered by pi from the session's working directory
(`.agents/skills`, ancestors), so a workspace that spans multiple projects
has nowhere to keep skills that should apply to every session launched from
it. The workspace directory is the natural owner of such a shared set:
`<workspace>/skills` (name matched case-insensitively).

## What Changes

- Add a workspace-side answer for "which skill directories should be injected
  into an agent session": a new core port `WorkspaceSkillsPort`
  (`app_core::contract::workspace`, key `WORKSPACE_SKILLS_KEY`) implemented by
  `workspace-subsystem` over the bound workspace directory. It returns the
  workspace-root directory (or directories) whose name matches `skills`
  case-insensitively and which are directories; unbound workspace or no match
  returns an empty list (never an error).
- Add agent-side injection: at session creation, `agent-subsystem` asks the
  workspace port for skill directories (fresh lookup per creation, no
  caching), carries the result in `LaunchRecipe.skill_dirs`, and the launch
  tail appends `--skill <dir>` for each one. Empty list injects no `--skill`
  argument and never blocks session creation.
- The `--skill` argv vocabulary stays inside `agent-subsystem`; the workspace
  side only answers with paths. Session working directory (project root or
  worktree path) is unaffected — the lookup is workspace-level.

## Capabilities

### New Capabilities

- `agent-skills`: workspace-scoped skills injection — the workspace side
  answering which skill directories exist for the open workspace, and the
  agent side injecting them into every session's pi launch arguments via
  `--skill <path>` when present.

### Modified Capabilities

(none)

## Impact

- `crates/core/src/contract/workspace.rs`: new `WorkspaceSkillsPort` trait +
  `WORKSPACE_SKILLS_KEY`.
- `crates/workspace-subsystem`: `GetSkillDirs` actor message on
  `WorkspaceService` (reads `workspace_dir`, filesystem lookup offloaded to
  `spawn_blocking`), `WorkspaceSkillsAdapter` implementing the port, and a new
  assembly participant `workspace.skills` providing the key.
- `crates/agent-subsystem`: `AgentActorSubsystem` requires
  `WORKSPACE_SKILLS_KEY`; the async `Create` handler awaits the port before
  `core_create`; `LaunchRecipe` gains `skill_dirs: Vec<PathBuf>`;
  `launch_tail` in `rpc_io.rs` appends `--skill <dir>` per directory.
- Specs: `agent-skills` new.
- New inter-subsystem edge `agent` → `workspace.skills` (no cycle).
