# Tasks

## 1. crate 骨架与词汇（design D1）

- [x] 1.1 `crates/notice/` 建 crate：`Cargo.toml`（依赖 kameo/gpui 沿用既有栈）、`src/lib.rs`（模块划分文档头：纯内存域、不登记 ServiceRegistry）、workspace 成员登记。验证：`cargo build -p notice` 绿。
- [x] 1.2 `contract.rs`：`NoticeSpec { level, message, timeout }`、`NoticeLevel`（Info/Warning/Error，`as_str` 读口）、`NoticeFeedback { kind: Expired|Clicked }`、类型擦除端口类型别名。验证：单元测试覆盖级别词面与反馈种类判别，`cargo test -p notice` 绿。

## 2. vm：双通道队列（design D3/D4）

- [x] 2.1 `vm/mod.rs`：`NoticeVM` actor —— 双通道（info/warning 4 槽、error 2 槽）+ 各自 FIFO 待映队列；`Show` 消息按级别入通道、满位排队、出空位补位。验证：vm 测试覆盖 spec 场景「error 满位时排队等待」「通道互不争位」「满位后队列按入队顺序出队」，`cargo test -p notice` 绿。
- [x] 2.2 上屏才起算的超时钟：上屏启动、排队不计时、届满出槽补位；点击出槽与超时出槽走同一出队口，产出 `Expired`/`Clicked` 反馈各恰一次经端口投递。验证：vm 测试覆盖「排队不计时」「超时自动消亡并补位」「点击立即出槽」「超时反馈为 Expired」「点击反馈为 Clicked」「忽略反馈不影响呈现」（虚拟时钟驱动），全绿。
- [x] 2.3 `NoticeDomain` 句柄（`spawn(&handle)` 共享 runtime、不登记 ServiceRegistry）+ 效果队列（`Show/Close` 效果 + `pending_effects()` 测试缝，dialog 同款）。验证：单测覆盖效果队列取件与 `pending_effects` 计数；`grep -rn "ServiceRegistry" crates/notice` 零命中。

## 3. client 脚手架（design D2/D7）

- [x] 3.1 `client.rs`：`NoticeClient::new(vm, me, wrap)` 类型擦除端口 + `notify(spec) -> Option<NoticeId>` 发起即忘；投递失败（域不可达/信箱满）即弃 + 日志，不阻塞不 panic。验证：client 测试覆盖「发起即忘」「通知域不可达」两场景（发起方 mailbox 收到 `NoticeFeedback` 断言 + 不可达臂），全绿；`grep -rn "pending\|received\|cancel" crates/notice/src/client.rs` 零命中（无簿记）。

## 4. view：右下角提示条（design D5）

- [x] 4.1 `view/mod.rs`：常驻 overlay 节点 + 右下角堆叠渲染；三级别可区分样式、单段文案无标题（spec「消息级别呈现」「无标题单段文案」）。验证：`cargo test -p dialog` 同款无头渲染断言——三级别样式可区分、无标题区（gpui-kit test-support `ElementSnapshot`），`cargo test -p notice` 绿。
- [x] 4.2 点击 → 出槽补位 + 回投 `Clicked`；与 dialog overlay 同屏并存不遮挡（挂载顺序相邻）。验证：view 测试覆盖「点击立即出槽」点击臂与「与弹框同屏并存」（dialog overlay 同屏 + notice 右下共存断言），全绿。

## 5. 主 crate 装配（design D5/D6）

- [x] 5.1 `Domains::bootstrap` 起 `NoticeDomain`（共享 runtime handle，dialog 同款注释口径）。验证：`cargo build` 绿；bootstrap 测试断言域可用（`pending_effects()` 读口）。
- [x] 5.2 `TerminalApp`：`notice_view` 实体 + 前台效果泵（`take_effects()` → 开/关提示条，`advance_clock` 可测）+ `render` 尾部挂载（dialog overlay 之后）。验证：集成测试用 `advance_clock` 驱动泵拍：投递一条 notice → 效果出队 → overlay 实体状态推进；`cargo test -p balabala-agent-gui` 绿。

## 6. 集成回归与 spec 对账

- [x] 6.1 全量回归：`cargo test`（workspace 全成员）绿。验证：测试输出零失败。

  实跑：`cargo test --workspace` 退出码 0、零失败（含 `cargo build` 绿）。

- [x] 6.2 spec 场景对账：`specs/notice/spec.md` 逐场景列出测试名映射；`openspec validate add-notice-module` 通过。验证：对账清单场景↔测试名一一对应。

  `openspec validate add-notice-module` → `Change 'add-notice-module' is valid`。

  对账清单（`specs/notice/spec.md` 14 场景 → 测试名）：

  | delta 场景 | 测试名 |
  |---|---|
  | 双通道独立容量与排队 · **error 满位时排队等待** | `notice::vm::tests::error_full_new_notice_waits_for_slot`（2/2 满位不上屏、出空位按入队序补位） |
  | 双通道独立容量与排队 · **通道互不争位** | `notice::vm::tests::info_warning_full_does_not_block_error_lane`（info/warning 4 满时 error 照常上屏；error 2 槽满才排队） |
  | 双通道独立容量与排队 · **满位后队列按入队顺序出队** | `notice::vm::tests::queued_promotes_in_fifo_order`（2 条排队 → 逐个空位按 FIFO 上屏） |
  | 超时消亡且时钟上屏才起算 · **排队不计时** | `notice::vm::tests::queued_notice_clock_starts_only_on_screen`（排队 150ms > 时限仍零效果零反馈，上屏后才走完时限） |
  | 超时消亡且时钟上屏才起算 · **超时自动消亡并补位** | `notice::vm::tests::timeout_expires_and_promotes_waiter` |
  | 点击消亡 · **点击立即出槽** | `notice::vm::tests::click_discharges_immediately_and_promotes`（VM 臂）+ `notice::view::tests::click_discharges_row_immediately_and_promotes_waiter`（view 臂，真实命中测试，本地立即移除 + 补位） |
  | 每条通知产生唯一一次反馈 · **超时反馈为 Expired** | `notice::vm::tests::expiry_delivers_expired_feedback_exactly_once`（含重复/迟到超时零动作） |
  | 每条通知产生唯一一次反馈 · **点击反馈为 Clicked** | `notice::vm::tests::click_delivers_clicked_feedback_exactly_once`（含重复点击零动作） |
  | 每条通知产生唯一一次反馈 · **忽略反馈不影响呈现** | `notice::vm::tests::ignored_feedback_does_not_affect_queue`（反馈口空转仍呈现/消亡/补位） |
  | 消息级别呈现 · **三级别可区分** | `notice::view::tests::three_levels_render_distinguishable_styles`（三级别行上屏 + `accent_of` 三色两两互异） |
  | 消息级别呈现 · **无标题单段文案** | `notice::view::tests::single_message_renders_without_title`（窗口内仅消息一条文本、无标题元素） |
  | 右下角呈现且不遮挡弹框 · **与弹框同屏并存** | bin 侧 `view::notice::tests::notice_stack_coexists_with_dialog_overlay`（弹框居中 + 提示条右下 bounds 不相交 + 弹框确认键照常出回执）；呈现臂 `notice::view::tests::rows_stack_in_bottom_right_corner` |
  | 发起即忘的跨模块脚手架 · **发起即忘** | `notice::client::tests::notify_is_fire_and_forget`（返回即忘，反馈自达 mailbox，连发不受影响） |
  | 发起即忘的跨模块脚手架 · **通知域不可达** | `notice::client::tests::notify_fails_silently_when_domain_unreachable`（静默失败 + 留日志、不阻塞不 panic、后续发起不受影响） |

  装配与通路面（非 spec 场景，对应 tasks 5.1/5.2 与 design D7）：
  `vm::tests::bootstrap_spawns_usable_notice_domain`（域句柄可用 + `pending_effects` 读口）、
  `view::notice::tests::pump_shows_and_closes_notice_overlay_by_effects`（`advance_clock` 驱动泵拍：投递 → 效果出队 → overlay 实体推进）、
  `notice::client::tests::click_feedback_reaches_initiator_mailbox`（反馈口端到端）、
  `notice::vm::tests::effect_queue_take_and_pending_count` / `spawn_starts_usable_and_stopped_vm_fails_fast`（2.3 起法与效果队列）、
  `notice::view::tests::stale_close_does_not_dismiss_newer_row`（迟到 Close 不误关）。

## Workflow follow-up

- 归档 change 并核对归档结果（`openspec archive add-notice-module`）。
- 后续接线（失败反馈改道 notice、挂账「提注意」）另行立项，不并入本 change。
