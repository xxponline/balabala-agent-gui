# Tasks

## 1. 根 crate 门控模块

- [x] 1.1 新建根 crate 的对话框门控模块（`src/host/dialogs.rs`）：`#[cfg(not(test))]`
  生产实现封装全部 rfd 出口（yes/no 确认、文件夹选择、致命错误框，中文注释
  说明门控约定与 `// rfd-gate: prod-only` 标记），`#[cfg(test)]` 测试实现为
  no-op——确认返回立即完成的空任务、选择器返回 `None`（= 取消语义），并带
  测试探针计数器；验证：`cargo build` 通过且 `grep -rn "rfd::" src/` 的命中
  全部落在门控模块内（`surface_fatal` 除外，见 1.2）
- [x] 1.2 把根 crate 全部调用点改经门控模块：`confirm_close`、
  `confirm_create`、`pick_and_choose`、`open_main_window` 错误框
  （`surface_fatal` 已有 `cfg(not(test))` 门，保留或同收编均可）；新增回归
  测试：走到 Quit/Close 确认分支后 `run_until_parked` 立即返回、探针计数
  为 1、`dialog_op` 照常落槽；验证：`cargo test --bin balabala-agent-gui`
  全绿（含既有 `quit_busy` / `quit_pairing` / `close_decision_*` 的
  `_dialog_task.is_some()` 断言）且新回归测试通过

## 2. 其余 crate 的选择器门

- [x] 2.1 `crates/workspace-service`（solution_config 文件夹选择器）就地加
  `#[cfg(not(test))]` 门控胶水（生产体调 rfd、测试体返回 `None`）；验证：
  `cargo test -p workspace-service` 全绿且该 crate 内 `rfd::` 仅出现在门控体内
- [x] 2.2 `crates/lua-language-service`（面板选择器）同款门控；验证：
  `cargo test -p lua-language-service` 全绿且 `rfd::` 仅在门控体内
- [x] 2.3 `crates/cpp-language-service`（面板与调试选择器两处）同款门控；
  验证：`cargo test -p cpp-language-service` 全绿且 `rfd::` 仅在门控体内

## 3. 源码守卫

- [x] 3.1 新增 `tests/native_dialog_guards.rs`（沿 `log_guards` 的
  BANNED-token 先例）：递归扫全仓 `.rs`，每处 `rfd::` 引用必须位于门控区
  （回看 5 行内有 `#[cfg(not(test))]` 或 `// rfd-gate: prod-only` 标记），
  否则失败并点名文件与行；文件头注释写清标记约定与修法；验证：守卫测试
  通过，且临时在任一非门控文件加一行 `rfd::` 引用时测试失败并点名、撤销后
  恢复通过（手工演练一次）

## 4. 走钢丝代码简化与全量回归

- [x] 4.1 移除 `quit_pairing` / `quit_busy` 中"spawn 后手动取消防弹框"的
  取消语句与"绕开 run_until_parked"的绕行注释（断言语义不变，回归直白
  写法）；验证：`cargo test --bin balabala-agent-gui` 全绿
- [x] 4.2 静默端到端确认：`cargo test --bin balabala-agent-gui -- --nocapture`
  全程无 rfd 回退提示行（"unsupported environment"）、屏幕上无弹框（人工
  目击确认一次）；验证：全绿 + 无该提示行 + 目击确认
- [x] 4.3 全量回归：`cargo test --workspace` 全绿且
  `cargo clippy --workspace --all-targets` 零新警告

## Workflow follow-up

- 全部任务完成后按项目流程 review，再 `/opsx-archive no-native-dialogs-in-tests`
  （届时同步 `test-hermeticity` 主 spec 并归档本 change）。
