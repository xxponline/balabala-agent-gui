# Tasks

## 1. crate 骨架与词汇（design D1）

- [ ] 1.1 `crates/notice/` 建 crate：`Cargo.toml`（依赖 kameo/gpui 沿用既有栈）、`src/lib.rs`（模块划分文档头：纯内存域、不登记 ServiceRegistry）、workspace 成员登记。验证：`cargo build -p notice` 绿。
- [ ] 1.2 `contract.rs`：`NoticeSpec { level, message, timeout }`、`NoticeLevel`（Info/Warning/Error，`as_str` 读口）、`NoticeFeedback { kind: Expired|Clicked }`、类型擦除端口类型别名。验证：单元测试覆盖级别词面与反馈种类判别，`cargo test -p notice` 绿。

## 2. vm：双通道队列（design D3/D4）

- [ ] 2.1 `vm/mod.rs`：`NoticeVM` actor —— 双通道（info/warning 4 槽、error 2 槽）+ 各自 FIFO 待映队列；`Show` 消息按级别入通道、满位排队、出空位补位。验证：vm 测试覆盖 spec 场景「error 满位时排队等待」「通道互不争位」「满位后队列按入队顺序出队」，`cargo test -p notice` 绿。
- [ ] 2.2 上屏才起算的超时钟：上屏启动、排队不计时、届满出槽补位；点击出槽与超时出槽走同一出队口，产出 `Expired`/`Clicked` 反馈各恰一次经端口投递。验证：vm 测试覆盖「排队不计时」「超时自动消亡并补位」「点击立即出槽」「超时反馈为 Expired」「点击反馈为 Clicked」「忽略反馈不影响呈现」（虚拟时钟驱动），全绿。
- [ ] 2.3 `NoticeDomain` 句柄（`spawn(&handle)` 共享 runtime、不登记 ServiceRegistry）+ 效果队列（`Show/Close` 效果 + `pending_effects()` 测试缝，dialog 同款）。验证：单测覆盖效果队列取件与 `pending_effects` 计数；`grep -rn "ServiceRegistry" crates/notice` 零命中。

## 3. client 脚手架（design D2/D7）

- [ ] 3.1 `client.rs`：`NoticeClient::new(vm, me, wrap)` 类型擦除端口 + `notify(spec) -> Option<NoticeId>` 发起即忘；投递失败（域不可达/信箱满）即弃 + 日志，不阻塞不 panic。验证：client 测试覆盖「发起即忘」「通知域不可达」两场景（发起方 mailbox 收到 `NoticeFeedback` 断言 + 不可达臂），全绿；`grep -rn "pending\|received\|cancel" crates/notice/src/client.rs` 零命中（无簿记）。

## 4. view：右下角提示条（design D5）

- [ ] 4.1 `view/mod.rs`：常驻 overlay 节点 + 右下角堆叠渲染；三级别可区分样式、单段文案无标题（spec「消息级别呈现」「无标题单段文案」）。验证：`cargo test -p dialog` 同款无头渲染断言——三级别样式可区分、无标题区（gpui-kit test-support `ElementSnapshot`），`cargo test -p notice` 绿。
- [ ] 4.2 点击 → 出槽补位 + 回投 `Clicked`；与 dialog overlay 同屏并存不遮挡（挂载顺序相邻）。验证：view 测试覆盖「点击立即出槽」点击臂与「与弹框同屏并存」（dialog overlay 同屏 + notice 右下共存断言），全绿。

## 5. 主 crate 装配（design D5/D6）

- [ ] 5.1 `Domains::bootstrap` 起 `NoticeDomain`（共享 runtime handle，dialog 同款注释口径）。验证：`cargo build` 绿；bootstrap 测试断言域可用（`pending_effects()` 读口）。
- [ ] 5.2 `TerminalApp`：`notice_view` 实体 + 前台效果泵（`take_effects()` → 开/关提示条，`advance_clock` 可测）+ `render` 尾部挂载（dialog overlay 之后）。验证：集成测试用 `advance_clock` 驱动泵拍：投递一条 notice → 效果出队 → overlay 实体状态推进；`cargo test -p balabala-agent-gui` 绿。

## 6. 集成回归与 spec 对账

- [ ] 6.1 全量回归：`cargo test`（workspace 全成员）绿。验证：测试输出零失败。
- [ ] 6.2 spec 场景对账：`specs/notice/spec.md` 逐场景列出测试名映射；`openspec validate add-notice-module` 通过。验证：对账清单场景↔测试名一一对应。

## Workflow follow-up

- 归档 change 并核对归档结果（`openspec archive add-notice-module`）。
- 后续接线（失败反馈改道 notice、挂账「提注意」）另行立项，不并入本 change。
