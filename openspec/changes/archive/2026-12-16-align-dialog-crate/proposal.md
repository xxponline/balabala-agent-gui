# Proposal: align-dialog-crate

## Why

dialog 域是纯内存域（无 IO、不落盘、无外部资源），但实现被摆成了 service 域
形态：crate 名叫 `dialog-service`、actor 住在 `service.rs`、注册进
ServiceRegistry 第 8 项并挂 `on_crash` 上报、view 还留在主 crate
（`src/view/dialog/`）。仓库既定的两形态里它哪一种都不完全对齐（service 域 =
service+vm+view + 登记；纯内存域 = vm+view、不登记，先例 `detail-content`）。
功能面已稳定且无在途改动，现在按 `detail-content` 先例收口边界。

## What Changes

- **crate 改名 `dialog-service` → `dialog`**：`crates/dialog-service/` →
  `crates/dialog/`（纯内存域命名对齐 `detail-content`，不带 `-service`）。
- **目录对齐 vm + view**：`src/service.rs` → `src/vm/mod.rs`（`DialogVM`
  actor + `DialogDomain` 句柄）、`src/shared.rs` → `src/vm/shared.rs`（效果
  队列）；`contract.rs` / `client.rs` 原位不动；`service_tests.rs` →
  `vm/tests.rs`。
- **view 迁入 crate**：`src/view/dialog/mod.rs`（`DialogView` overlay 三型
  组件）→ `crates/dialog/src/view/mod.rs`；crate 增 `gpui-kit`
  （features 同 asset/missive）与 dev `gpui-kit` `test-support`；crate 侧
  新增自足冒烟（cpp 先例：以 view 为根开窗，不依赖 TerminalApp）。
- **退出 ServiceRegistry**：dialog 不再直起登记（去
  `registry.mark_available("dialog")` 与 `on_crash_hook`），
  `spawn_service(&handle, on_crash)` → `DialogDomain::spawn(&handle)`，
  `SERVICE_MAILBOX_BOUND` → `VM_MAILBOX_BOUND`，删崩溃注入钉 `CrashProbe`
  与其上报测试。
- **留 bin 的墙**：`dialog_wake` 前台泵（app.rs 50ms 定时取件开/关
  overlay）、`TerminalApp.dialog_view` 字段与 render 挂载、驱动
  TerminalApp 的 `overlay_tests.rs` 集成测试留 bin（薄壳 re-export，保
  bin 内既有引用零改；solution_config 先例）。
- **下游依赖改名**：`agent-service` 改依赖 `dialog`（Cargo.toml /
  contract.rs / service.rs 含测试），`DialogClient::new` 调用点仅路径改名。
- **行为零变化**：弹框排队串行、排队不计时、超时兜底默认值、取消即默认
  反馈、同键覆盖撤旧、通知框无回执、回执失败不阻塞队列、overlay 前台泵、
  测试无原生对话框逐条不变；唯一可观察差 = debug 面板少一行 `dialog`
  服务状态（取消服务定位的直接后果）。

## Capabilities

无 —— `.openspec.yaml` 声明 `skip_specs: true`（行为不变的纯结构重构；
先例：`workspace-view-crate-move`、`asset-package-merge` 等）。不为过校验
发明需求。

## Impact

- **crates/dialog（原 dialog-service）**：目录重组（flat → `vm/` +
  `view/`）+ gpui-kit 依赖；`contract` / `client` 跨边界词汇零变化。
- **主 crate**：`src/view/dialog/mod.rs` 面板本体删除（视图实体检入
  crate，bin 留薄壳挂测试）；`src/app.rs` / `src/vm/mod.rs` import 路径改；
  `src/view/mod.rs` 的 `pub mod dialog` 指向薄壳；ServiceRegistry 少一项
  （注册表测试 8 → 7）。
- **crates/agent-service**：Cargo.toml + `contract.rs` + `service.rs`
  （含测试）依赖名与起法改名。
- **无行为/数据/持久化变化**；回滚 = revert 本 change。
