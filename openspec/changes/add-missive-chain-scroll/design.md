# Design

## Context

`MissiveChainView::render`（`crates/detail-content/src/view/missive/mod.rs`）
的根容器 `missive-chain-pane` 是 `size_full().flex().flex_col()`，Ready 分支
的链体 `missive-chain-body` 是 `w_full().flex().flex_1().flex_col()`，没有
任何 overflow 设置。GPUI flex 子项的 min-height 默认 `auto`：链体随内容
长高、超出 pane 后被裁掉，且无滚动入口 —— 这正是本次要修的症状。

仓库已有两套既定滚动模式：

- `crates/missive-service/src/view/panel.rs` 的 `missives-list`：
  `flex_1().min_h(px(0.)).overflow_y_scroll()` —— 普通 div 列表滚动；
- text/md viewer：把内容交给 `Editor` / `TextView::scrollable(true)`
  内部滚动。

链体是复合 div（成员 + 分割线 + 回答框/表单），不属于后者的可滚动原子。

## Goals / Non-Goals

**Goals:**

- Ready 链体在内容超出 pane 高度时可垂直滚动（滚轮/触控板），链尾
  回答区可滚入视野。
- 保持现有内容、交互与测试锚点（id、`test_support`）不变。

**Non-Goals:**

- 不做键盘滚动（PageUp/方向键）与滚动位置记忆。
- 不把回答框/问题表单钉在底部（整体随链滚动，见 D1）。
- 不改 text / markdown viewer 的滚动行为。

## Decisions

**D1：整链体整体滚动，回答区随链滚动（假设已记录于 proposal）。**
替代方案是把回答框固定在 pane 底部、仅链成员滚动 —— 那会改变现有
布局语义（回答框目前是链体最后一个子元素），属行为面变更，本次不做。
若日后需要可另开 change。

**D2：复用 `missives-list` 的滚动模式。** 在 `missive-chain-body` 上加
`.min_h(px(0.))` + `.overflow_y_scroll()`（`flex_1` 已有）。
- 为什么不放 pane 根：loading / error 两态是 pane 的直接子元素，溢出
  放在 Ready 链体上可让两态天然保持不可滚动（spec 场景 4）。
- 为什么不用 `Editor`/`TextView::scrollable`：链体是复合 div 集合，
  不是单一文本原子；引入编辑器/TextView 只为滚动会带来焦点、光标、
  IME 等无关行为面。
- `min_h(px(0.)` 是必需的：flex 子项 min-height auto 会撑开父级，
  没有它 `overflow_y_scroll` 不生效（`missives-list` 同款写法的成因）。

**D3：`overflow_y_scroll` 由 GPUI 元素直接消费滚轮事件，无需焦点。**
与 `missives-list` 行为一致；面板 `track_focus` 路由保持不动。

## Risks / Trade-offs

- [flex min-height auto 导致 overflow 不生效] → D2 的 `min_h(px(0.))`，
  实现时与 `missives-list` 写法逐项对齐。
- [回答表单 Textarea auto-grow 在滚动容器内增高可能顶出容器] → 整体
  滚动（D1）下增高只是增加滚动高度，不裁剪；验收时覆盖多题表单场景。
- [链刷新（回答成功）后滚动位置复位] → 可接受：刷新后回到顶部与
  换内容语义一致，不入 spec。
- [与 agent-shell 的滚轮事件传播规则冲突] → 该规则针对 console 面板与
  viewer tab 的互斥场景，链 viewer 不在其外层滚动容器内；实现时跑一遍
  现有 shell 滚动用例确认无回归。
