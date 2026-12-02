# Design

## Context

The gate is `[workspace.lints.clippy] print_stdout/print_stderr = "deny"`
(`Cargo.toml`), inherited by all 16 members via `[lints] workspace = true`.
It currently fails at HEAD on two sites in `crates/service-plugin`
(`log_forward.rs:63`, `src/build.rs:40`) — see `proposal.md` for motivation.

Facts measured while planning (all reproducible; recorded in
`Docs/pending-decisions.md`):

- **The exemption rule is conjunctive.** Clippy exempts a print only when the
  compilation unit is the package's build script **and** the format literal
  starts with `cargo:`. Verified with five control crates: `service-manager/build.rs`
  (3 prints, all `cargo:`) reports nothing; a build script printing
  `eprintln!("…")` fails; and `service-plugin/src/build.rs` — build-time code
  compiled as a **lib module** — fails despite printing a `cargo:` directive.
  The exemption follows the unit, never the file name.
- **`src/build.rs` cannot be runtime code.** Every entry point begins with
  `env::var("OUT_DIR").expect("OUT_DIR available to build.rs")`; its public
  surface is `emit_*` / `write_*` plus two file-name constants.
- **One bootstrap outlet already exists.** `logging::funnel::bootstrap_warn`
  (`pub(crate)`, fn-level `#[allow]`, hard-coded `[logging] ` prefix) serves
  three call sites: `logging/src/lib.rs:100`, `funnel.rs:110`, `funnel.rs:132`.
  Its plugin-side twin `log_forward.rs:63` hand-rolls an `eprintln!` whose
  `#[allow]` sits on the macro statement, which rustc ignores (and reports
  `unused attribute`).
- **The bootstrap branch has no leveled channel by definition.** It runs when
  `log::set_logger(&FORWARDER)` fails, i.e. the `log` slot belongs to someone
  else; `service-plugin` may not depend on `logging` (design D11 restricts it
  to `contracts + core`). So the old ledger note "prefer a log call once the
  logging system is available" could never apply.
- **`service-core` is the shared lower bound**: zero dependencies, already
  used by both `logging` and `service-plugin`, already opted into the gate.
- **The upstream pin is unpinned by commit.** `Cargo.toml` declares
  `pi-shell-rs = { git = "ssh://…", features = ["gpui-support"] }` with **no
  `rev`**; `Cargo.lock` resolves to `7dc431e` (2026-12-01). The repository's
  default branch is `master`, and during this planning session `master` moved
  three times (`c6c7f19` 14:25, `8c6fdc4` 16:56 — a feature commit
  `feat(host-session-api)`, `4893e87` 17:21). `7dc431e` is an ancestor of the
  current `master`, so it is fetchable, but any re-resolution jumps forward.
- `.cargo/config.toml` sets `net.git-fetch-with-cli = true` because libgit2
  could not use the local ssh-agent; the note in `Cargo.toml` attributing the
  `ssh://` form to a Cargo limitation is about scp-style `git@host:path` URLs
  and does not argue against `https://`.
- There is no CI configuration at all (`.github/` does not exist).

## Goals / Non-Goals

**Goals:**
- `cargo clippy --workspace --all-targets` exits 0 with **zero new**
  `#[allow(clippy::print_*)]` added anywhere in the workspace.
- Exactly one function in the workspace holds the raw-stderr exemption, and
  both images (host, plugin) reach it.
- Build-time directive printing lives where the gate already accepts it, so
  no argument with the tool is needed.
- Dependency resolution stays bit-for-bit on `7dc431e` across the URL switch.
- The gate has an automated execution venue that works without secrets.

**Non-Goals:**
- The 109 existing clippy warnings (pending decision, becomes a prerequisite
  only if the job later adds `-D warnings`).
- A test-running multi-platform matrix (pending decision).
- The two log-pipeline deviations found alongside this work (blank line per
  record; empty `tag` from `gpui-pre-util`'s path assumption) — separately
  ledgerred, deliberately not part of these requirements.
- Any change to record shape, level filtering, rotation, ring retention or
  the log viewer.

## Decisions

### D1 — The bootstrap outlet lives in `service-core`

`service_core::bootstrap_warn(tag, msg)` becomes the workspace's single
sanctioned raw-stderr site. `core` is the only crate both `logging` and
`service-plugin` already depend on, it stays zero-dependency (std only), and
it already inherits the gate, so the `#[allow]` is visible where the rule is
declared.

Alternatives considered:
- *Keep a per-crate `#[allow]` at each site* — minimum diff, but leaves two
  (soon three) independent justifications for the same exception, and the
  existing one is silently broken.
- *Make `logging::bootstrap_warn` public and use it from the plugin* — blocked
  by design D11 (`plugin → contracts + core`), and would need `plugin ->
  logging`, inverting the direction `logging -> core` already establishes.
- *Buffer the diagnostic and surface it in the debug console* — the branch
  happens precisely when plugin records do not reach the host pipeline, so it
  needs a channel that is by then known to be absent; introducing a
  cross-image static for one scaffold warning is D12-class ABI complexity.
- *A dedicated `bootstrap` crate* — a whole workspace member for one function.

### D2 — `logging` keeps a thin private wrapper

`funnel::bootstrap_warn(msg)` becomes `service_core::bootstrap_warn("logging",
msg)` rather than rewriting the three call sites. The outlet writes
`[{tag}] {msg}\n` through `std::io::stderr().lock()` — same lock-and-write
shape the current implementation uses, which keeps the line atomic against
other stderr writers. The outlet never consults `log::` (no recursion, no
dependency on a logger that may not exist), and its exemption is fn-level —
measured to be one of the two placements rustc actually honors, alongside a
block-wrapped statement.

### D3 — Move directive printing to the caller's build script

New shape:

```rust
// crates/service-plugin/src/build.rs — no printing at all
pub fn contract_source() -> Option<PathBuf>;   // reads CARGO_MANIFEST_DIR, wraps fingerprint::contract_src_from
pub fn emit_fingerprint() -> String;           // writes $OUT_DIR files, returns the fingerprint
pub fn emit_contract_name(name: &str);
```

```rust
// crates/example-plugin/build.rs — a real build-script unit
fn main() {
    if let Some(src) = service_plugin::build::contract_source() {
        println!("cargo:rerun-if-changed={}", src.display());
    }
    service_plugin::build::emit_fingerprint();
    service_plugin::build::emit_contract_name("demo");
}
```

`contract_source()` reads the env var itself (like its siblings) so the
template stays three lines and plugin authors need only
`service-plugin` in `[build-dependencies]`; `emit_fingerprint()` keeps its
`String` return so a caller that wants `cargo:warning=fp=…` can add it.

Alternatives considered:
- *Return `Vec<String>` and forward it* — **does not work**: the gate inspects
  the format literal, so `println!("{d}")` still fails. Only a literal that
  itself begins with `cargo:` is exempt.
- *`emit_fingerprint(out: &mut dyn Write)`* — the printing call site would
  still sit in a lib unit, so it is still flagged; it also widens the API for
  no benefit.
- *Put `service-core` in every plugin's `[build-dependencies]` and call
  `service_core::fingerprint::contract_src_from` directly* — this is exactly
  what `service-manager/build.rs` does, so it is consistent, but it makes
  plugin authors declare two build dependencies for a one-line template.
- *Add a module-level `#![allow(clippy::print_stdout)]` to `src/build.rs`* —
  cheapest fix, and the in-repo style has a precedent for file-level allows,
  but it keeps the gate and the spec in disagreement rather than resolving it.
  Rejected because the user confirmed no third-party plugin authors exist, so
  the API change costs one file.

### D4 — The URL switch must carry an explicit `rev`

Switch `git = "ssh://…"` to `git = "https://…"` **and** add
`rev = "7dc431ea974aa72d742861b88c5f6b116c60b232"` in the same edit, then
confirm the `Cargo.lock` diff changes only the `source =` line, not the hash.

Changing the source id invalidates the lock entry, and with no `rev` cargo
re-resolves to the default branch (`master`), which moved three times during
planning — including a feature commit (`add-host-session-api`). That is the
same class of surprise as commit `294eb9e` ("跟进上游签名变更"), and it would
ride into a change whose subject is lint hygiene. The explicit rev also makes
future upgrades a deliberate one-line edit.

`net.git-fetch-with-cli = true` stays; its comment is corrected to say it is a
local convenience (ssh-agent keying) and is no longer required for anonymous
https fetches.

### D5 — One macOS lint job, print gate only

`.github/workflows/lint.yml`: `pull_request` + `push`, `macos-latest`,
stable toolchain with the `clippy` component, then
`cargo clippy --workspace --all-targets --locked`. No `-D warnings`, no
`cargo test`. `--locked` is safe here only because the job is added after the
pin switch (Migration Plan step 5): added earlier it would fail on the
intentional lock rewrite.

Alternatives considered:
- *`ubuntu-latest`* — cheaper on GitHub's billing, but `gpui`/`gpui-kit`
  build scripts probe system libraries (X11/wayland/alsa) that a runner lacks;
  a first workflow should not start with a dependency-provisioning problem,
  and macOS matches the development host and the app's primary target.
- *`-D warnings`* — would make the pending 109-warning cleanup a hard
  prerequisite and grow this diff roughly 50×, burying the two real fixes.
- *Add a `ci-quality-gates` capability* — deferred: today there is one job,
  and the promise it enforces ("A lint gate SHALL prevent reintroduction")
  already belongs to `logging`. Revisit when the test matrix or the warning
  cleanup lands, at which point there are enough requirements to be cohesive.
- *Cross-target clippy (`--target x86_64-unknown-linux-gnu` /
  `-pc-windows-msvc`)* — both targets exist locally in `target/`, but
  `--all-targets` plus cross clippy needs target std on the runner and is
  really the first slice of the deferred test matrix.

### D6 — Verification is by exit code, not by grep

Acceptance is `cargo clippy --workspace --all-targets` → exit 0 plus
`git diff` showing no added `#[allow(clippy::print_*)]`. A grep-based
"no raw prints" task is deliberately avoided: the correct statement is that
raw prints exist only inside the one exempted function.

## Risks / Trade-offs

- **[Lock re-resolution silently upgrades `pi-shell-rs`]** → D4: explicit
  `rev` in the same edit; assert the `Cargo.lock` diff is scheme-only; run
  `cargo test --workspace` after the switch, not before.
- **[Plugin loses `cargo:rerun-if-changed`, so `contracts/src` edits stop
  triggering rebuilds and a stale fingerprint is reused silently]** → the
  directive moves to `example-plugin/build.rs` (the only consumer); the
  template doc comment in `src/build.rs` shows it; add a build-behaviour
  check: touch a file under `contracts/src`, rebuild, confirm the plugin
  re-runs its build script.
- **[The new CI job green-lights code whose tests were never run]** → stated
  in the job name and comment as a print gate only; the test matrix is an
  explicit pending decision with its own spike gate (whether headless
  `gpui-kit` windows start on a runner).
- **[macOS-only clippy misses prints inside `cfg(windows)` / `cfg(not(macOS))`
  code paths, which this repo does have]** → recorded as a known hole;
  cross-target clippy is the cheap follow-up once the runner provisions
  target std.
- **[`service-core` widens from "framework vocabulary" to "vocabulary +
  bootstrap outlet"]** → accepted: it is the only crate both images share,
  the addition is one std-only function, and its module doc states the
  constraint that keeps it from growing ("no logger exists at this point").
- **[Statement-level `#[allow]` trap recurs elsewhere]** → the surviving
  exemption is fn-level and unique; the truth table now sits in
  `Docs/pending-decisions.md` so a future author finds it before guessing.
- **Trade-off: `contract_source()` + `emit_fingerprint()` both locate
  `contracts/src`** → duplicate work per build (a directory walk plus hash of
  one file, build-time only); accepted to keep the plugin template short.

## Migration Plan

Ordered so each step is independently revertable:

1. `service-core`: add the bootstrap outlet (additive; nothing changes).
2. `logging`: delegate `bootstrap_warn`; verify the three existing call sites
   still print the same lines.
3. `service-plugin`: `log_forward.rs` calls the core outlet; delete the dead
   statement-level `#[allow]`.
4. `service-plugin` + `example-plugin`: build API split, template doc update.
   Gate now exits 0 — this commit is the acceptance checkpoint.
5. Pin switch (https + explicit `rev`), lock diff check, full `cargo test
   --workspace`.
6. `.github/workflows/lint.yml`; confirm it fails on a deliberately added
   `println!` in a scratch branch, then passes again.
7. `Docs/pending-decisions.md`: mark the print section landed; keep the C-4 /
   C-5 entries.

Rollback: steps 5 and 6 revert alone without touching the code fixes; steps
1–4 are additive except the plugin build template, which is in-repo only.

## Open Questions

- Should the job also run `cargo fmt --check`? It does not affect the specs,
  the approach, or the task breakdown; decide at apply time.
- Should `contract_source()` be public API or `pub(crate)`-equivalent behind a
  feature? Irrelevant while there is one consumer; revisit when plugin authors
  return.
