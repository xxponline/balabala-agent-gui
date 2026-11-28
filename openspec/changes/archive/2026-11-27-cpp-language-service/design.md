# Design

## Context

The template is the archived `add-lua-language-service` +
`lua-language-service-bus` pair: contract module in the service crate
(two asks, two tells, `OpResult` reply → failure notice, snapshot push
with phase-flip/≥1s throttle), `Service` impl with per-instance state and
a background worker, GUI mirrors + pending ledgers + watch handshake in
`src/service_layer.rs`, and a debug section as the end-to-end validator.
See proposal.md for motivation; specs carry the contracts.

Backend facts that shape this design (unlike emmylua, clangd is an
**external process**):
- clangd speaks LSP over stdio: `Content-Length`-framed JSON-RPC. The
  client must drive `initialize`/`initialized`, then either never open
  documents (symbol search only) or manage document lifecycle.
- Diagnostics are **pushed** (`textDocument/publishDiagnostics`) for
  files clangd parses; there is no pull sweep like emmylua's
  `diagnose_file`.
- Symbol search is a request/response (`workspace/symbol`) answered by
  clangd's own background index — the shell does not feed files.
- `lsp-types` is already in the lockfile (via gpui); tokio and serde_json
  are workspace-wide.

## Goals / Non-Goals

**Goals:**
- lua-bus parity surface: `set_roots` / `search` / snapshot push / status
- A correct, minimal LSP client: process spawn, initialize handshake,
  one request queue, one push accumulator — nothing more
- Binary resolution: configured directory → PATH → visible failure, with
  a non-silent fallback hint
- clangd path config through the `service-config` mechanism (first real
  consumer)
- UI thread never blocks on the process

**Non-Goals:**
- Hover, go-to-definition, completion, code actions (no documents are
  opened in v1 — see D2)
- `compile_commands.json` discovery / compile flags configuration
- `.cpp`/`.h` viewer handler (center-tabs unchanged)
- solution-service root injection (manual injection first, lua's path)
- Killing/restarting clangd on idle, crash-backoff policy beyond
  "report Failed" (v1: a dead process is a failed status)
- Windows/macOS/Linux install-location heuristics beyond PATH (no
  registry probing, no Xcode toolchain discovery)

## Decisions

**D1 — Crate shape: service + panel + debug view in one crate, wiring in
the binary.** Same as lua: `crates/cpp-language-service` holds contract,
service, resolution logic, the config panel entity, and the `CppIndexView`
debug entity; the binary adds factory adapters in `register_builtin()`
and the `service-config` registry. Rejected: splitting client into its
own crate — one consumer, premature seam (the private `backend.rs`
module is the seam).

**D2 — v1 opens documents transiently: didOpen → first diagnostics →
didClose (revised after real-clangd findings; flips the original
never-open version).** The client sends `initialize` with the injected
roots as workspace folders, then for every source file under the roots
sends `textDocument/didOpen` (content read from disk once), waits for
each file's **first `publishDiagnostics`** (its build-done signal —
clangd guarantees no diagnostic callbacks after close), then sends
`didClose` for all. `didChange`/`didSave`/versioning are still never
sent: there is no editor-side integration and files cannot change
mid-session (a new injection re-reads everything anyway).

Why the flip was mandatory (empirical, this machine's Apple clangd 21 +
llvm-project source reading — see Open Questions for the full root
cause): clangd's background index is **compilation-database-broadcast
driven** (never scans folders; a broadcast needs a file lookup, which
comes from opening/parsing), and clangd **never publishes diagnostics
for unopened files** (its diagnostic engine runs per open TU; the
background index collects symbols only). So the original never-open
client got zero symbols and zero diagnostics on real clangd.

Memory discipline (option B): `didClose` frees the TU's AST/preamble/
draft (`TUScheduler::remove`), while the **dynamic index keeps the
collected symbols/refs** (FileIndex has no removal API) and we **ignore
empty diagnostic pushes** (clangd sends one on close to clear the
client; within a session file content never changes, so an empty push
never represents a legitimate "now clean" transition — a new injection
clears the whole state anyway). Net effect: steady-state memory ≈
symbol slabs, diagnostics and search coverage retained. The close gate
is per-file first-push; if clangd is pathologically slow (>30s), only
files that did get their first push are closed (stragglers stay open)
and Idle is never blocked (Idle still marks handshake completion, so
queries during the open burst answer from partial state — spec
allows). Trade-offs kept from the original: no hover/completion
(lua parity), no document sync.

**D3 — Backend seam: private trait, process behind it.** `backend.rs`
defines the same private `Backend` shape the shell needs (start roots,
request symbols, take accumulated diagnostics, status), implemented by
`ClangdBackend` (process + framing). Public types (`SymbolHit`,
`CppDiagnostic`, `IndexStatus`, config DTOs) are the shell's; no
`lsp-types` type crosses the boundary (severity mapped to shell enum —
the emmylua precedent). Rejected: exposing `lsp-types` directly — it
would pin callers to a protocol-crate version.

**D4 — Threading: one reader + one opener thread per service
instance.** A dedicated reader thread owns the child's stdout: frames
responses, dispatches them to a pending-request map, accumulates pushes
into shared state (`Arc<RwLock<…>>`, per-instance), tracks the per-file
first-push close gate, and marks Idle on the initialize response. An
opener thread (D2) writes the `didOpen` burst (reads file contents),
waits for the gate (polling the shared seen-set, 30s cap), then writes
the `didClose` burst — both serialize writes through the child's stdin
mutex, so search requests from `handle()` interleave safely with the
open/close bursts and stdin/stdout flow in opposite directions (no
pipe deadlock). Query paths (`search` ask, snapshot publication) read
the shared state; they never touch the process. Root injection = new
generation: stop old process (kill), spawn new one; stale responses
and stale opener writes carry the old generation and are dropped (the
lua generation-counter discipline, applied to wire replies).
Rejected: tokio+async client — the protocol surface is two request
kinds and one push kind; std threads keep parity with the lua worker
and avoid a second executor in this crate.

**D5 — Resolution order and the visible hint.** `resolve_clangd()`:
configured dir (from the service's `.balabala.clangd.json`) → validate
`<dir>/clangd[.exe]` exists+executable → else `PATH` lookup → else
`Err`. Every resolution outcome is recorded into `IndexStatus` (e.g.
`clangd_source: Configured | Path | None` + human hint) and pushed with
the snapshot; the config panel and cpp-index section both render it.
Rejection of `set_clangd_path` (dir missing / no executable) replies
`Err` before any write — no file written on rejection (spec).

**D6 — Config write lives in the service.** `cpp.set_clangd_path` ask →
service validates → `service_config::save` into
`.balabala.clangd.json` (the `service-config` helper) → reply `Ok` →
resolution hint re-published; next `set_roots` (or an immediate respawn
if roots are active) uses it. The panel holds no write path (service-config
D5 discipline). Rejected: panel writes file directly — second writer.

**D7 — Contract kind names and reply pairing.** `cpp.set_roots` /
`cpp.op_reply`, `cpp.search` / `cpp.search_reply` (query echo),
`cpp.set_clangd_path` replying on `cpp.op_reply` (same `OpResult` shape,
pending-ledger keyed by corr + op — the `LuaSetRoots` notice template
generalizes to two ops), `cpp.watch`, `cpp.index_changed`. GUI side:
`cpp_id`, `cpp_view` snapshot mirror, `cpp_hits` mirror, `pending_ops`
ledger, `cpp_watch_sent` handshake flag — field-for-field the lua
template.

**D8 — Config panel is the fallback-hint surface.** Panel shows: current
configured directory (edit field + browse via rfd, lua view precedent),
resolution state line (Configured / PATH fallback with hint / not
found), and the submit action that sends `set_clangd_path`. Registered
in the `service-config` registry at assembly → appears under View >
Settings…. It is a status mirror (`cpp.index_changed` via watch), not a
second state owner.

**D9 — Dependency confirmation task.** The proposal notes "none beyond
lockfile" as *to be confirmed*: task 1.1 verifies framing needs no crate
(`Content-Length` parsing is ~50 lines over `BufReader`), and that
`lsp-types` (if used at all) stays crate-private behind D3. If a crate
becomes necessary (e.g. for robustness), it lands behind the same
boundary — the contract doesn't change.

**D10 — Workspace context transport (implementation-discovered).** The
service must locate `.balabala.clangd.json` (workspace root) to read it
for resolution and write it from the config ask, but no ask carried
"here is the workspace". Decision: `SetRootsReq` and `SetClangdPathReq`
carry `workspace_dir` (Some = bind + reload config; the config ask
requires it, empty = rejected "no workspace"), and `WatchReq` carries an
optional `workspace_dir` too — the clangd panel sends its watch with the
current workspace on open, so the service loads and publishes the
configured directory before any injection (the panel's prefill source,
D8). Pattern precedent: solution `LoadReq` / asset `RegisterReq` carry
`workspace_dir`. Also resolves the open question in D6: an accepted
`set_clangd_path` respawns clangd immediately when roots are active
(next resolution must already use it — spec: "take effect for
subsequent resolution").

**D11 — Shared `service-config` helper crate (implementation-
discovered).** Task 3.3 references `service_config::save`, but the helper
shipped in `src/settings/config_file.rs` lives in the binary crate and
service crates cannot depend on it. The helper moves to a new workspace
crate `crates/service-config` (`crates/*` glob member); the old module
path becomes a re-export so existing tests stand. This honors the
archived service-config D2 intent ("so services don't each hand-roll
serde + version checks") and the helper's own `dead_code` note that its
first production consumer is this change.

**D12 — Test seams: `path_override` + `test-support` feature.**
Resolution takes the PATH string as a parameter (`resolve_clangd(configured,
path_var)`); service state holds `path_override: Option<String>` (None in
production) so "no clangd anywhere" is testable without mutating process
env (parallel-test safe). The scripted fake clangd (shell script: answers
initialize/workspace/symbol, pushes a publishDiagnostics, can exit on
demand) is exported behind a `test-support` cargo feature so main-crate
tests (service_layer, cpp_index) reuse one writer instead of duplicating
shell. Spawn-dependent tests are `#[cfg(unix)]` (script stub); resolution
and config tests are cross-platform; Windows coverage is task 6.2's
real-machine smoke.

## Risks / Trade-offs

- [No `compile_commands.json` → noisy/fallback-flag diagnostics] →
  documented non-goal; symbol search unaffected; status shows phase so
  users see what's happening.
- [D2's never-open-documents may yield thinner diagnostics than a full
  editor] → accepted for v1 parity; contract unchanged if D2 reverses.
- [clangd startup latency on large roots (seconds)] → background thread
  + InProgress phase + throttled pushes; queries answer from partial
  state (lua spec language reused).
- [Process crash mid-session] → client thread detects EOF → status
  Failed with reason; next `set_roots` respawns. No auto-restart loop in
  v1.
- [PATH lookup differences on Windows (`clangd.exe`, stale GUI PATH)]
   → resolution is behind one function with tests for both spellings;
  real-machine smoke noted in tasks (git.exe PATH precedent from
  solution-git-worktree).
- [Two changes touch debug/registry wiring in parallel with
  `service-config`] → cpp change depends on it; task list sequences
  registry first.

## Migration Plan

New crate + new contract; no existing behavior changes. Rollback =
revert: contract kinds unused elsewhere, registry entry and section
adapter disappear, no on-disk state except `.balabala.clangd.json`
(optional, deletable).

## Open Questions

- **`compile_commands.json` 支持延后为后续工作（真机冒烟期决策）**：
  缺 ccjson 时 clangd 用 fallback flags 解析——真实工程（项目头文件/
  第三方 include/宏）诊断偏噪、部分符号解析不全。当前保持非目标不变；
  后续 change 再评估。背景索引调查的附加发现：**有 ccjson 时一次
  didOpen 即可触发全 DB 背景索引**（符号覆盖不靠逐文件打开），但
  诊断无论何时都需逐文件 didOpen——所以 ccjson 是质量增强（正确编译
  旗标 + 跨文件索引），不改变本 change 的通路设计。
- **背景索引不跑的根因（已定位，源码级 — llvm-project 本地 checkout
  实证）**：上游 clangd 的背景索引**不扫目录**——`BackgroundIndex`
  构造只挂 `CDB.watch`（index/Background.cpp:103），索引文件完全来自
  **编译数据库广播**；而广播只在对具体文件做 CDB lookup 时发生
  （`getCompileCommand(ShouldBroadcast=true)` → `broadcastCDB`），lookup
  又由**文件打开/解析**触发。因此：从不 `didOpen` → 从不广播 → 背景
  索引永不启动（与有无 ccjson 无关——ccjson 只是广播清单，不自触发）。
  决定性实验：ccjson + 一次 didOpen(a.cpp) → **从未打开的 b.cpp 符号
  被 workspace/symbol 搜到**（背景索引已接管）；但 clangd 对未打开
  文件**永不发布诊断**（20s 实测）——诊断必须逐文件 didOpen。
  didOpen 后的即时符号来自**动态索引**（每解析一个文件同步重建该
  文件的符号索引，ClangdServer.cpp UpdateIndexCallbacks）。结论：
  D2（从不打开文档）在任何配置下都无法满足 spec 的搜索/诊断场景，
  翻转为“握手后 didOpen workspace 源文件”是唯一通路。

- Whether accepted `set_clangd_path` should respawn an active clangd
  immediately or wait for the next `set_roots` (spec says "take effect
  for subsequent resolution"; design currently leans immediate respawn
  when roots are active — decided in implementation tasks either way,
  does not change specs).
- Whether the resolution hint lives in `IndexStatus.error` vs a dedicated
  field (D5 sketches a field; the spec only requires the hint be
  visible in published status — implementation picks the representation).
