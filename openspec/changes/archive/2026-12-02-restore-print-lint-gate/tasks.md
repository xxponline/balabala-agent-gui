# Tasks

## 1. `service-core` bootstrap outlet

- [x] 1.1 Create `crates/service-core/src/bootstrap.rs` with
      `pub fn bootstrap_warn(tag: &str, msg: &str)` writing
      `[{tag}] {msg}\n` via `std::io::stderr().lock()` (ignore the
      `Write` result), carrying an fn-level
      `#[allow(clippy::print_stderr)]` and a module doc stating that it
      serves only paths where no logger exists by definition; add
      `pub mod bootstrap;` plus a re-export in `lib.rs` and extend the crate
      header list with one line describing the outlet — verify
      `cargo clippy -p service-core --all-targets` exits 0 (the workspace
      `deny` proves the attribute placement is effective) and
      `cargo test -p service-core` passes
- [x] 1.2 Add a source-scan guard test alongside the existing
      `tests/log_guards.rs` style asserting the exemption is granted once:
      `service-core` contains exactly one `#[allow(clippy::print_*` and
      `crates/service-plugin/src/log_forward.rs` contains no
      `eprintln!`/`println!` — verify the guard fails when a raw print is
      temporarily added to either crate and passes after it is removed

## 2. `logging` delegates to the shared outlet

- [x] 2.1 Rewrite `funnel::bootstrap_warn(msg)` as
      `service_core::bootstrap_warn("logging", msg)` and delete its own
      fn-level `#[allow]`; keep the three call sites (`lib.rs:100`,
      `funnel.rs:110`, `funnel.rs:132`) unchanged in wording — verify
      `cargo clippy -p logging --all-targets` exits 0 and
      `cargo test -p logging` (including `funnel` and `spec_spots`) passes
- [x] 2.2 Add a degradation-path test that builds a `Funnel` with an
      un-writable log directory and asserts the process still starts and the
      diagnostic line keeps the `[logging] ` prefix (capture it the way the
      outlet writes, e.g. a self-exec subprocess or a redirected stderr
      check) — verify the test asserts exactly one stderr line per
      degradation event, no duplication from the delegate

## 3. `service-plugin` logger-bootstrap diagnostic

- [x] 3.1 Replace the `eprintln!` at `crates/service-plugin/src/log_forward.rs:63`
      with `service_core::bootstrap_warn("service-plugin", …)` keeping the
      message text, and remove the ineffective statement-level
      `#[allow(clippy::print_stderr)]` at line 62 — verify
      `cargo clippy -p service-plugin --all-targets` exits 0 (this crate is
      one of the two failing at HEAD) and that rustc no longer reports
      `unused attribute` for that file
- [x] 3.2 Extend the existing `log_forward` tests so the "log slot already
      owned" branch is exercised once through the installer and produces no
      `log::` recursion (the `Once` guard means at most one warning per
      image) — verify `cargo test -p service-plugin` passes with the
      mock-sink tests unaffected

## 4. Build-time directives move to the build script

- [x] 4.1 In `crates/service-plugin/src/build.rs` add
      `pub fn contract_source() -> Option<PathBuf>` (reads
      `CARGO_MANIFEST_DIR`, delegates to
      `service_core::fingerprint::contract_src_from`) and delete the
      `println!("cargo:rerun-if-changed=…")` from `emit_fingerprint`, which
      keeps computing the fingerprint and returning it — verify
      `cargo clippy -p service-plugin --all-targets` exits 0 and that this
      crate contains no `#[allow(clippy::print_stdout)]`
- [x] 4.2 Add unit tests for `contract_source()`: returns `Some` for a
      fixture manifest with a reachable `contracts/src` and `None` when
      absent — verify `cargo test -p service-plugin` passes and the existing
      `write_fingerprint` / `write_contract_name` tests still pass untouched
- [x] 4.3 Update `crates/example-plugin/build.rs` to print the directive
      itself from a `cargo:`-prefixed literal
      (`println!("cargo:rerun-if-changed={}", src.display())`) before calling
      `emit_fingerprint()` / `emit_contract_name("demo")` — verify
      `cargo build -p example-plugin` succeeds and emits
      `plugins/libexample_plugin.{dylib,dll,so}` as before
- [x] 4.4 Update the module header template in
      `crates/service-plugin/src/build.rs:5-10` so the copy-paste snippet
      matches the new `example-plugin/build.rs` verbatim — verify the two
      blocks are identical (read them side by side) so a future plugin
      author copying the template stays gate-clean
- [x] 4.5 Prove the rebuild trigger survived the move: touch a file under
      `crates/contracts/src`, run `cargo build -p example-plugin -vv`, and
      confirm the plugin's build script re-runs — verify a stale-fingerprint
      regression would be caught here (no re-run means the directive was
      lost)

## 5. Deterministic dependency pin

- [x] 5.1 Change the `pi-shell-rs` dependency URL from `ssh://` to
      `https://` **and add**
      `rev = "7dc431ea974aa72d742861b88c5f6b116c60b232"` in the same edit,
      rewriting the adjacent comment (the scp-form caveat is unrelated to
      https) — verify `git diff Cargo.lock` shows only the `source =` line
      changing from `git+ssh://` to `git+https://` with the commit hash
      unchanged, and `cargo metadata --locked` succeeds
- [x] 5.2 Correct the `.cargo/config.toml` comment so it states that
      `net.git-fetch-with-cli` is a local convenience and anonymous https
      needs no ssh-agent — verify `SSH_AUTH_SOCK= cargo fetch` completes on a
      cleared cache (e.g. after `cargo clean -p pi-shell-rs`)

## 6. CI print gate

- [x] 6.1 Create `.github/workflows/lint.yml` (first workflow in the repo):
      `push` + `pull_request`, `macos-latest`, checkout, stable toolchain
      with the `clippy` component, then
      `cargo clippy --workspace --all-targets --locked` — verify the YAML
      parses and the workflow run is green on the branch containing groups
      1–5
- [x] 6.2 Name and comment the job as a print gate only (no `cargo test`,
      no `-D warnings`), pointing at the deferred test matrix in
      `Docs/pending-decisions.md` so a green run is not mistaken for a
      regression run — verify the job name and step command match the
      description
- [x] 6.3 Negative control: on a scratch branch add a `println!` to a
      production path, push, and confirm the check fails naming that file and
      line, then revert — done 2026-12-02 on `scratch/print-gate-check`
      (branch deleted afterwards): the clean commit produced run 46860832777
      = **success**; adding one `println!` produced run 46863443563 =
      **failure** at the step `cargo clippy --workspace --all-targets`
      (exit 101). Caveat worth knowing: GitHub's annotation is only the
      generic "Process completed with exit code 101" — plain `cargo clippy`
      emits no `::error` workflow command, so the file:line is in the step
      log, not a code annotation (local same-command reproduction prints
      `crates/service-core/src/state.rs:70:5`); a true line annotation would
      need `--message-format=json` or a rust problem matcher"

## 7. Ledger closeout

- [x] 7.1 Update `Docs/pending-decisions.md`: the "生产运行时散落的
      println!/print! 清理" section status moves from 已定路线 to landed with
      the change name recorded; keep the clippy rule matrix and both gotcha
      tables as reference, and leave the CI matrix, 109-warning and
      log-pipeline-deviation sections untouched — verify the file still has
      one section per pending item and no claim that the gate "fails at HEAD"

## 8. Integration verification

- [x] 8.1 Run `cargo clippy --workspace --all-targets` and
      `git diff --stat` against HEAD — verify exit code 0, that the diff adds
      no `#[allow(clippy::print_*)]` anywhere, and that warning count did not
      grow (baseline 109 at HEAD)
- [x] 8.2 Run `cargo test --workspace` — verify the result matches the
      recorded baseline (485 passed, 0 failed), with no new platform-specific
      failures after the https pin switch
- [x] 8.3 Smoke the log pipeline end to end: start the app, confirm
      `logging initialized` lands in the JSONL and the debug build still
      mirrors to stderr — verify the change is behavior-neutral for
      records, filtering, rotation and the viewer (spec
      `logging` requirements other than the modified one)

## Workflow follow-up

- Review, then archive the change so the `logging` delta (1 MODIFIED +
  2 ADDED requirements) merges into `openspec/specs/logging/spec.md`.
- After archiving, confirm the main spec contains the bootstrap-exception and
  automated-check requirements, and re-verify the CI job runs on the next
  push.
