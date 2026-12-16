# Design: align-dialog-crate

见 proposal.md 的 Why / What。本文定 HOW。

## Context

- **dialog 现状形状**：`crates/dialog-service/src/` 为扁平四件
  `contract.rs`（跨边界词汇最小集）/ `client.rs`（发起方脚手架
  `DialogClient`）/ `shared.rs`（效果队列）/ `service.rs`
  （`DialogVM` actor + `DialogDomain` 句柄 + `spawn_service(&handle,
  on_crash)`）；view 在 `src/view/dialog/mod.rs`（`DialogView`，332 行）
  + `overlay_tests.rs`（389 行，驱动 `TerminalApp` 的集成测试）。
- **纯内存先例 `detail-content`**（本仓既定形状）：`crates/detail-content/`
  只有 `vm/` + `view/`（无 `service/`），crate 名不带 `-service`；域 actor
  `DetailContentVM` + 句柄 `DetailDomain::spawn(...)`，**不进
  ServiceRegistry、无 crash hook**；view 直接持域句柄（`DetailDomain`），
  窄缝仅在需要回访宿主时才用 host trait —— dialog 不需要（见 D2）。
- **view 解耦现状**：`DialogView` 只依赖 `dialog_service::{Answer,
  DialogDomain, DialogId, DialogSpec}` + gpui，**零 TerminalApp 引用、
  零 bin 符号** —— 迁 crate 无窄缝工程。
- **bin 侧墙**（留 bin 的三件，其余域同款先例）：
  - `src/app.rs` 的 `dialog_wake` 泵（`DIALOG_WAKE_INTERVAL_MS = 50`，
    gpui `cx.spawn` 定时取件 → `view.open/close`；asset/missive/lua/cpp
    wake 同款住 bin）；
  - `TerminalApp.dialog_view: Entity<DialogView>` 字段 + render 末
    `.child(self.dialog_view.clone())`；
  - `overlay_tests.rs`（import `crate::app::{DIALOG_WAKE_INTERVAL_MS,
    TerminalApp}` 与 `crate::view::test_kit::open_app`，驱动 bin 集成）。
- **下游唯一依赖方**：`crates/agent-service`（`DialogClient::new(vm, me,
  AgentMsg::DialogFb)` 内嵌进 `AgentService`）。
- **装配点**：`src/vm/mod.rs` bootstrap 里 dialog 直起在 agent 之前（agent
  的 `DialogClient` 要 `ActorRef<DialogVM>`），登记 `registry.
  mark_available("dialog")` 并挂 `on_crash_hook(registry, "dialog")`；注册表
  测试断言"恰八服务"（含 dialog）。

## Goals / Non-Goals

**Goals:**
- dialog 归入纯内存域形态：crate 名 `dialog`，内部 `vm/` + `view/` 两块
  （+ 跨边界 `contract.rs` / `client.rs`），退出 ServiceRegistry。
- `src/view/dialog` 面板本体迁入 crate view 块；bin 只留泵、装配、集成测试。
- 行为契约零变化（spec `dialog` 10 条需求逐条不变）。

**Non-Goals:**
- 不改 dialog 的任何行为语义（排队/超时/裁决/效果队列/回执对账逐字保留）。
- 不重写 `DialogVM` 为普通 `Mutex` 结构（它作为 VM actor 的形态与
  `detail-content` / asset vm 一致，单槽/超时自投消息的串行纪律依赖 actor
  执行流，重写会动行为面）。
- 不迁 `host::dialogs`（原生 fatal/exit 框不在本 crate，原样留 bin）。
- 不改 `DialogClient` / `contract` 的词汇面（仅 crate 路径改名）。
- 不动其它域的 wake 泵形状（不一并抽公共泵工具）。

## Decisions

**D1 crate 改名 `dialog-service` → `dialog`（目录 + 包名）。**
纯内存域不带 `-service` 后缀，对齐 `detail-content`。备选"保留包名"被否：
名字本身就在宣称一个不存在（且本次要退出登记）的 service 角色，留着会
继续误导分层阅读；改名波及面经清点只有 `agent-service` 一处依赖 + bin
四处引用，成本可控。

**D2 view 迁入 crate 无 host trait。**
`DialogView` 构造期注入的 `DialogDomain` 即其域 VM 句柄（`detail-content`
view 持 `DetailDomain` 同形），不触 `TerminalApp`、不读其他状态源 ⇒ 无需
`WorkspaceOverviewHost` 那类窄缝 trait。备选"照搬 host trait"被否：没有要
解耦的宿主依赖，加一层接口只会增加转发样板。

**D3 留 bin 的刀口 = "TerminalApp 类型 / 泵 / 集成测试"。**
- 泵 `dialog_wake` 留 `src/app.rs`：它持 `Entity<DialogView>` 调 gpui
  `view.update`，与 asset/missive/lua/cpp wake 同形同位；
- 构造点 `cx.new(|_cx| DialogView::new(domains.dialog.clone()))` 留 app.rs；
- `overlay_tests.rs` 留 bin：薄壳 `src/view/dialog/mod.rs` 只做
  `pub use dialog::view::DialogView;`（+ 任何测试面需 re-export 的项）与
  `#[path = "overlay_tests.rs"] mod tests;`，与
  `src/view/solution_config/mod.rs` 逐字同形 —— bin 内
  `crate::view::dialog::DialogView` 引用零改。备选"把测试文件挪到
  `src/view/dialog_overlay_tests.rs` 挂 view/mod.rs"被否：多一处文件搬家与
  mod 声明改动，收益只是少一个目录。
- `DIALOG_WAKE_INTERVAL_MS` 留 app.rs（泵的节拍常量，测试 import 面不动）。

**D4 退出 ServiceRegistry + 去 crash hook。**
`Domains::bootstrap` 里改为 `let dialog =
dialog::DialogDomain::spawn(&handle);`（无 `map_err`/无
`registry.mark_available`/无 `on_crash_hook`），仍位于 agent 之前（依赖序
不变）。`spawn_service` → `DialogDomain::spawn`、`SERVICE_MAILBOX_BOUND` →
`VM_MAILBOX_BOUND`、`lib.rs` 的"第 7 域 / 四件分工"措辞改纯内存域口径。
`CrashProbe` 注入钉与其测试删（无 hook 可验）。行为面：DialogVM 崩溃后
`tell(...).try_send()` 失败 → 发起方静默失败 + 留日志（spec「DialogVM
不可达」场景本就覆盖，不依赖登记件）。

**D5 起 actor 的运行时 = bin 的共享 `&handle`，不引入私有 runtime。**
`DialogDomain::spawn(handle: &tokio::runtime::Handle)` 保留现有
`mailbox::bounded` + `PreparedActor`（或等价 `Spawn` 面）+ `handle.spawn`
形态，只是去掉 crash 监视线程体。备选"照搬 `detail-content` 的静态
`vm_runtime()`"被否：那是为无宿主 handle 的测试便利而建；dialog 在
bootstrap 天然拿得到共享 handle，且 `open_now` 内的 `tokio::spawn` 超时
自投放同一运行时最直白，避免"无第二运行时"纪律出现例外。

**D6 目录映射（一次性重排，无兼容壳）。**

```text
crates/dialog/src/
  lib.rs        <- 文档改写（纯内存域：vm + view + 跨边界词汇/脚手架）
  contract.rs   <- 原样（含单测）
  client.rs     <- 原样（含 client_tests.rs）
  testkit.rs    <- 原样（cfg(test)）
  vm/
    mod.rs      <- 原 service.rs（去 spawn_service/on_crash/CrashProbe）
    shared.rs   <- 原 shared.rs（含单测）
    tests.rs    <- 原 service_tests.rs（减 crash 一条）
    testkit 引用路径自 crate::testkit 不变
  view/
    mod.rs      <- 原 src/view/dialog/mod.rs（DialogView）
    tests.rs    <- 新增 crate 侧自足冒烟
```

crate 依赖：`gpui-kit = { version = "0.9.0", features = ["syntect"] }`
（features 逐字同 asset/missive）+ dev `gpui-kit` `test-support`；kameo /
tokio / log 原样。

**D7 测试策略。**
- **crate 内**：原 `service_tests` / `client_tests` / `contract` / `shared`
  单测路径改名随迁、行为期望值零改；`service_tests` 删 `on_crash` 上报
  一条；**新增** view 自足冒烟（`view/tests.rs`，cpp 先例）：以
  `DialogView` 为根实体开窗 render（Confirm/Input/Notice 三型锚点 +
  `answer/cancel` 走真 `DialogDomain::spawn` 或桩回执），证明离开
  TerminalApp 可活。
- **bin 侧**：`overlay_tests.rs` 全量保留（泵驱动 `advance_clock` 路径不动，
  只改 `dialog_service::` → `dialog::` 与 type 路径经薄壳 re-export 零改
  或一行改）；`src/vm/mod.rs` 注册表测试名单去 `"dialog"`、8 → 7 并在注
  记里点明纯内存域不登记（`detail-content` 同口径）。
- **agent-service**：测试里的 `spawn_service(&handle, || {})` 改为
  `DialogDomain::spawn(&handle)`，其余断言零改。

## Risks / Trade-offs

- [改名的引用漏改（跨 3 个 crate）] → 收口命令：`rg -n
  "dialog_service|dialog-service|spawn_service|SERVICE_MAILBOX_BOUND"` 全仓
  归零（除归档 openspec 文本）；先 `cargo check -p dialog -p
  agent-service` 再全量 `cargo test`。
- [debug 面板少一行 `dialog` 服务状态 / 崩溃不再上报] → 已确认为取消
  服务定位的直接后果；spec 的可观测行为（不可达静默失败 + 留日志）由
  client 侧覆盖并有测试，行为契约不破。debug 面板若测了"恰八服务"需同
  步（在 `src/vm/mod.rs` 测试内）。
- [薄壳残留半吊子（面板搬了但引用没断干净）] → 审计：`src/view/dialog/`
  只允许 `mod.rs`（re-export + `#[path]` 挂测试）与 `overlay_tests.rs`；
  `rg -n "DialogSpec|DialogFrame" src/` 应只在测试/薄壳 re-export 面出现。
- [view 迁 crate 后 gpui-kit feature 漂移] → Cargo 注释钉死与 asset/missive
  逐字同版同 features（同一编译单元纪律）。
- [crate 名 `dialog` 与 bin 模块 `view::dialog` 视觉撞名] → 薄壳内用
  `::dialog::`（或 `use dialog::...` 在 mod 顶层）一次解决；`grep` 可辨。

## Migration Plan

一次性重排（单 change，无中间兼容层）：改 crate 目录/包名 → 重排 vm/
view/ 目录 → 删 ServiceRegistry 面 → 迁 view 进 crate + bin 薄壳 → 下游
改名 → 测试随迁/新增 → 全量 `cargo test` 绿。回滚 = revert 本 change
（无数据/持久化面，零迁移代价）。
