# Proposal

## Why

本仓 pin 的 `pi-shell-rs` rev `7dc431ea…` **在远端已不可取**：`git fetch origin
7dc431ea…` 返回 `not our ref`，只有本机 cargo 缓存里还留着那份快照
（`~/.cargo/git/checkouts/…/7dc431e/`）。也就是说干净克隆与 CI 无法解析这个
依赖，而本地一切照常——门是绿的，但绿在一份没人能再取到的快照上。

同时该 rev 与远端 `master` tip `0381823` 之间隔了 11 个上游 change，文件级差异
**76 处**，其中与本仓渲染/会话直接相关的 `gpui_agent/terminal.rs` 差 2022 行、
`gpui_agent/actor.rs` 差 466 行。本仓从未在对齐后的代码上跑过全量回归。

上游已落地的 `quit(force, timeout)` 优雅退出（`b18042d`）及其后继
`11fecff`（`quit(false)` 退出前清空队列、内容丢弃）是后续
`graceful-session-close` 的前置——**关闭链因此不再需要宿主自行发
`clear_queue`**。但本 change **只做依赖对齐与回归**，不实现功能。

## What Changes

- `Cargo.toml` 的 `pi-shell-rs` pin 由 `7dc431ea…` 改为**实施时 `origin/master`
  HEAD**（两处声明同改：根 `Cargo.toml` 与 `crates/agent-service/Cargo.toml`
  —— 后者是实施中发现的第二处，见 design D6；规划期为 `0381823…`，
  已含 `quit-clears-queue`；上游仍在推进，目标以实施当日为准，见 design D1）
- `Cargo.lock` 的 `source` 行随之改写（内容差异预期仅此一行 + 传递依赖若变）
- 依赖 API 面适配：本仓只用 6 个符号（`RpcActor` / `RpcSession` /
  `GPUIAgentTerminal` / `CommandSender` / `resolve_binary` /
  `ResponsePolicy::RequireSuccess`），签名有变则就地改调用点
- **全量回归** `cargo test --workspace` + `cargo clippy --workspace --all-targets --locked`
- **归类上游外显差异**：上游在两版之间新增了 `session-wait`（等待期间无新输入
  进入会话）、`host-session-api`（业务接管输入闸门 / 接管期占位提示）等会改变
  组件内可观测行为的能力。回归中若确认其中任何一条在本仓外显并推翻现有 requirement，
  **不在本 change 内发明需求**，另开 change 出 spec delta（见 design D4）

**不含**（另开 change `graceful-session-close`）：关闭链（get_state 判 idle →
弹框 → `quit(false, 5s)` → 关闭态 UI）、`agent-shell` 的 spec delta、
`Docs/pending-decisions.md` §「Agent 关闭的优雅退出」销号。

## Capabilities

### New Capabilities

（无）

### Modified Capabilities

（无 —— 本 change 是依赖对齐，意图是行为保持：pin 换到能取到的、含已修缺陷的
上游版本，本仓对外可观测行为不应改变。因此本 change 声明 `skip_specs: true`，
不产出 spec delta。**若全量回归确认上游新行为在本仓外显并改变某条 requirement，
那是回归的发现、不是本 change 的预设**——届时另开 change 写 delta，本 change
的验收口径仍是"回归绿 + 无新增外显差异未归类"。）

## Impact

**依赖与构建**
- `Cargo.toml` **与 `crates/agent-service/Cargo.toml`**（两处声明必须同一 source id，
  否则 lock 出现两条 pi-shell-rs、两个 rev 各编一份 → 类型分裂）
- `Cargo.lock`（`--locked` 的 clippy 门要求两者一致，否则 CI 红）
- `pi-shell-rs` 为 git 依赖，rev 变更会触发全量重编（gpui 栈，首轮十几分钟）

**直接调用点（签名若变需适配）**
- `crates/agent-service/src/rpc_io.rs` — `RpcSession::spawn` / `spawn_with_bin` /
  `liveness` / `discard_events` / `command_sender` / `shutdown`
- `src/app.rs` — `commander.send_command({"type":"get_state"}, …)`、attach 恢复链
- `src/view/`（`GPUIAgentTerminal::from_parts` 常驻组件、焦点与键路由）

**测试面**
- `tests/` 与 `src/**/tests` 里的假 pi 夹具：上游 `428b5d2` 把测试假件统一为
  跨平台 Rust 二进制（`src/bin/fake_pi.rs`），本仓若有自带假件需核对协议兼容
- 已知历史坑：依赖侧 `#[cfg(test)]` 失效 → 本仓测试用 `cx.executor().allow_parking()`
  规避；上游 `set-host-form-contract` 已根治，回归时可评估是否撤掉规避

**不消费但已随 pin 进来的上游能力**（本 change 只保证编译与回归，不接线）
`host-api` 控制面、`tool-bridge` 工具注入、`session-wait`、`render-oracle`、
`graceful-quit`、`quit-clears-queue`、`Docs/graceful-quit.md`

**风险**
- 两版跨度大（76 处差异），全量回归可能出现"上游行为变了导致本仓守卫测试红"
  ——红了要先判定是**本仓 bug** 还是**上游语义变化**，再决定改代码还是开 delta，
  不能直接改断言
