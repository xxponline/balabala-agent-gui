# Proposal

## Why

应用里同时存在两条「对用户发声」的通路：dialog 模块的 overlay 弹框（含
`DialogSpec::Notice` 通知框）与 notice 域的失败点名红条。两套机制职责重叠
（失败提示既走过红条也走过 Notice 弹框），而红条管道还背着三笔债：

1. **管线死重** —— `AnswerNotices`（`Arc<Mutex<Vec>>` 传送带）与
   `NoticeVM.queue` 是为规避「Entity 只能主线程改」而生的手工队列；
   `DialogDomain` 是 kameo 句柄，`tell` 天然线程安全，整条传送带不需要存在。
2. **丢失败** —— 泵拍消费 `take_notices().pop()` 只取最新一条，同拍多条失败
   只剩一条上红条，其余连日志都不留。
3. **归属漂移** —— 红条小件住在 `view/shell`，消费者却 100% 在 vm/app（考古结论，
   见 change 讨论记录）；notice 显示位、路由、队列分散在四处。

决定：notice 机制整体退役，失败反馈功能合并进 dialog 模块——dialog 成为
「对用户发声」的唯一归属；为免串行弹框失败连发时堆积待关，通知框获得
自动超时关闭语义。

## What Changes

- **BREAKING**（对内 API）：notice 域退役 —— `vm::notice::NoticeVM`、
  `view::shell::notices`（`Notice` 别名 + `push_notice`）、`vm::answer::AnswerNotices`、
  `Domains::take_notices / with_notice_mut / notice` 句柄、`SidebarSnapshot.notice`
  与 shell 红条渲染全部移除。
- 失败反馈统一改走 `DialogSpec::Notice`：sessions 效果、lua/cpp/workspace 泵、
  answer port 等生产点改道为 `DialogDomain::tell(Show{…})`；串行队列一条不丢，
  顺带修复「同拍丢失败」。
- **BREAKING**（dialog 语义）：通知框（无需反馈弹框）由「无回执、无超时时钟」
  改为「无回执、**起超时钟，超时自动关框出队**」；人工关闭与超时出队对发起方
  均无感（本就无回执）。消息级别语义不变。
- D7 路由键语义保留但迁位：`action_id` 判归属（表单在途失败 → 行内错误）
  从 app 泵拍迁到失败消费点（那里持有 action_id），`workspace.form_fail` 照调；
  **业务键永不进 dialog crate**（contract D10 不破）。
- `[notice]` 冒烟日志镜像保留在转发点（转发即落 `log::info!`，不再有丢档）。
- host::dialogs（fatal/exit 原生低频框）不动；console surface 的断开态
  「disconnect notice」是终端组件自有渲染，不在此列。

## Capabilities

### New Capabilities

（无）

### Modified Capabilities

- `dialog`: 通知框超时语义修订 —— 「无需反馈的弹框 SHALL 无回执、无超时时钟」
  改为「无回执、起超时钟、超时自动关框出队」；消息级别条款中「无超时钟」措辞
  同步修订。其余需求（排队不计时、队首出结果前不出下一个、取消与超时同默认
  反馈等）不变。

其余提及 "notice" 的能力（`node-actions` *Action failures surface as a named
notice*、`service-config` *naming the operation*、`agent-shell` / `agent-ask`
的失败点名措辞）均为行为级（"on-screen notice"），弹框呈现照常满足，零 delta。

## Impact

- **主 crate**：`src/vm/notice.rs`（删）、`src/view/shell/notices.rs`（删）、
  `src/vm/answer.rs`（AnswerNotices 删除，port 改持 `DialogDomain`）、
  `src/vm/mod.rs`（Domains 字段/读口清理、dispatch 改道）、`src/vm/handles.rs`
  （`notice_text` 等读口）、`src/app.rs`（泵拍消费段改道 + 路由迁位）、
  `src/view/shell/mod.rs`（红条渲染、`SidebarSnapshot.notice`）。
- **crates/dialog**：`contract.rs`（`Show.timeout` 对通知框生效、`needs_feedback`
  注记）、`vm/mod.rs`（通知框起超时钟、超时出队）。
- **crates/agent-service**：`VmEffect::Notice` 发出端不变，消费端（Domains 转发）
  改道为 tell dialog。
- **测试**：「成功路径零噪音」断言改查 `DialogDomain::pending_effects()`；
  红条/路由相关测试迁 overlay 口径；dialog crate 超时测试补通知框场景。
- **依赖**：无新增 crate 边（dialog 是叶子；生产点经 `Domains` 持有的句柄转发，
  不引入 service crate → dialog 依赖）。
