# Proposal

## Why

`cargo test` 会弹出原生 **"Interrupt and quit?"** 确认框（`confirm_close` 的 rfd
外壳），且一次跑能弹出多个。测试的静默目前只靠一条**纪律**维持——"弹框任务
spawn 后、执行器轮询前手动 `_dialog_task = None` 取消"——没有任何机制保证；
一旦调度窗口被踩中（已多次目击），原生弹框现形而测试照样全绿（异步 sheet
路径零日志、零阻塞）。测试运行必须在**构造上**不可能触达原生 UI，而不是靠
每个测试作者记得取消任务。

## What Changes

- `confirm_close`（退出/关闭中断确认）的 rfd 弹框外壳改为**生产构建专属**：
  测试构建里同一分支只落 `dialog_op` 槽并完成一个 no-op 任务——`dialog_op`、
  `_dialog_task.is_some()` 等既有观测面与全部判决/执行体测试语义**零变化**。
- 盘点并同样收口其余原生弹框出口（`confirm_create`、各 `pick_folder` 文件
  选择器、启动致命错误框）：rfd 胶水**集中到单一生产门控模块**，测试构建取
  no-op 实现，杜绝"下一个人忘了哪处有纪律"。
- 新增源码守卫测试：`rfd::` 只允许出现在生产门控模块内（沿用
  `log_guards` / `launcher_zone_guards` 的 BANNED-token 先例）。
- `quit_pairing` 等测试里"spawn 后手动取消防弹框"的走钢丝代码随之简化
  （保留亦无害）。
- **生产行为零变化**（无 **BREAKING**）：用户侧的中断确认、创建确认、
  文件选择、致命错误框逐一照旧。

## Capabilities

### New Capabilities

- `test-hermeticity`: 测试运行的隔离性——测试构建永不弹出原生对话框、永不
  阻塞等待对话框输入；弹框**决策**的可观测面（判决、动词槽、执行体）在测试
  中完整保留，缺席的只是原生外壳。该能力可随系统演进继续拥有"测试运行不触达
  原生 UI"的后续要求（进程退出、通知等）。

### Modified Capabilities

（空——生产侧中断确认/创建确认等既有需求的行为描述不变，仅其"外壳在测试
构建中缺席"的运行域约束由新能力承担。）

## Impact

- **代码**：`src/app.rs`（`confirm_close`）、`src/launcher/mod.rs`
  （`confirm_create` / `pick_and_choose` / 启动错误框）、
  `crates/lua-language-service`、`crates/cpp-language-service`、
  `crates/workspace-service`（solution_config 选择器）的 rfd 调用点；新增
  一个生产门控的对话框胶水模块。
- **测试**：既有弹框相关断言（`dialog_op` / `_dialog_task`）不受影响；新增
  源码守卫与"确认分支在测试构建零原生副作用"的回归测试。
- **依赖/系统**：不引入新依赖；`rfd` 仅被门控模块引用。
