# Tasks

## 1. dialog 通知框超时语义（先立，design D4/D5）

- [x] 1.1 `crates/dialog/src/contract.rs`：`Show.timeout` 注记改「通知框生效」、`needs_feedback` 注记同步措辞；新增 `pub const NOTICE_TIMEOUT: Duration = 8s`。验证：`cargo build -p dialog` 绿，常量有 doc 注明可被发起点覆盖。
- [x] 1.2 `crates/dialog/src/vm/mod.rs`：通知框呈现时起超时钟；超时关框出队（`Effect::Close`）不铸回执；队列推进条件 = 产生回执**或**通知出队。验证：vm 测试补「通知超时自动关闭」「通知排队不计时」两场景（对应 delta），既有 dialog vm/client 测试全绿。
- [x] 1.3 overlay 面对账：确认 `view` 对超时出队零特殊改动（纯 VM 行为），若需最小改随本任务落。验证：`cargo test -p dialog` 全绿。

## 2. 转发 helper 与生产点改道（design D1/D2/D3）

- [x] 2.1 主 crate `Domains` 加 `notify_dialog` 转发 helper：路由判归属（表单在途 + `SOL_ACTION_CREATE` → `workspace.form_fail`，D7 迁位）→ `log::info!("[notice]")` 镜像 → `dialog.tell(Show { spec: Notice{…}, timeout: NOTICE_TIMEOUT, … })`。验证：vm 单测覆盖两分支（路由命中走 form_fail + Show；未命中仅 Show），业务键零入 dialog 词汇表（`grep` dialog crate 无 `SOL_ACTION`/`action_id`）。
- [x] 2.2 sessions 效果消费改道：`Domains::dispatch` 的 `VmEffect::Notice` → `notify_dialog`。验证：既有「效果 → notice」测试随迁断言口径（改查 dialog 效果队列/`pending_effects`）后绿。
- [x] 2.3 app.rs 各泵直写显示位处（lua/cpp/workspace 效果泵）改道 `notify_dialog`。验证：受影响的泵测试随迁断言口径后绿。
- [x] 2.4 `HostAnswerPort` 改持 `DialogDomain` 直投，删除 `AnswerNotices`（`Arc<Mutex<Vec>>` 传送带）。验证：`vm/answer` 相关测试随迁后绿，`grep -rn 'AnswerNotices' src` 零命中。

## 3. notice 机制退役（后破，design D6 ③）

- [x] 3.1 删 `src/view/shell/notices.rs`、`src/vm/notice.rs`，清 `Domains::take_notices / with_notice_mut / notice / answer_notices` 与 `DomainHandles::notice_text`。验证：`cargo build` 绿；`grep -rn 'push_notice\|NoticeVM\|take_notices' src` 零命中。
- [x] 3.2 红条渲染退役：`src/view/shell/mod.rs` 的 `SidebarSnapshot.notice` 接线与 workspace-service `SidebarSnapshot` 的 `notice` 字段移除。验证：`cargo build` 绿，`cargo test -p workspace-service` 绿。
- [x] 3.3 app.rs 泵拍 notice 消费段删除（路由已迁 2.1），保留转发点日志镜像。验证：`cargo test -p balabala-agent-gui` 绿。

## 4. 集成回归与 spec 对账

- [x] 4.1 全量回归：`cargo test`（workspace 全成员）绿。验证：测试输出零失败。
- [x] 4.2 与 specs delta 三场景逐条对账（关闭出队 / 通知超时自动关闭 / 排队不计时），各有一条测试名可指认；`openspec validate retire-notice-merge-dialog` 通过。验证：对账清单列出测试名到场景的映射。

  对账清单（`specs/dialog/spec.md` delta → 测试名）：

  | delta 场景 | 测试名 |
  |---|---|
  | 通知框无回执 · **关闭通知即出队** | `dialog::vm::tests::notice_dismiss_dequeues_without_receipt_or_clock`（关框出队 + 零回执 + 下一个开框）；上屏面 `dialog::view::tests::notice_view_dismisses_without_receipt`、`view::dialog::overlay_tests::notice_overlay_dismiss_dequeues_without_receipt` |
  | 通知框无回执 · **通知超时自动关闭** | `dialog::vm::tests::notice_timeout_closes_and_dequeues_without_receipt`（超时关框出队、不铸回执、队列推进） |
  | 通知框无回执 · **通知排队期间不计时** | `dialog::vm::tests::queued_notice_clock_starts_only_on_open`（排队不关不换，开框才起钟）；反馈框对照 `queued_dialog_clock_starts_only_on_open` |
  | 消息级别 · **开框效果携带级别** | `dialog::vm::tests::notice_dismiss_dequeues_without_receipt_or_clock`（Open 效果带 Error 级别）；上屏面 `dialog::view::tests::notice_renders_message_level` |
  | 消息级别 · **级别不带来回执** | `dialog::vm::tests::notice_dismiss_dequeues_without_receipt_or_clock`（Error 级别 dismiss 全程零回执且立即呈现下一个） |

  转发链路（主 crate，D1/D2）：`vm::tests::notify_dialog_routes_form_failure_and_tells_dialog`（路由两分支）、`vm::tests::failed_control_reply_shows_notice`（效果 → 通知框点名）。

## Workflow follow-up

- 归档前经项目评审确认弹框超时 8s 默认值手感（可调，不影响 spec）。
- 满足评审要求后归档 change 并核对归档结果。
