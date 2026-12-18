# Proposal

## Why

Every session currently starts with one fixed launch recipe: the same pi
default system prompt, the same injected tools (`ask_user` and
`handoff_to_implement`), and a trust choice made only by picking between two
context-menu entries (`+ agent` / `+ agent (trust)`). There is no way to keep
a workspace-scoped set of reusable session recipes — for example a read-only
explorer, a reviewer with extra built-in tools, or a custom prompt — or to add
a new recipe without another hardcoded menu entry. Agent templates turn the
launch recipe into workspace-scoped data that the operator defines once and
picks when creating a session.

## What Changes

- Add an **agent template** model in `agent-subsystem`: stable service-assigned
  id, unique editable name, internal type enum
  (`explorer` / `implementer` / `reviewer` / `customization` — label only),
  main system prompt, tool switches (pi built-in tools and externally injected
  tools), and a trust flag.
- Built-in **Default** template: synthesized in memory, never persisted,
  visible read-only in the configuration panel, not renameable/deletable.
  Its recipe matches current out-of-the-box behavior except that trust is on
  (`trusted = true`).
- Persist custom templates in the workspace config file
  `<workspace>/.balabala.agent.json` under the existing `service_config`
  convention; `agent-subsystem` is the sole writer and loads/saves when the
  workspace directory is bound. Default template is never stored.
- Add a **template-driven launch recipe** applied at spawn:
  `trusted` selects `--approve` / `--no-approve`; a non-empty system prompt is
  staged to a temp file and passed via `--system-prompt` (replaces pi's
  default prompt); enabled pi built-in tools plus enabled injected tool names
  are assembled into `--tools`; disabled injected tools are removed from the
  tool bridge manifest. MCP handling is unchanged this round (no template MCP
  field; MCP tools remain outside the allowlist).
- **BREAKING**: the two session entries (`agent.create` /
  `agent.create_trusted`) retire in favor of a single view-executed session
  entry on project and worktree rows. Activating it opens a single-select
  dialog listing Default first and then custom templates; confirming creates
  the session with the chosen template, cancelling/timing out changes nothing,
  and a template removed before confirmation fails creation with a notice.
- Add an **Agent Templates** configuration panel registered in
  `View > Settings…`: lists Default (read-only) plus custom templates, and
  supports creating/editing/deleting custom templates through service ask
  with service-side validation and persistence. Sessions do not record which
  template created them.
- MCP injection exploration is recorded in `design.md` as future work; no MCP
  behavior changes in this change.

## Capabilities

### New Capabilities

- `agent-templates`: workspace-scoped agent template model (Default plus
  custom templates), template persistence under the workspace directory,
  template validation and CRUD contract, template-driven launch recipe
  (system prompt, tool switches, trust), the template picker at session
  creation, and the Agent Templates configuration panel.

### Modified Capabilities

- `agent-ask`: `ask_user` is exposed when the chosen template enables the
  tool, instead of every session unconditionally exposing it.
- `agent-handoff`: `handoff_to_implement` is exposed when the chosen template
  enables the tool, instead of every session unconditionally exposing it.
- `agent-shell`: session trust is derived from the chosen template
  (`--approve` / `--no-approve`) instead of the retired plain/trusted entries.
- `workspace-subsystem`: project and worktree nodes declare a single
  view-executed session entry instead of two (plain and trusted) entries.
- `workspace-overview`: project and worktree session creation goes through one
  entry that opens the template picker, and the session is created with the
  picked template's recipe.

## Impact

- `crates/agent-subsystem`: new template contract/types, service-side
  template store + validation + persistence, template snapshot/publish,
  workspace binding, spawn recipe mapping (`session.rs`, `rpc_io.rs`),
  `sessions` VM create flow, new view module for the configuration panel.
- `crates/workspace-subsystem` + `workspace-overview` view: retire the trusted
  session entry and event payload change to a single session entry.
- `src/app.rs`, `src/vm/*`, `src/view/shell/*`: register the configuration
  panel, bind the workspace directory to the agent service on workspace open,
  dispatch the single create entry into the template picker, and carry the
  chosen template into session creation.
- Specs: `agent-templates` new; deltas for `agent-ask`, `agent-handoff`,
  `agent-shell`, `workspace-subsystem`, `workspace-overview`.
- No new inter-service dependency: template persistence uses `service_config`
  and the existing workspace-open shell sync path; `LaunchTrust` values are
  replaced by template-driven `--approve` / `--no-approve`.
