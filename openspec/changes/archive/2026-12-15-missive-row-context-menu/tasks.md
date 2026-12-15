# Tasks

## 1. 契约：`MissiveInfo` 携带 `打开` 描述符

- [x] 1.1 在 `crates/missive-service/Cargo.toml` 加零依赖 `contracts`
      路径依赖；`contract.rs` 给 `MissiveInfo` 加
      `actions: Arc<[ActionDesc]>` 字段并新增声明函数
      `missive_actions()`（共享 `OnceLock`，id `open`、label `打开`、
      `execution: ExecutedBy::View`、无 checked/children，D4）。
      验证：`cargo check -p missive-service` —— 编译器点名全部
      `MissiveInfo` 构造点（字段无缺省，D1 保障）。
- [x] 1.2 补齐全部构造点：`From<Missive> for MissiveInfo`（`service/mod.rs`
      单一收口，D2）填充 `missive_actions()`；`contract.rs` 契约面测试、
      `view/panel_tests.rs` 与 `view/debug_tests.rs` 的 fixture、
      `crates/detail-content/src/test_fixtures.rs` 的链 fixture 逐处补
      字段（测试 fixture 用 `missive_actions()` 同源填充，保持与发布
      行一致）。验证：`cargo check --workspace --all-targets` 通过。
- [x] 1.3 契约面测试（`contract.rs` tests 或 `service/tests.rs`）：
      发布快照的活跃侧与已完成侧每行恰带一条描述符 —— id `open`、
      label `打开`、`ExecutedBy::View`；链读回执行同源携带（D2）。
      验证：`cargo test -p missive-service` 中该用例通过。

## 2. 视图：书信行右键菜单

- [x] 2.1 `crates/missive-service/src/view/panel.rs`：`missive_row` 签名
      改为接收 `host: Arc<dyn MissiveHost>` + `id: i64`（D5），行内
      构建左键 listener 与 `.context_menu()`（gpui_kit
      `ContextMenu`/`ContextMenuExt`/`PopupMenuItem`，D6）—— 菜单项
      平铺单项 `打开`，点击走 `host.open_missive(id, cx)` 与左键同一缝；
      两处调用点（活跃侧/已完成侧）同步改。验证：`cargo check -p
      missive-service` 且既有 `panel_tests` 全绿
      （`cargo test -p missive-service`）。
- [x] 2.2 `panel_tests.rs` 新增右键用例：`window.right_click("missive-row-<id>")`
      后 `find_all_by_role(Role::MenuItem)` 恰 1 项且 label 为 `打开`
      （workspace `panel_tests` 同款锚点法）；`within("popup-menu")`
      点击该项后 FakeHost 的 `opens` **恰好**收到一条该 id —— 同时钉住
      "右键本身不额外触发开签"（Risk 第一条）；再断言右键/菜单激活后
      行列表与 `show_finished` 不变。验证：`cargo test -p missive-service`
      该用例通过，且既有左键开签用例原样通过（spec: Left click behavior
      is unchanged）。

## 3. 集成验证

- [x] 3.1 全仓回归：`cargo test --workspace` 全绿（覆盖
      `src/view/shell/missives_tests.rs` 真实 app 侧的左键开签路径与
      detail-content 链视图 fixture）；`openspec validate --change
      "missive-row-context-menu"` 通过。验证：两条命令退出码 0。

## Workflow follow-up

- 实现完成、评审通过后运行 `/opsx-archive` 归档本 change。
