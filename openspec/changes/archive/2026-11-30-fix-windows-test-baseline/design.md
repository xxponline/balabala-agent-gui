# Design

## Context

See proposal.md - Why. The facts that shape this design:

- The20 stable reds come in five root-cause classes; panic evidence
  (not the archived labels) is authoritative — two offload-era labels were
  stale ("gpui 帧时序" is actually an id-separator mismatch, "~11 fake-pi"
  is now7).
- The fake-pi script is tiny: write `cwd` into `pwd.txt`, then loop — read
  one JSON line, extract `"id":"…"`, print
  `{"type":"response","id":"…","success":true,"data":{}}`. A sleepy variant
  sleeps1s before responding. The product spawns the stub as a **real child
  process** (`PiAgentShell` / embed spawn) with fixed args `--mode rpc`, so
  the stub must be a real executable on Windows — shell scripts are
  impossible (os error193).
- Three test sites write the stub today: `crates/agent-service/src/shell.rs`
  (`write_stub`), `src/app.rs` (plain + `fake-pi-sleepy` writers), and
  `tests/embed_layout.rs`.
- `Path::canonicalize` on Windows returns verbatim (`\\?\`) paths;
  `solution_config` submit canonicalizes before the service persists, so the
  prefix lands in `balabala.solutions.json`. The git module already strips
  this prefix for argv (`strip_extended_prefix`) — the same philosophy
  applies to persisted config.
- All other classes are test-side string construction (`format!("{}/…")`
  vs native join; hardcoded `project-name-/` prefix) or an uninvestigated
  byte-pattern miss in the example-plugin test.

## Goals / Non-Goals

**Goals:**

- `cargo test --workspace --no-fail-fast` reaches **zero stable failures**
  on Windows, with no loss of coverage (no `#[cfg(unix)]` gating).
- One shared fake-pi source of truth, behavior-parity with the shell script,
  usable from every package's tests without a pre-built binary in git.
- Solutions-file paths become plain on write and normalize on read (spec
  delta), without breaking no-op comparison against legacy prefixed files.

**Non-Goals:**

- The two pre-existing oscillating flakes
  (`input_spawns_followup_burst_ticks`, `tracked_clean_three_states`) —
  they are not Windows-specific and stay documented as-is.
- Normalizing path form in other stores (workspace history, asset cache
  keys) — they keep working with whatever form they have.
- Any product-facing UI, message-contract, or behavior change beyond the
  solutions-file path form.

## Decisions

### D1 fake-pi: shared Rust fixture compiled on demand (方案 i)

- Single source `tests/fixtures/fake_pi.rs`: parity behavior — writes
  `std::env::current_dir()` into `./pwd.txt`, then reads stdin lines,
  extracts the id between `"id":"` and the next `"`, prints the identical
  response line. The sleepy variant is selected by **its own executable
  file name** containing `sleepy` (spawn args are product-fixed, so no flag
  can carry it); the helper produces a second output copy under that name.
- Compile helper (duplicated per test site, ~15 lines each — the crate
  boundaries make a shared Rust module awkward: integration tests cannot see
  `#[cfg(test)]` lib items, and agent-service cannot depend on the root
  package): locate the shared source via workspace root, run
  `rustc --edition 2021 <src> -o <cache>`, cache keyed by source mtime +
  variant in the target/temp dir; compile to a unique temp file and rename
  so concurrent first-runs cannot clobber each other.
- *Alternative (ii) workspace bin crate* — rejected: `cargo test -p <pkg>`
  scoped runs would not build it, forcing the same fallback anyway.
  *(iii) checked-in .exe* — rejected: binaries in git, two platforms to
  maintain. *(iv) cfg(unix) gating* — rejected: loses exactly the session /
  embed / grid coverage Windows needs most.
- `rustc` availability: same dependency class as `git` (both come from the
  toolchain/PATH that already must exist to run the tests); helper fails
  loudly with the exact command if missing.
- **cwd assumption**: the script embedded an absolute `pwd.txt` path, the
  Rust fixture writes `./pwd.txt` relative to cwd. Each spawn site must set
  cwd to the stub directory (the shell record of `pwd` is cwd anyway, so any
  site where the old test passed had cwd == dir). Verified per site during
  implementation; a site that does not set cwd gets its assertion rethought
  rather than the fixture growing magic.

### D2 solutions-file plain paths: normalize at the two contract points

- `strip_verbatim_prefix(Path)` — `\\?\UNC\x` → `\\x`, `\\?\C:\…` →
  `C:\…`, otherwise unchanged (no-op off Windows).
- Apply at exactly two points: **persist** (service `on_create`, which also
  normalizes the incoming path *before* the no-op check so legacy prefixed
  entries compare equal against plain incoming paths) and **load** (solutions
  parse normalizes every historical entry). Canonicalize call sites in the
  panel stay untouched — the service contract guarantees the form regardless
  of caller.
- *Alternative: strip only at the panel's canonicalize sites* — rejected:
  it fixes today's callers but leaves the contract open to the next caller,
  and does not heal existing files on read.
- The file converges to plain on the next write; no migration pass.

### D3 id-construction fixes are test-side only

- B: replace `format!("{}/<child>", root.display())` with
  `root.join("<child>")` (native separators) wherever the test builds
  element ids that the view renders from `PathBuf` — the view's ids stay
  unchanged.
- D: replace the hardcoded `project-name-/` prefix with the prefix built
  from the fixture's actual root (the tests already compute the root for
  their `solution-name-…` id one line above).
- Both classes keep asserting the same behavior; only the expected string's
  construction becomes platform-correct.

### D4 example-plugin: spike first, three fallbacks

The byte pattern `FINGERPRINT\x00\tNAME\x00` is absent from the Windows DLL
(`patch_count == 0`). Implementation starts with a read-only spike (hexdump /
byte search for `NAME`, `FINGERPRINT`, `\t` neighborhoods) to learn the real
layout, then applies the first workable fix: (a) relax the matcher to a
shorter unique neighborhood (e.g., `NAME\x00` within N bytes after
`FINGERPRINT`), (b) patch a different stable marker the test actually
needs, or (c) if the bytes are genuinely unreachable on this toolchain,
replace byte-patching with a runtime export check that produces the same
"missing symbol refused" precondition. Timeboxed; the test's intent (prove
the loader refuses a wrong contract name) is preserved in every fallback.

## Risks / Trade-offs

- [`rustc` not resolvable under the test harness] → helper prints the exact
  failing command; same toolchain that built the tests must provide it.
- [Concurrent tests compiling the fixture simultaneously] → unique-temp +
  rename; the loser uses the winner's file.
- [A spawn site does not set cwd to the stub dir] → its `pwd.txt`
  assertion fails fast and visibly; fix that site's setup, not the fixture.
- [Load-normalizing legacy `\\?\` entries changes in-memory identity] →
  asset-cache keys keyed by the old form trigger one re-enumeration after
  the change; harmless and self-limiting. No-op comparison is explicitly
  covered by the new spec scenario.
- [D4 spike reveals an unfixable layout] → fallback (c) keeps the test's
  precondition intent; worst case the test is re-scoped in the change with
  a note rather than deleted.
- [Windows-only green hides Unix regressions] → the fixture and id fixes
  are written platform-neutrally; Unix behavior of the fixture replaces the
  script it supersedes, and CI-less local verification on this machine is
  the change's stated target.

## Migration Plan

None. The fixture replaces test-internal files at runtime; the solutions
file converges to plain form on the next write, and reads accept both forms
from the first run.
