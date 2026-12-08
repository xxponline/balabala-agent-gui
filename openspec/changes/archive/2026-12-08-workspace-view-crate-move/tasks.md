# Tasks

## 1. 依赖基座

- [x] 1.1 workspace-service Cargo 增 `gpui-kit = { version = "0.9.0",
  features = ["syntect"] }`（asset 逐字同款）与 `rfd = "0.15.0"`
  （与根包同版同编译单元），dev 增 `gpui-kit` `test-support`；
  **验证**：`cargo check -p workspace-service` 通过（既有代码零触碰），
  `cargo tree -p workspace-service` 中 gpui-kit/rfd 单源。

## 2. workspace-overview 迁移

- [x] 2.1 面板本体迁 `crates/workspace-service/src/view/`（含
  `WorkspaceOverviewEvent`、`SidebarSnapshot`、`TextTooltip` 随迁），
  `WorkspaceOverviewHost` 窄缝 trait 同居（design D2 形状）；词汇改道
  （行类型 → `crate::vm`、节点 id/徽标键/RepoState → `crate::contract`、
  会话身份 → `contracts::shared`，**禁 vml 路径**）；
  **验证**：`cargo check -p workspace-service` 通过，
  `rg "view_model_layer" crates/workspace-service/src/view/` 为空。
- [x] 2.2 bin 侧接线：`AppWorkspaceHost`（src/shell，持
  `WeakEntity<TerminalApp>` + `DomainHandles`，`AppAssetHost` 同形）
  实现三方法；shell 构造点改 host 注入；app.rs 两处 import 改道；
  `src/workspace_overview/` 目录与 main.rs mod 声明删除；
  **验证**：`cargo check --workspace` 通过，
  `rg "crate::workspace_overview|src/workspace_overview" src/` 为空。
- [x] 2.3 workspace 面板既有测试零改跑绿（app.rs 的 agents_group /
  project_row_click / worktree_row / no_project / full_chain 组）；
  **验证**：`cargo test --bin balabala-agent-gui` 对应组通过，期望值
  零改写（构造点未被测试直接点名）。

## 3. solution_config 迁移

- [x] 3.1 面板本体 + `Prechecks`（含 `fs::metadata` 同步 IO 原样）迁
  `crates/workspace-service/src/view/solution_config.rs`，
  `SolutionConfigHost` 窄缝 trait 同居；`TreeSnapshot`/`create_is_noop`
  按定义点单源改道（禁 vml 路径）；
  **验证**：`cargo check -p workspace-service` 通过，
  `rg "view_model_layer" crates/workspace-service/src/view/` 为空。
- [x] 3.2 bin 薄壳收口：`src/solution_config/mod.rs` 收缩为
  `impl TerminalApp { open/close_solution_config_tab }` + 面板/预检/常量
  re-export + `#[path = "panel_tests.rs"]` 原位挂载；registry 构造点改
  host 注入（`AppWorkspaceHost` 实现第二 trait）；
  **验证**：`cargo check --workspace` 通过，bin 内
  `crate::solution_config::` 既有引用**零改**（re-export 保路径）。
- [x] 3.3 solution-config 既有测试零改跑绿（panel_tests 870 行 +
  menu/center-tabs 相关组）；
  **验证**：`cargo test --bin balabala-agent-gui solution_config` 及
  tab 组通过，期望值零改写。

## 4. bin 收口与 grep 门

- [x] 4.1 `src/ui` 按余量收口（`TextTooltip` 已随 2.1 迁出 → widgets
  空则 `src/ui` 退役、main.rs mod 删；有余量则留余量）；
  **验证**：`rg "TextTooltip" src/ crates/` 单源在 workspace-service，
  `cargo check --workspace` 通过。
- [x] 4.2 缝面 grep 审计三门：
  `rg "WeakEntity<TerminalApp>" crates/workspace-service/src/view/` 空、
  `rg "crate::domain_handles" crates/workspace-service/src/view/` 空、
  旧构造签名零残留；
  **验证**：三门全空，`rg "WorkspaceOverviewPanel::new|
  SolutionConfigPanel::new" src/ crates/` 恰两处 host 注入。

## 5. crate 自足冒烟钉（新增）

- [x] 5.1 `WorkspaceOverviewPanel` 桩 host 冒烟（cpp 先例：以面板为根
  开窗 render，不 import bin 类型）；
  **验证**：`cargo test -p workspace-service` 通过 —— 面板离开
  `TerminalApp` 可活，证明缝面完整。
- [x] 5.2 `SolutionConfigPanel` 同款桩 host 冒烟（render + 预检三态经
  桩树镜像驱动）；
  **验证**：`cargo test -p workspace-service` 通过。

## 6. 审计与全量门禁

- [x] 6.1 **期望值零改写审计**：逐钉核对无期望值改写；驱动缝/构造签名/
  目录迁移等例外**逐条记入本节清单**；
  **验证**：`git diff -U0 | grep ±assert` 对照 —— 每条 `-` 行期望值在
  `+` 行原样出现；例外清单与 diff 一一对应。

**例外清单（6.1）**：删除侧 `assert` 行 = 0；既有测试文件零改写
（`src/solution_config/panel_tests.rs` 870 行、app.rs 测试组未入 diff；
app.rs 仅 2 行 import 纯前缀替换）。驱动缝/载体适配逐条：

1. **构造签名换代 ×2（生产接线点，非测试）**：`WorkspaceOverviewPanel::
   new(app, handles, cx)` → `new(Arc<dyn WorkspaceOverviewHost>, cx)`
   （shell:405）；`SolutionConfigPanel::new(app, handles, window, cx)` →
   `new(Arc<dyn SolutionConfigHost>, window, cx)`（registry:228）。
2. **观测面可见性升格 pub(crate)→pub**：solution_config 面板字段/方法/
   常量（input/register_to_asset_manager/git_enabled/title/path_value/
   prechecks/can_submit/set_path/submit、SOLUTION_CONFIG_TAB_KEY、
   Prechecks 及方法）—— asset 5.5 同款（crate 持类型、测试留 bin 跨
   crate 驱动）。
3. **render 早退换缝**：`app.upgrade() else 空帧` + `snapshot(app_ref, cx,
   handles)` → `host.sidebar_snapshot(cx) -> Option`（None = 宿主死，同义）；
   `invoke_action`/submit 的 `app.update(..).ok()` 收进宿主实现。
4. **bin import 改道（纯前缀替换）**：`crate::workspace_overview::` →
   `view_model_layer::types::solution::view::`（4.5/D2 六服务直连禁令的
   既定门面通道，与 asset/missive view 同款）；`crate::solution_config::X`
   经薄壳 re-export 零改。
5. **crate 内词汇改道（禁 vml，方向保全）**：行类型 → `crate::vm::`；
   RepoState/project_node_id/badge_key/TreeSnapshot → `crate::contract::`；
   create_is_noop → `crate::valid_checker::`；会话身份 →
   `contracts::shared::`。
6. **doc 措辞 ×4**：view 文件中 `WeakEntity<TerminalApp>` 字样改“宿主
   弱引用”（grep 门字面清零；类型名保留在宿主实现处）。
7. **目录退役**：`src/workspace_overview/` 删除、`src/ui/` 整体退役
   （TextTooltip 唯一用户随迁）、`mod` 声明 ×2 删 —— 旧路径零残留。
8. **新增 2 冒烟钉（12 断言，纯 additions）**：cpp 先例桩 host；空帧
   断言按 `texts()` 只收录 `test_text` 的记录口径取 `is_empty()`（头部
   「workspace」未双挂，不在记录面）—— 新钉内部口径，非既有断言改写。
- [x] 6.2 全量门禁：`cargo test --workspace` ×2 全绿；`cargo clippy
  --workspace --all-targets --locked` exit 0 且 warning 不超基线
  （160）；`cargo build` 零警告；`openspec validate --all` 通过；
  HEAD worktree 四组场景对照（overview 渲染/折叠/agent 行、表单预检/
  提交）双侧一致；
  **验证**：以上命令输出留档，全部达标。

## Workflow follow-up

- 归档：`skip_specs: true` —— 无 delta 同步，直接 `/opsx-archive`。
- 提交并推送（沿 `865a065` 中文 commit 风格）。
