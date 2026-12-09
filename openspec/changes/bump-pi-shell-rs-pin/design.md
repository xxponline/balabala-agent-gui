# Design

## Context

两版之间隔着 11 个上游 change、76 处文件级差异，且**旧 rev 在远端已不存在**
（`git fetch origin 7dc431ea…` → `not our ref`；只有本机
`~/.cargo/git/checkouts/…/7dc431e/` 还留着那份快照）。所以这不是一次常规
升级，而是**把一份取不到的依赖换回可取的**，同时把两年份的上游演进一次性
压到本仓的回归面上。

本仓对 `pi-shell-rs` 的依赖面只有 6 个符号：

```
gpui_agent::actor::{RpcActor, RpcSession}
gpui_agent::terminal::GPUIAgentTerminal
rpc::client::CommandSender
rpc::resolve_binary / rpc::ResponsePolicy::RequireSuccess
```

调用点集中在 `crates/agent-service/src/rpc_io.rs`（spawn / liveness /
discard_events / command_sender / shutdown）、`src/app.rs`（attach 恢复链 +
`get_state` 探活）、`src/view/`（`GPUIAgentTerminal::from_parts` 常驻组件）。

动机与范围见 proposal.md。

## Goals / Non-Goals

**Goals:**
- pin 指向一个**远端可取**的 rev，`Cargo.lock` 与之一致，干净克隆能构建
- 在对齐后的代码上拿到一次可信的全量回归基线
- 把上游两版之间的外显差异**逐条归类**，不留未判定的红

**Non-Goals:**
- 不实现优雅退出的任何一环（关闭链 / 弹框 / 关闭态 UI / spec delta）——另开
  `graceful-session-close`
- 不接线随 pin 进来的上游新能力（host-api / tool-bridge / session-wait /
  render-oracle / graceful-quit），只保证编译与回归通过
- 不撤本仓测试里的 `cx.executor().allow_parking()` 规避（见 D5）
- 不动 `Docs/pending-decisions.md` 的挂账（销号属 `graceful-session-close`）

## Decisions

### D1 · pin 目标 rev = 实施当日 `origin/master` tip（写成显式 `rev`）

规划期 tip 为 `0381823`（**已含** `11fecff`：`quit(false)` 退出前清空队列、
内容丢弃——原本担心的"二次升级"已消除，`quit` 的语义自此完整）。
**实施当日** `git ls-remote origin master` 取 tip，写进 `Cargo.toml` 的显式
`rev = "<sha>"`；规划期到实施之间上游若再前进，以实施当日为准。

- 备选 A：钉规划期更早的 `cb85d98` —— **否**。`quit-clears-queue` 落地后要再
  升一次，全量回归要跑两遍，且第二次的红绿会与第一次混淆。这条备选已被现实
  验证过一次：`cb85d98` → `0381823` 只隔两笔，但**若当时钉死就会白跑一轮**。
- 备选 B：钉 `master` 分支不写 rev —— **否**。不可复现，`--locked` 的语义失效，
  CI 与本地会解析到不同代码。
- 约束：**一次变更只动一个 rev**。实施中途上游又前进不追。

### D2 · 回归红了的判定顺序（本设计的核心）

红是预期的（76 处差异），关键是**红了以后先分类再动手**：

```
① 本仓代码与新 API 不兼容 (签名/类型变了)
     → 改调用点, 行为不变, 属本 change

② 上游语义变化推翻本仓守卫测试
     → 先判定: 是本仓 bug, 还是上游语义有意改变?
     → 判定必须附依据 (上游 change 记录 / spec 条款), 不许直接改断言

③ 上游新行为在本仓外显, 且推翻某条 requirement
     → 本 change 不发明需求: 另开 change 出 spec delta
     → 本 change 的验收是"已归类", 不是"已修完"
```

最可能落在 ③ 的两条：上游 `session-wait`「等待期间无新输入进入会话」、
`host-session-api`「业务接管输入闸门」——都可能给 `agent-shell` 的
`Keyboard input forwarding`（其措辞为"macOS 失焦是**唯一**不转发条件"）新增
一个例外。是否真外显取决于这些状态在本仓是否可达，回归时逐条判。

### D3 · 验证顺序与门

`Cargo.toml` → `Cargo.lock` 改写 → 编译 → `cargo test --workspace` →
`cargo clippy --workspace --all-targets --locked`。

`--locked` 必须排在 lock 改写**之后**（`lint.yml` 注释已写明这个顺序前提，
排早了这一步直接失败）。全量测试基线取上一次的 **550 passed / 0 failed**。

### D4 · 上游新能力一律不接线

`host-api` / `tool-bridge` / `session-wait` / `render-oracle` / `graceful-quit`
随 pin 进来，但本 change 只要求**编译通过 + 回归绿**，不新增任何调用。
接线是各自 change 的事——依赖升级与能力消费混在一起，会让红绿无法归因。

### D5 · `allow_parking` 规避本轮不动

上游 `set-host-form-contract` 已用运行期注入缝根治"依赖侧 `#[cfg(test]` 失效"
的问题，本仓测试里的 `cx.executor().allow_parking()` 可能已无必要。**本轮不撤**：
撤它是独立行为改动，混进依赖升级会让"是升级红的还是撤规避红的"不可分辨。
回归中只记录它是否仍被需要，作为后续 change 的输入。

### D6 · 两份 manifest 必须同改（实施中发现，任务文本原未覆盖）

`pi-shell-rs` 被声明了**两次**：

```
Cargo.toml:43                        rev = 0381823b…
crates/agent-service/Cargo.toml:24   rev = 0381823b…   ← 原本钉在旧 rev
```

后者文件内注释（22–23 行）自己就写着后果：“两处声明必须是**同一个 source id**，
否则 `Cargo.lock` 会出现两个 pi-shell-rs 条目”。只改一处时 lock 确实出现两条，
且两个 rev 各编一份 —— `agent-service` 拿到的 `RpcSession` 与根包的**不是同一个
类型**，1.4 的编译必然失败。

**结论**：1.2 的验收范围是**两个文件**，不是根 `Cargo.toml` 一处。

### D7 · lock 重解析用 cargo 自动最小更新，不用 `cargo update -p`

`cargo update -p pi-shell-rs` 虽只报“Locking 1 package”，实测会顺带把 8 个
Windows-only 包的 `windows-sys` 引用从 `0.61.2`/`0.101.0` 重选为 `0.59.0`
（`dirs-sys` `errno` `nu-ansi-term` `quinn-udp` `rustix` `tempfile`
`winapi-util` `winreg`），lock diff 从 1 行涨到 9 行。这些包的声明都是范围依赖
（`>=0.52, <0.62` / `>=0.59, <=0.61`），两个版本都合法、无版本增删、不碰 macOS
构建 —— 但它不是本 change 的意图，且本仓有 Windows 测试基线，不该白背一个
无法归因的降级。

**做法**：两份 manifest 改完后直接 `git checkout -- Cargo.lock` 回 HEAD，再跑
`cargo metadata`（或任何触发自动解析的 cargo 命令）—— cargo 只重写 manifest
变化所迫的那一行，实测 diff **恰为 1 行**，`cargo metadata --locked` exit 0。

## Risks / Trade-offs

- **[两版跨度大，回归可能成片红]** → 按 D2 三类逐条分类，禁止批量改断言；
  每条红都要落到"本仓 bug / 上游语义 / 需要 delta"三者之一才收工。
- **[回滚不可用]** → 旧 rev 在远端已不存在，`git revert` 回到 `Cargo.toml`
  旧行等于回到**不可构建**状态。**只能前进修复**，不存在"退回上一版"这条退路。
  这是本 change 最需要提前知道的一条。
- **[上游 tip 实施期间前进]** → D1 取当日 tip 并把 sha 写进 commit；中途前进
  不追，保持一次变更一个 rev。
- **[CI 排队超时被误读成 clippy 红]** → `pending-decisions.md` 记过：macOS
  runner 曾排队 15 分钟直接 cancel（状态是 `cancelled` 不是 `failure`）。
  判红先看是 exit 101 还是排队超时。
- **[全量重编耗时]** → rev 变更触发 gpui 栈从零编译，首轮十几分钟，属预期，
  不是异常。

## Migration Plan

1. `git ls-remote origin master` 取 tip，记下 sha
2. 两份 manifest 同改 `rev`（`Cargo.toml` + `crates/agent-service/Cargo.toml`，
   D6）→ `git checkout -- Cargo.lock` 回 HEAD → `cargo metadata` 让 cargo 自动
   最小更新（D7，**不要用 `cargo update -p`**）→ 核对 diff 恰为 1 行
3. `cargo build` 过编译；编译错误按调用点归到 `rpc_io.rs` / `app.rs` / `view/`
4. `cargo test --workspace`，红按 D2 分类
5. `cargo clippy --workspace --all-targets --locked`（必须在 2 之后）
6. commit：`chore(deps): 升 pi-shell-rs pin 至 <sha>（对齐远端 + 全量回归）`

**回滚**：不可用（见 Risks）。出问题只能在新 pin 上前进修复。

## Open Questions

无。`allow_parking` 是否可撤（D5）留待后续 change，不影响本 change 的方法与
任务拆分。
