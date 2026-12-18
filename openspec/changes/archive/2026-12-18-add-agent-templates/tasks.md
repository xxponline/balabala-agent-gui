# Tasks

## 1. Template model and contract

- [x] 1.1 Add the agent template vocabulary to `agent-subsystem` (`TemplateId`, `TemplateKind`, `ToolSwitches`, `AgentTemplate`, template list/snapshot view types) with serde support, and add the synthesized Default template recipe (id 0, name `Default`, type `Customization`, empty prompt, `read`/`bash`/`edit`/`write` + `ask_user` + `handoff_to_implement` on, trust on); verify unit tests cover Default's fields and `ToolSwitches` serialization round-trip.
- [x] 1.2 Add the template-lookup/CRUD payload types to `contract.rs` (list query, save request with optional id, delete request, `TemplateView`/snapshot push payload) and verify contract unit tests cover request/response shapes and error payloads.

## 2. Service template store, validation, and persistence

- [x] 2.1 Add `service-config` to `agent-subsystem` dependencies and implement the template store in `AgentService`: Default + custom list, load `<workspace>/.balabala.agent.json` on `BindWorkspace`, save/delete through the service with name/id validation, lazy file creation, Default never written, and publish template snapshot on bind/save/delete; verify unit tests cover fresh workspace, round-trip, renamed-id preservation, duplicate/empty/`Default` name rejection, Default update/delete rejection, and save-without-bound-workspace rejection.
- [x] 2.2 Handle unreadable/corrupt/unknown-version/semantically-invalid config files as Default-only (logged) without blocking workspace bind, and handle write failures by keeping the in-memory change plus a failure notice; verify tests cover corrupt file fallback and a write-failure path (unwritable path/temp dir) asserting no panic and in-memory state retained.
- [x] 2.3 Wire workspace-open binding in the shell (`sync_agent_workspace` on `OpenLanded` calling the sessions VM/service `BindWorkspace`), mirroring `sync_missive_workspace`; verify an integration test binds a temp workspace directory and observes its custom templates loaded/published.

## 3. Template-driven launch recipe

- [x] 3.1 Replace `LaunchTrust` with the resolved template recipe in `LaunchOpts`/`Create`, and update the session factory assembly (`spawn_pi_session` / `RpcSessionIo`) to apply: `--approve` vs `--no-approve`, staged temp file + `--system-prompt <path>` for non-empty prompts, and the `--tools` allowlist of enabled built-in + injected names (or `--no-builtin-tools` when none enabled); verify argv tests cover both trust flags, empty vs non-empty prompt, mixed enabled tools, and all-tools-off, and that argument ordering keeps the bridge `-e` first.
- [x] 3.2 Hold the staged prompt file guard with the session IO and remove it on close/drop; verify a test asserts the file exists at spawn with verbatim prompt contents and is removed after the session closes.
- [x] 3.3 Filter the `ToolInjection` manifest in `spawn_pi_session` by the template's injected tool switches (`ask_user`, `handoff_to_implement`) and verify tests assert disabled tools are absent from the manifest and enabled ones remain; update existing `agent-ask`/`agent-handoff`/bridge spawn tests for the new launch options.

## 4. Single session entry and template picker

- [x] 4.1 Retire `ACTION_AGENT_CREATE_TRUSTED` and the trust boolean from the workspace node actions, view activation, and `WorkspaceOverviewEvent::NewAgent` so project and worktree rows declare one `ExecutedBy::View` `agent.create` entry; verify `workspace-subsystem` contract/view tests assert one entry per row and that invoking it against the service still changes nothing.
- [x] 4.2 Extend `AgentService` with `BeginCreate(location)` opening the dialog module's `DialogSpec::Select` picker (Default first, custom templates in order) under a dedicated `DlgKey`, and handle `AgentMsg::DialogFb` to create with the confirmed `template_id`, ignore cancel/timeout, and fail with a notice when the template no longer exists; verify service tests cover confirm/cancel/timeout/deleted-template paths.
- [x] 4.3 Thread the new create path through `SessionsDomain`/sessions VM and `src/app.rs` (`create_agent(location)` from the single view entry) and remove `LaunchTrust` call sites; verify app/sessions tests cover creating via the picker with Default and a custom template, and confirm no session row appears on cancel/failure.

## 5. Agent Templates configuration panel

- [x] 5.1 Add the template list mirror to the sessions domain snapshot/push path and implement the `Agent Templates` panel view in `agent-subsystem` behind a host trait (read list, save create/update, delete; Default listed read-only with no edit/delete; form exposes name, type, system prompt, ten tool switches, trust); verify view tests cover Default read-only rendering and create/edit/delete dispatch through the host seam without direct file writes.
- [x] 5.2 Register the panel in `TerminalApp` assembly for `View > Settings…` (release-level, like `cpp.clangd`/`app.general`) with a bin-side host implementation submitting service asks and surfacing rejections/failures as notices; verify app tests assert the panel opens as a center tab after the console and its accepted changes update the mirrored list without restart.

## 6. Integration and regression

- [x] 6.1 Update all remaining tests and call sites referencing `LaunchTrust` / the trusted session entry (agent subsystem tests, missive/forward tests, `src/app.rs` gesture tests, workspace contract tests) and verify `cargo test -p agent-subsystem -p workspace-subsystem` passes.
- [x] 6.2 Record the MCP injection exploration and future spike signal in `Docs/pending-decisions.md`, and verify `cargo test --workspace` passes with the updated specs/tests (`openspec validate add-agent-templates --strict` clean).
