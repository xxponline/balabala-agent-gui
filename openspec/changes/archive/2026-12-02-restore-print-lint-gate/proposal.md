# Proposal

## Why

The workspace lint gate (`clippy::print_stdout` / `print_stderr = "deny"`,
adopted by change `add-core-logging` to implement the logging spec's
"A lint gate SHALL prevent reintroduction") fails at HEAD: `cargo clippy
--workspace --all-targets` exits 101 on two violations in
`crates/service-plugin`. A gate that is always red enforces nothing — every
new stray print hides inside a failure that is already normal, so the
guarantee the spec states is currently nominal. Both violations also sit
exactly where the gate and the spec disagree: the spec exempts "build
scripts", while the gate exempts only `cargo:`-prefixed output emitted from
a build-script compilation unit, and neither statement covers a logger that
fails to install and therefore has no leveled channel to report through.

## What Changes

- Fix both violations so the gate passes **without adding any new
  `#[allow(clippy::print_*)]`**:
  - Add one sanctioned bootstrap outlet in `service-core`
    (`bootstrap_warn`) — the only place allowed to write raw stderr, for the
    paths where by definition no logger is installed. `logging`'s existing
    private equivalent delegates to it, and `service-plugin`'s
    "Forwarder did not take over" diagnostic calls it instead of
    hand-rolling an `eprintln!`.
  - **BREAKING** (plugin build template only, no third-party plugin authors
    exist): `service_plugin::build::emit_*` stops printing `cargo:`
    directives; the caller's real build script prints them, where the gate
    already exempts protocol output. `crates/example-plugin/build.rs` and
    the module's template doc comment are updated in the same change.
- Delete the ineffective statement-level `#[allow]` on the `eprintln!`
  macro invocation (rustc ignores it and additionally emits
  `unused attribute`).
- Switch the `pi-shell-rs` git pin from `ssh://` to `https://` — anonymous
  read access and the absence of private transitive git dependencies were
  verified — so CI needs no deploy key.
- Add a CI job that runs `cargo clippy --workspace --all-targets`
  deliberately **without** `-D warnings`, giving the lint gate an execution
  venue instead of relying on someone running it locally.
- Explicitly out of scope, recorded as pending decisions: the 109 existing
  clippy warnings (required only if the job later adds `-D warnings`) and
  the three-platform test matrix.

## Capabilities

### New Capabilities

None. This change modifies an existing capability only; the CI job is the
execution venue for a gate the `logging` requirement already promises, so it
does not warrant a separate capability today.

### Modified Capabilities

- `logging`: The requirement "Production runtime output goes through the
  logging system" changes in three ways — (a) logger-bootstrap failures have
  a named exception routed through a single shared outlet rather than being
  unmentioned while code already does it; (b) the build-script exemption is
  stated as what the gate actually enforces (protocol output from a build
  script), removing the divergence where a human-readable build diagnostic
  fails a gate the spec says it should pass; (c) the lint gate is required
  to run as an automated check on every change, not only when a developer
  happens to invoke it.

## Impact

- **Crates**: `service-core` (new bootstrap outlet module, still
  zero-dependency), `logging` (`funnel::bootstrap_warn` delegates; call
  sites at `lib.rs:100`, `funnel.rs:110/132` unchanged in behavior),
  `service-plugin` (`log_forward.rs` diagnostic, `build.rs` emit API),
  `example-plugin` (`build.rs` prints its own `cargo:` directives).
- **Root**: `Cargo.toml` + `Cargo.lock` pin source line; new
  `.github/workflows/` lint job (first workflow in the repository);
  `Docs/pending-decisions.md` section status moves from "已定路线" to landed.
- **Verification**: `cargo clippy --workspace --all-targets` exits 0;
  `cargo test --workspace` stays green against the current baseline
  (485/0); plugin build still passes fingerprint verification — the
  `cargo:rerun-if-changed` directive must keep firing when `contracts/src`
  changes, otherwise plugin rebuilds silently reuse a stale fingerprint.
- **Not affected**: service routing/lifecycle semantics, the missive,
  asset, solution and language-service domains, the UI, and the log
  pipeline's record shape, filtering or retention.
