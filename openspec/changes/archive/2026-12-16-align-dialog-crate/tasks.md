# Tasks

## 1. crate 改名与目录重排

- [x] 1.1 目录与包名改名：`crates/dialog-service/` → `crates/dialog/`，
  `Cargo.toml` 的 `name = "dialog"`（含注释口径改成纯内存域）；验证
  `cargo check -p dialog` 通过（此时 bin/agent-service 的旧引用暂不通过，
  后续组收口）。
- [x] 1.2 内部重排为 vm 块：`src/service.rs` → `src/vm/mod.rs`、
  `src/shared.rs` → `src/vm/shared.rs`、`src/service_tests.rs` →
  `src/vm/tests.rs`、`src/lib.rs` 声明 `pub mod vm;` 并改写文档（去"第 7
  域 / 四件分工 / service 块"，改纯内存域 vm + view 口径）、`crate::`
  自引用路径随迁；验证 `cargo check -p dialog` + `cargo test -p dialog`
  通过（行为测试期望值零改）。
- [x] 1.3 命名对齐：`SERVICE_MAILBOX_BOUND` → `VM_MAILBOX_BOUND`、
  `spawn_service` 析出为 `DialogDomain::spawn(&handle)`（见 2.1），
  `lib.rs` re-export 列表随改名更新；验证 `cargo test -p dialog` 全绿且
  `rg -n "SERVICE_MAILBOX_BOUND|spawn_service" crates/dialog` 为空。

## 2. 退出 ServiceRegistry

- [x] 2.1 起法去 crash hook（design D4/D5）：`DialogDomain::spawn(handle:
  &tokio::runtime::Handle)` 去掉 `on_crash` 参数与监视线程体，删
  `CrashProbe` 注入钉；`src/vm/tests.rs` 删 `on_crash` 上报一条（其余
  行为测试原样）；验证 `cargo test -p dialog` 全绿且
  `rg -n "CrashProbe|on_crash" crates/dialog` 为空。
- [x] 2.2 bin 装配改口：`src/vm/mod.rs` 改
  `let dialog = dialog::DialogDomain::spawn(&handle);`（无 `map_err`/无
  `registry.mark_available("dialog")`/无 `on_crash_hook`，仍位于 agent
  之前）；`Domains.dialog` 字段类型路径改 `dialog::DialogDomain`；注册表
  测试名单去 `"dialog"`、断言 8 → 7 并补注记（纯内存域不登记，
  `detail-content` 同口径）；验证 `cargo check` + 注册表测试过。

## 3. view 迁入 crate

- [x] 3.1 crate 依赖与 view 块落地：`crates/dialog/Cargo.toml` 增
  `gpui-kit = { version = "0.9.0", features = ["syntect"] }` 与 dev
  `gpui-kit` `test-support`（与 asset/missive 逐字同版同 features）；
  `src/view/dialog/mod.rs` 面板本体迁 `crates/dialog/src/view/mod.rs`
  （import 改 `crate::…` / `dialog::…` 为 crate 内路径），`lib.rs` 声明
  `pub mod view;`；验证 `cargo test -p dialog` 通过（含 1.3 既有单测）。
- [x] 3.2 bin 薄壳 + 集成测试留 bin（design D3）：`src/view/dialog/mod.rs`
  收缩为薄壳（`pub use dialog::view::DialogView;` +
  `#[path = "overlay_tests.rs"] mod tests;`，solution_config 同形）；
  `overlay_tests.rs` 只改 `dialog_service::` → `dialog::`；`src/app.rs`
  的 `DialogView` / `Effect` 路径改、`dialog_wake` 泵与
  `DIALOG_WAKE_INTERVAL_MS` / `dialog_view` 字段原样留；验证
  `cargo test --bin balabala-agent-gui dialog` 相关测试全绿 + `rg -n
  "dialog_service" src` 为空。
- [x] 3.3 crate 侧自足冒烟（design D7 / cpp 先例）：新增
  `crates/dialog/src/view/tests.rs`（`#[cfg(test)] mod tests;` 挂在
  `view/mod.rs`）：以 `DialogView` 为根实体开窗 render，覆盖 Confirm /
  Input / Notice 三型锚点与按钮产出（answer/cancel 走真
  `DialogDomain::spawn` 或桩回执），证明离开 TerminalApp 可活；验证
  `cargo test -p dialog` 新测试全绿。

## 4. 下游依赖改名（agent-service）

- [x] 4.1 `crates/agent-service/Cargo.toml` 依赖改
  `dialog = { path = "../dialog" }`（注释同步）；`src/contract.rs` /
  `src/service.rs` 的 `dialog_service::` → `dialog::`、测试里
  `spawn_service(&handle, || {})` → `DialogDomain::spawn(&handle)`（断言
  零改）；验证 `cargo test -p agent-service` 全绿。

## 5. 集成收尾

- [x] 5.1 全仓引用审计（dialog 域口径）：`rg -n "dialog_service|dialog-service"
  --glob '!openspec/**' --glob '!target/**'` 为空；`rg -n
  "SERVICE_MAILBOX_BOUND|spawn_service|CrashProbe|on_crash" crates/dialog`
  为空（其它 service 域的同名物不在此列）；`src/view/dialog/mod.rs` 只剩
  薄壳 re-export + `#[path]` 测试挂载；验证命令输出为空。
- [x] 5.2 全量验证：`cargo test`（workspace 全绿）+
  `cargo clippy --workspace --all-targets -- -D warnings`（或本仓既有
  lint 门禁）+ `openspec validate align-dialog-crate`，三项全过。
- [x] 5.3 文档注记同步：`Docs/`、`README.md` 等若提及
  `dialog-service` / 八服务名单则同步改名与 7 服务口径；验证 `rg -n
  "dialog-service|dialog_service|八服务" Docs README.md openspec/specs`
  无过期残留（归档 change 文本除外）。

## Workflow follow-up

- 归档本 change（`openspec archive align-dialog-crate`）在实现与全量验证完成之后。
