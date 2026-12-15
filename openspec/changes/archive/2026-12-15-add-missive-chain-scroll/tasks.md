# Tasks

## 1. 链体滚动实现

- [x] 1.1 在 `crates/detail-content/src/view/missive/mod.rs` 的 Ready 分支
  `missive-chain-body` 上按 design D2 加 `.min_h(px(0.))` 与
  `.overflow_y_scroll()`（与 `missives-list` 模式逐项对齐；loading /
  error 分支不动）。验证：`cargo test -p detail-content` 编译通过且
  既有链 viewer 用例全部保持绿色。

## 2. 滚动行为测试（随本组落地）

- [x] 2.1 在 `crates/detail-content/src/view/tests.rs` 新增用例：渲染一条
  高度超出 pane 的链（更小窗口或更多成员），断言滚动前链尾成员 /
  回答框 bounds 落在 `missive-chain-pane` 之外，经
  `window.scroll("missive-chain-body", …)` 后其 bounds 进入 pane 内
  （`gpui_kit::test::TestEventExt::scroll` + `find(...).bounds()`）。
  验证：该用例单独运行通过，且临时去掉 1.1 的样式时它失败。
- [x] 2.2 同文件补两个边界用例：短链完整显示无需滚动（回答框 bounds 在
  pane 内）；Loading / Failed 页仍填满 pane 且不随滚动移动。验证：
  `cargo test -p detail-content` 全绿。

## 3. 集成回归与验收

- [x] 3.1 跑工作区测试确认无跨 crate 回归：`cargo test --workspace`。
  验证：命令退出码 0。
- [x] 3.2 跑 CI 同款 lint：`cargo clippy --workspace --all-targets --locked`。
  验证：无新增告警（打印守门门禁通过）。
- [x] 3.3 headed 手动验收：运行 app 打开一条多成员书信链，滚轮/触控板
  可滚到链尾看到回答框/问题表单并正常提交；加载中与失败页无滚动；
  text / markdown viewer 行为不变。验证：逐项观察记录。
- [x] 3.4 `openspec validate add-missive-chain-scroll --strict` 通过。

## 4. 可见滚动条（headed 验收反馈纳入，design D4）

- [x] 4.1 `crates/detail-content/src/view/missive/mod.rs`：链体加
  `.track_scroll(&ScrollHandle)`（句柄住视图），pane 加 `.relative()` 并
  仅在 Ready 分支叠
  `div().absolute().inset_0().child(Scrollbar::vertical(&handle)
  .viewport_from_layout())`（不设 mode → 主题默认 `Scrolling`，与 editor
  一致）；补测试缝读 (offset, max_offset)。验证：`cargo test -p detail-content`。
- [x] 4.2 `crates/detail-content/src/view/tests.rs` 补滚动条断言：超高链
  `max_offset > 0`（滚动条有范围）且 overlay 铺满 pane、滚动后
  `offset < 0`；短链 `max_offset == 0`（不显示）；Loading / Failed 页无
  overlay。验证：`cargo test -p detail-content` 全绿。
- [x] 4.3 回归：`cargo test --workspace` 与
  `cargo clippy --workspace --all-targets --locked` 退出码 0、无新增告警；
  `openspec validate add-missive-chain-scroll --strict` 通过。

## Workflow follow-up

- 评审通过后运行 `/opsx-archive` 归档本 change（归档时 delta 并入
  `openspec/specs/detail-content/spec.md`）。
