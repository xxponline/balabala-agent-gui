# Design

## Context

- 书信面板行由 `crates/missive-service/src/view/panel.rs` 的 `missive_row`
  从 `MissiveSnapshot`（`Vec<MissiveInfo>`）直接构建；左键经
  `MissiveHost::open_missive(id, cx)` 提交开链意图（spec:
  missive-view / Activating a row opens the missive chain detail）。
- solution-overview 的既有形态：契约函数声明 `ActionDesc`
  （`workspace-service::contract::solution_actions` 等）→ 行数据携带
  `actions` → 视图 `.context_menu()` 同步读快照构建菜单，零往返；
  `ExecutedBy::View` 的项零 invoke。asset 侧同款
  （`view_row_actions` 共享 `OnceLock` 实例）。
- `ActionDesc`/`ExecutedBy` 住零依赖中立 crate `contracts::shared`；
  `missive-service` 目前**不**依赖 `contracts`，asset/workspace 均已依赖。
- `MissiveInfo` 的构造收口在 `From<Missive> for MissiveInfo`
  （`service/mod.rs`）：发布快照（`active_snapshot`）与链读回执
  （`chain_read`）都经它。

## Goals / Non-Goals

**Goals:**

- 书信行右键菜单完全复用 solution-overview 形态：描述符随快照下传、
  视图同步构建、label 归服务、`ExecutedBy::View` 显式标注。
- `打开` 与左键走同一条 `MissiveHost::open_missive` 缝，行为逐字一致。
- 所有 `MissiveInfo` 构造点在编译期被字段缺失点名（无 `Default` 缺省）。

**Non-Goals:**

- 书信链 viewer（detail-content）成员节点不加菜单 —— 链节点无左键
  打开语义，本版不引入。
- 不新增第二条动作（认领/完成/删除等服务操作）；不引入子菜单、
  勾选项、invoke 通路。
- 不改左键行为、行显示、已完成开关、状态机与存储。

## Decisions

**D1: 描述符住 `MissiveInfo.actions`，而非视图硬编码菜单。**
用户点名"类似 Solution-overview 那边"；且 node-actions 的既有纪律是
"描述符随快照下传 ⇒ 菜单构建零往返、label 归服务"。备选"panel 视图
直接 new 一个 `打开` 项"被否：label 与执行归属漏到视图，与既定
`ExecutedBy` 显式标注纪律相悖，后续加动作时还得再迁一次契约。

**D2: 填充点 = `From<Missive> for MissiveInfo` 单一收口。**
发布快照与链读回执同源填充，杜绝"某条路径忘填"。备选"只在
`active_snapshot` 填、链读填空"被否：两步填充多一个必错点，而链读行
携带描述符是无害的 —— detail-content 链视图忽略该字段（Non-Goal）。

**D3: 唯一动作 `打开` 标 `ExecutedBy::View`。**
开签是视图能力（经 `MissiveHost` 窄缝 → app 漏斗 → detail 域），服务
无状态参与；也与左键"不产生任何服务操作"的既有 spec 一致。备选
`ExecutedBy::Service` 被否：会引入 invoke 消息，直接违反 missive-view
"Row activation performs no service operation"的对等要求。

**D4: 描述符共享 `OnceLock<Arc<[ActionDesc]>>` 实例**
（asset `view_row_actions` 同款）：所有行同一条动作，`Arc` 克隆只 bump
引用计数，`From<Missive>` 每行零分配。动作 id 用 `open`（节点动作 id
词汇与 `configure.open` 同族），label `打开`。

**D5: `missive_row` 签名改为接收 `host: Arc<dyn MissiveHost>` + `id: i64`。**
当前它接收一个预构建的 `on_open` 闭包；菜单项闭包还需要同一对
host/id 才能复用 `open_missive`。改为行内同时构建左键 listener 与
菜单项 on_click（各捕获自己的 host clone + id），两个入口共用一条缝。
返回类型维持 `AnyElement`（先 `.context_menu()` 再 `.into_any_element()`），
workspace 行同款做法。

**D6: 菜单渲染用 gpui_kit `ContextMenu`/`ContextMenuExt`/`PopupMenuItem`**
（`workspace-service::view` 同款 import）。无 `checked`、无 `children`
⇒ 平铺单项，不走 `submenu` 分支。

## Risks / Trade-offs

- [右键可能同时触发行的 `.on_click` 左键 handler，导致额外开签] →
  workspace/asset 行早已同时挂 `.on_click` + `.context_menu`，共存形态
  已被既有测试覆盖；panel_tests 将断言"右键 → 菜单激活 `打开` 后
  `opens` 恰好收到一条该 id"，若 gpui 把副键点击也路由进
  `on_click`，该断言立刻失败，届时在 listener 内按 `ClickEvent` 的
  button 过滤（改动点仅 `missive_row` 一处）。
- [`MissiveInfo` 加公开字段波及全部构造点] → 构造点约 6 处（service
  `From`、contract 测试 ×2、panel_tests、debug_tests、detail-content
  fixtures），编译期逐一点名；收口任务一次性补齐，无运行时风险。
- [链读回执携带描述符属轻微载荷膨胀] → 每行一个 `Arc` 引用计数 bump，
  无分配；detail-content 忽略该字段，行为零变化。
- [`ActionDesc` 无缺省 `execution`] → 构造点必须显式写
  `ExecutedBy::View`，漏标即编译失败（契约 crate doctest 既有保障）。

## Migration Plan

纯仓库内运行时行为增量，无持久化数据、无协议变更、无回滚步骤；
revert 提交即回到无菜单状态。

## Open Questions

- （无 —— 动作文案按需求定为 `打开`，执行归属与填充点已在 D2/D3 收口。）
