# Design

## Context

See `proposal.md` for motivation. Constraints that shape this design already
exist in the code:

- Session creation runs through `SessionsDomain` → `AgentService::Create {
  root, trust, location }` → `SessionFactory(String, LaunchOpts)` →
  `RpcSessionIo::spawn_with_bridge_and_bin`. `launch_tail` appends the trust
  report extension (`-e <tmp>.ts`) after the bridge args and then optionally
  `--approve`.
- The tool bridge (`pi_shell_rs::rpc::ToolInjection`) receives its manifest
  from `spawn_pi_session`; currently the manifest is always `[ask_user,
  handoff_to_implement]`. `--tools` with plain names replaces pi's whole tool
  selection (built-in, extension, custom), while MCP tools stay unless an
  entry starts with `mcp__`.
- `service-config` defines the workspace config convention
  `.balabala.<service>.json` with a `{version, value}` envelope, lazy
  creation, default fallback on unreadable/unknown-version files, and the
  owning service as the sole writer. Missive and cpp services receive the
  workspace directory from the shell after workspace landing
  (`sync_missive_workspace` precedent).
- Tree node actions are declared by `workspace-subsystem` in the snapshot
  (`project_actions` / `worktree_actions`); `agent.create` and
  `agent.create_trusted` are `ExecutedBy::View` entries. The view does not
  know service state beyond the snapshot, and the agent service holds a
  `DialogClient<DlgKey>` with `AgentMsg::DialogFb` for dialog feedback.
- `node-actions` permits view-executed entries that send the declaring
  service no invoke message. A single entry whose activation opens a dialog is
  consistent with that model.

## Goals / Non-Goals

**Goals:**

- One workspace-scoped template store owned by `agent-subsystem`, persisted
  through `service_config` and bound to the open workspace.
- A single creation entry per project/worktree row that opens a template
  picker; creation resolves the template id at the service boundary.
- Deterministic launch translation from a template to pi argv and the injected
  tool manifest.
- Default template usable out of the box, read-only in the configuration
  panel.

**Non-Goals:**

- MCP server configuration/injection per template (explored below, deferred).
- Remembering or displaying which template created a session.
- Template type presets or behavioral differences between template types.
- Cross-workspace/global templates (templates are workspace-scoped).
- Migrating existing sessions or persisted trust state.

## Decisions

### D1 — Template model and built-in Default

```rust
pub struct TemplateId(pub u64); // 0 = Default, custom ids >= 1

pub enum TemplateKind { Explorer, Implementer, Reviewer, Customization }

pub struct ToolSwitches {
    pub read: bool, pub bash: bool, pub powershell: bool, pub edit: bool,
    pub write: bool, pub grep: bool, pub find: bool, pub ls: bool,
    pub ask_user: bool, pub handoff_to_implement: bool,
}

pub struct AgentTemplate {
    pub id: TemplateId,
    pub name: String,
    pub kind: TemplateKind,
    pub system_prompt: String, // empty = no flag, pi default prompt
    pub tools: ToolSwitches,
    pub trusted: bool,
}
```

- `TemplateKind` is a label only; no preset mapping is applied when the type
  changes.
- Default template is synthesized in memory, never written to disk:
  `id = 0`, `name = "Default"`, `kind = Customization`, empty prompt,
  `read/bash/edit/write` + `ask_user` + `handoff_to_implement` enabled,
  remaining built-ins disabled, `trusted = true`.
- Custom templates get service-assigned ids; id allocation is
  `max(existing custom ids) + 1` (never reused for the lifetime of the loaded
  file; `0` is reserved for Default). A custom template named `Default`
  (after trimming) is rejected.
- Sessions do not store a template reference; the resolved recipe is consumed
  at spawn (same rationale as the earlier `LaunchTrust` "consumed at spawn"
  decision: no second source of truth, templates can be edited/deleted without
  rewriting running sessions).

*Rejected*: type-driven presets — they create a second truth (the preset
values vs the user's edited values) and need UI rules for "reapply preset".
*Rejected*: persisting Default — a hand-edited/deleted Default would make the
guaranteed baseline disappear; the always-available in-memory template keeps
the picker non-empty.

### D2 — Persistence through `service_config`, bound on workspace open

- `agent-subsystem` is the sole writer of
  `<workspace>/.balabala.agent.json` via `service_config::save/load`
  (`service_id = "agent"`). The envelope value is a list of custom templates;
  Default is never included.
- The file is created lazily on the first accepted custom-template save.
- Missing/unreadable/unparseable/unknown-version file → no custom templates
  (Default only), logged, workspace opening unaffected. Semantic load errors
  (duplicate ids/names, reserved name, empty name) are treated the same way:
  log and fall back to Default only so the service never serves ambiguous
  state from a hand-edited file.
- Write failure follows the workspace persistence discipline: keep the
  in-memory change, do not panic, surface a failure notice naming the
  operation.
- Workspace directory binding follows the `sync_missive_workspace` precedent:
  after `VmEffect::OpenLanded(path)`, the shell sends the path to the agent
  service (`BindWorkspace`); the service loads that workspace's file,
  replaces its custom template list, and publishes the template list. Template
  saves before any bind are rejected ("no workspace open"). Writes are issued
  off the actor's async path with `spawn_blocking` (as cpp does for its config
  write) or synchronously by the service handler; the chosen implementation
  keeps the single-writer discipline and bounded reply.

*Rejected*: having `workspace-subsystem` write the file — it creates a
service-to-service dependency or a shell message relay and contradicts the
existing `service-config` single-writer rule. *Rejected*: storing templates in
`balabala.solutions.json` or the workspace marker — both are owned by other
domains and the marker explicitly must not gain service config sections.

### D3 — Validation and CRUD contract

- Service asks: save (create/update by presence or absence of id) and delete,
  plus a template-list read (and push/snapshot for observers).
- Validation (service-side, before mutating anything): trimmed name non-empty,
  name not equal to `Default`, name unique among templates after trimming;
  delete/update require an existing custom id and reject Default.
- Update preserves the id; create allocates a new id. Rejected requests leave
  state and file untouched.
- Delete only removes the template from the list and persists; running
  sessions that used it are not touched.
- Template list is Default first, then custom templates in stored order.

### D4 — Single session entry and template picker

- `workspace-subsystem` retires `ACTION_AGENT_CREATE_TRUSTED`; project and
  worktree nodes declare one view-executed `agent.create` (`+ agent`) entry.
  Invoking that action id against the workspace service is still rejected
  (unchanged "view-executed actions produce no message" behavior).
- View activation produces `WorkspaceOverviewEvent::NewAgent(location)`
  (no trust boolean). The app forwards to the sessions VM / agent service as a
  "begin create" request carrying the location.
- The agent service owns the template list, so it shows the picker using the
  existing dialog module: `DialogSpec::Select` with options
  `{id = template id string, label = template name}` (Default first, custom
  templates in list order), under a dedicated `DlgKey` (e.g. `Create`; a
  single picker slot, a new activation replaces the in-flight picker, mirroring
  the "repeated activation replaces in-flight dialog" pattern). The dialog
  message can hint the selected template's type/trust if desired, but the
  option id is the stable template id.
- Feedback on `AgentMsg::DialogFb`: `Confirm + Some(id)` resolves the template
  id and creates the session with that template's recipe and the stored
  location; `Cancel` / timeout / unknown id → no session, no state change.
- If the selected template was deleted between confirm and lookup, creation
  fails through the existing create-failure path (no session row, failure
  notice naming the operation). Since templates are consumed at spawn, there
  is no race after resolution.
- `Create` request carries `template_id` instead of `LaunchTrust`; the service
  resolves the template inside the actor mailbox (single writer) and builds
  the launch recipe for the factory.

*Rejected*: per-template menu entries — needs workspace-subsystem to know
agent templates or a shared template snapshot in node actions, and scales the
menu with template count. *Rejected*: adding a template editor dialog — the
dialog module has Confirm/Input/Select only; the multi-field editor lives in
the configuration panel.

### D5 — Launch recipe translation

On create the service snapshots the resolved template into `LaunchOpts`:

```rust
pub struct LaunchRecipe {
    pub trusted: bool,
    pub system_prompt: String,
    pub tools: ToolSwitches,
}
```

- **Trust**: `trusted = true` → `--approve`; `false` → `--no-approve`. The
  flag belongs to that process; nothing is persisted. (Replaces the old
  `LaunchTrust::Default` "no flag" semantics with an explicit boolean as the
  template is the authority.)
- **System prompt**: non-empty → write the prompt text to a uniquely named
  temp file and pass `--system-prompt <path>` (pi reads the file contents);
  empty → no flag. The `RpcSessionIo` holds the staged file guard and removes
  it when the session closes/drops. This avoids pi's `<text|path>` ambiguity
  (text matching an existing path would be read as a file) and Windows
  command-line length limits.
- **Tool allowlist**: collect the names of enabled built-in tools in a stable
  order (`read, bash, powershell, edit, write, grep, find, ls`) plus enabled
  injected tool names (`ask_user`, `handoff_to_implement`). When non-empty pass
  `--tools <comma-separated names>` (plain allowlist — it replaces pi's
  selection, so every enabled tool, injected included, must be named). When
  no tool is enabled pass `--no-builtin-tools` with an empty injected
  manifest, which keeps extension/custom/mcp behavior aligned with "MCP
  unaffected" while disabling all built-ins and leaving no injected tools.
- **Injected manifest**: `spawn_pi_session` filters the `ToolInjection.tools`
  list by `ask_user` / `handoff_to_implement` switches; disabled tools are
  absent from the manifest (and therefore from the model's declarations and
  prompt snippets). The executor dispatch stays the same and is unreachable
  for omitted tools.
- **Argument order**: bridge args (first `-e`) → trust-report extension →
  template tool flags / staged prompt path → trust override, keeping existing
  `bridge_injection.rs` ordering assertions meaningful.
- **MCP**: no `mcp__` entry is added; pi's behavior of keeping MCP tools
  outside the allowlist is preserved.

*Rejected*: `+name/-name`/`--exclude-tools` deltas (T2) — they leave the
effective tool set dependent on the user's pi `defaultTools` and make the UI
switches unverifiable. Absolute allowlist matches the declarative template
model.

### D6 — Published template list and configuration panel

- The agent service publishes the template list alongside its session
  projection (a separate snapshot/push payload, e.g. `TemplatesView`), updated
  on bind, save, and delete; the sessions domain VM mirrors it in its snapshot
  so the view reads through the existing view-model role discipline.
- New configuration panel registered in `View > Settings…` at assembly time
  (release-level, like `cpp.clangd` / `app.general`), id e.g.
  `agent.templates`, title `Agent Templates`. The panel view lives in
  `agent-subsystem` behind a host trait (mirroring `ClangdConfigHost`) whose
  bin-side implementation reads the mirrored template list and submits
  save/delete asks to the service.
- Panel layout: Default row is listed read-only (no edit/delete action); custom
  templates have edit/delete; a create/edit form exposes name, type, system
  prompt (multi-line), the ten tool switches, and the trust switch. Saving
  goes through the service; row-level rejection reasons and service failure
  notices are surfaced without the panel writing files itself.

### D7 — MCP exploration (future work, no behavior change now)

- pi reads MCP servers from `~/.pi/agent/mcp.json` (user) and
  `<cwd>/.pi/mcp.json` (project, **only when the project is trusted**). There
  is no CLI flag to inline server definitions; `pi mcp add` only edits files.
- Candidate per-template MCP injection routes:
  1. Generated `mcp.json` + `--agent-dir <temp>`: `--agent-dir` also controls
     settings/auth/resources; pointing it at an empty dir loses the user's
     credentials/settings unless copied/symlinked — high cost.
  2. Writing project `.pi/mcp.json`: pollutes the workspace, is trust-gated,
     and cannot isolate multiple templates.
  3. Connecting MCP from the tool-bridge extension and registering the tools
     as custom tools: controllable per session, but bypasses pi's built-in
     MCP exposure/codemode/tool_search/resource tools and needs an upstream
     interface evaluation — a future spike.
- Flag interaction: `--tools` plain allowlist keeps MCP tools unless an entry
  starts with `mcp__`; disabling MCP requires `--exclude-tools 'mcp__*'` or
  `--no-mcp`. The template tools design adds no `mcp__` entries, so MCP
  behavior is unchanged this round.
- Trust coupling: `trusted = false` → `--no-approve` makes pi ignore project
  `.pi/mcp.json`; any future project-level MCP field must decide explicitly
  whether it is subject to the template trust flag.

## Risks / Trade-offs

- **Authoritative allowlist vs pi defaults**: a template pins the known tool
  set; pi's future built-in tools (or a user `defaultTools` setting such as
  `+codemode`) do not appear unless the template model/UI adds them →
  mitigations: Default documents the current defaults, and adding a tool to
  `ToolSwitches` is an additive change; users can still select a template that
  enables them once exposed.
- **`--tools` replaces custom/extension tools**: forgetting to include the
  injected tool names would silently disable `ask_user`/`handoff_to_implement`
  → mitigation: one assembly function combines both groups, and tests assert
  argv/manifest for enabled and disabled combinations.
- **Staged prompt file cleanup**: a crash can leave temp files behind →
  mitigation: unique temp name, guard removes it on close/drop, OS temp
  cleanup covers crashes. Argument-order tests pin the path to an existing
  file at spawn time.
- **Retiring the trust entries**: any code/tests still calling
  `LaunchTrust`/`agent.create_trusted` must move to `template_id`; the
  create-failure path already exists for unknown/invalid targets.
- **Hand-edited config file**: invalid semantic entries fall back to Default
  only (logged), which could look like data loss after a hand edit →
  documented behavior, validation on save prevents producing such files from
  the app.
- **Project-local `.pi/mcp.json` silently ignored for untrusted templates**:
  pi's own trust rule; recorded in D7 for when MCP injection is designed.
