# Proposal

## Why

应用需要"向操作者要一次反馈"的通用通路（首个落点 = 关闭会话前的确认框；overlay 三型含文本输入，供后续带输入的弹框接入），而现有弹框手段只有两样：原生 rfd 框（做不了文本输入、且被 `no-native-dialogs-in-tests` 门控）和散落在 `app.rs` 的单槽 `dialog_op`（与业务动词硬编码耦合）。需要一个可排队、带超时兜底、且业务逻辑不穿透模块边界的 dialog 模块。

## What Changes

- 新增 `crates/dialog-service`（第 7 域，kameo actor 范本同其他域）：
  - `DialogVM` actor：接收 Show、**排队串行**（队首才开框）、开框时 arm 超时（`sleep → self.tell` 自投消息）、pending 查表裁决单赢家（人答/超时先到先得，迟到丢弃）、赢家落 Close 效果 + 回执投递；
  - `contract`：跨边界词汇仅 `DialogSpec / Answer / Feedback / DialogId / Show / Cancel / Effect(Open|Close)`——业务键与执行逻辑不进本 crate；
  - `client` 脚手架 `DialogClient<K>`：发起方内嵌，`show / received / cancel` 三个调用面，持有回执口（发起方消息构造器 + tell），pending 对账 + 同键覆盖撤旧框。
- GUI 半边：`src/view/dialog/` 同窗口 **overlay**（Confirm / Input / Notice 三型）+ `src/app.rs` 新增 `dialog_wake` 前台泵（effect 取件画/关框，asset wake 同款、无回调跨线程、测试可按拍驱动）。
- `src/vm/mod.rs`：Domains 装配第 7 个 `spawn_service`（裸 spawn、有界信箱、crash 只上报不拉起，同既有纪律）。
- 第一个使用方：`crates/agent-service` 增 `AgentMsg::DialogFb(Feedback)` 回执臂 + 关闭会话确认框用法（示例落点）。
  - **口径变更（操作者拍板 C）**：原计划的 Rename 弹框作罢 —— 会话复合身份 = `composite_id(project_root, name)`，书信 `from.id` 在 spawn 时固化，答复投递（`answer.rs` `find_session` + `outbox.get`）与 handoff 路由都按它重建比较，改 name 会让既有书信投递判死；身份稳定属另一 change 的边界，本 change 保持纯增量。overlay 的 `Input` 三型能力保留（spec 需求不减）。
- 语义决策：超时钟在**开框时**起（排队等待不计时）；取消/X = 送 default 值经同一回执（与超时不区分）；无需反馈的 Notice 无回执无超时、dismiss 即出队。
- 原生 `host::dialogs` 不动，继续负责 fatal/exit 低频框。

## Capabilities

### New Capabilities

- `dialog`: 弹框服务的跨边界契约（发起/对账脚手架）、DialogVM 排队与超时兜底裁决、overlay 呈现与回执通路、测试可观测性。

### Modified Capabilities

（无——`test-hermeticity` 两条原生框约束不被触碰：overlay 非原生；`view-model` 的 fatal 弹框路径不变。）

## Impact

- 新增 `crates/dialog-service`（contract / service / shared / client 四件）。
- 修改：`src/app.rs`（dialog_wake 泵 + overlay 装配）、`src/vm/mod.rs`（第 7 域装配）、`crates/agent-service/src/{contract,service}.rs`（回执臂 + 使用示例）、根 `Cargo.toml`（workspace 成员）。
- 新增 `src/view/dialog/`（overlay 组件 + 测试）。
- 依赖：新 crate 依赖 kameo / tokio / log，与既有域同源；不引入新第三方库。
- 不改动：`host::dialogs`、既有六个域的 wake 泵、`dialog_op` 单槽语义（fatal/quit 路径继续用）。
