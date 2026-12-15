# Proposal

## Why

Starting an agent has exactly one GUI affordance today — a `[+ agent]` button at
the bottom of each expanded project or worktree block — and every session it
starts runs under pi's **default** trust policy. In RPC mode there is no
interactive trust selector (`hasUI` is always false, per upstream
`bridge-extension/trust.ts`), so an untrusted directory makes pi **silently skip
project-local `.pi/*` resources**: the project's extensions, settings and skills
are missing from that session and nothing in the GUI says so. This repo's own
`.pi/skills/openspec-*` are inside that blast radius, so a GUI session on this
project is quieter and dumber than the same `pi` run in a terminal, and the user
has no way to notice or to choose otherwise.

Upstream `pi-shell-rs` now ships both halves of the fix (`a39907a`, pinned by
the preceding dependency bump): a trust-report extension injected as an extra
`-e`, and the `--approve` launch flag. Neither is reachable from this repo yet —
we spawn `pi` ourselves in `crates/agent-service/src/rpc_io.rs`, bypassing
upstream's three injection paths, and upstream's own docs say a host that
self-spawns reads `trust_state() == None` forever.

## What Changes

- **BREAKING** the `[+ agent]` button is removed from project blocks and from
  worktree blocks. After this change the solution-overview sidebar renders no
  session-creation button at all; agent rows and their `×` stay.
- Project rows and worktree rows each declare **two** new context-menu entries,
  both executed by the view: `+ agent` (default trust policy — pi decides) and
  `+ agent (trust)` (that session's `pi` process is launched with `--approve`,
  i.e. project-local files trusted for this run). Activating either starts a
  session exactly as the removed button did, with cwd = that project root or
  worktree path.
- The trust choice travels with the session from the menu entry to the launch
  arguments: the create request, the sessions view-model command, and the
  session factory signature each carry it. It is a **per-session launch**
  decision, not a workspace preference and not persisted anywhere.
- Every `pi` launch appends upstream's trust-report extension (`-e <tmp>.ts`)
  unconditionally — both spawn paths, with and without the ask_user tool bridge
  — so the console shows `project untrusted (/trust)` when a session really is
  untrusted. A failure to write that temp extension degrades to "no report"
  rather than failing the session.
- No new GUI chrome reads trust state: the status cell inside the console frame
  is the only surface this round (upstream's `GPUIAgentTerminal` exposes no
  trust accessor, so a header/badge read would need an upstream change).

## Capabilities

### New Capabilities

（无 —— 会话启动语义归 `agent-shell`，行菜单归 `workspace-overview` 与
`workspace-service`，视图执行机制归 `node-actions`；本 change 不新造边界。）

### Modified Capabilities

- `workspace-overview`: 「Project session creation」与「Worktree session
  creation」两条 requirement 的入口形态由行内 `[+ agent]` 按钮改为节点右键两项
  条目；按钮存在性、零 project、折叠隐藏、成块顺序四个 scenario 随之改写。
- `agent-shell`: 新增「会话按入口选定的信任口径启动」与「每次 pi 拉起都注入信任
  报告扩展」两条 requirement（与既有「Session working directory」同族）；
  「Session control failure feedback」的 create scenario 不再锚 `[+ agent]` 点击。
- `workspace-service`: 新增一条 requirement —— project / worktree 节点声明两项
  会话入口，且声明为视图执行、非开关、本服务不受理其 invoke（节点声明是菜单唯一
  来源这条纪律不因能力跨界而松动）。
- `dock-layout`: 左 dock 不可关闭那条 requirement 里列举的常驻控件不再包含
  `[+ agent]`（改为节点右键项）。

## Impact

**代码（按传播顺序）**

- `crates/workspace-service/src/contract.rs` — `project_actions()` /
  `worktree_actions()` 各追加 2 个 `ExecutedBy::View` 描述符（新 id
  `agent.create` / `agent.create_trusted`），`action_label` 同步补两项（失败按
  id 点名）；`solution_actions()` 不动。
- `crates/workspace-service/src/view/mod.rs` — 删 `build_new_agent_button` 及其
  两处调用；`WorkspaceOverviewEvent::NewAgent(PathBuf)` 承载口径（新增变体或
  加一参），菜单项经既有漏斗派发而非 invoke。
- `src/app.rs` — 事件臂 → `create_agent(root, approve, cx)`（现为
  `app.rs:1562/673`）。
- `crates/agent-service/src/vm/mod.rs` — `VmCreate { root, approve }` /
  `SessionsVm::create`。
- `crates/agent-service/src/contract.rs` + `service.rs` — `Create { root,
  approve }`，handler 传给工厂；`SessionHandle` 是否记该位见 design D5。
- `crates/agent-service/src/session.rs` — `SessionFactory` 由
  `Fn(String, PathBuf)` 扩为携带启动口径（design D4 定形状）。
- `crates/agent-service/src/rpc_io.rs` — 四条 spawn 入口（
  `spawn`/`spawn_with_bin`/`spawn_with_bridge`/`spawn_with_bridge_and_bin`）
  统一拼 `pi_shell_rs::rpc::trust::launch_args()`，桥路径再按口径追加
  `--approve`。
- `src/vm/mod.rs` — 生产/测试两处 `agent_session_factory` 闭包与
  `spawn_pi_session` 签名。

**测试**

- `crates/agent-service/tests/bridge_injection.rs`（argv 取证现含两个 `-e`）、
  `crates/agent-service/src/service.rs` 与 `testkit.rs` 内多处 `Create { root }`
  字面量、`src/vm/test_sessions.rs:111/130`。
- 锚定按钮的 app 测试（实测 4 个函数带代码级锚点）：
  `worktree_row_renders_sessions_and_new_agent_button`、
  `worktree_button_click_creates_session_with_worktree_root`、
  `workspace_overview_row_click_toggles_collapse`、
  `no_project_workspace_renders_add_solution_not_agent_button` —— 存在性、
  折叠可见性、零 project、按钮计数四类断言改为菜单描述符断言。
- `crates/workspace-service/src/view/panel_tests.rs` 的 stub 宿主已记录
  `dispatched` 事件，但今天没有任何 `NewAgent` 用例 —— 两项入口需新建用例。

**依赖与文档**

- `pi-shell-rs` pin 须 ≥ `a39907a`（已满足：`d2dfde2`）；运行期
  `pi` 须支持 `--approve`（本机 `pi --help` 已确认）。
- `README.md` / `Docs/glossary.md` 的入口描述随按钮移除改写。
- 与在途 change `solution-config-panel` 交叠：同一
  `WorkspaceOverviewEvent` 枚举、同一 `contract.rs`、同一
  `workspace-overview` spec 文件。**两案互不依赖但同文件冲突**，后作者需 rebase
  前者（见 design R7）。
