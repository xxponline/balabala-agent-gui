# Design

## Context

- 旧红条 notice 机制已随 change `retire-notice-merge-dialog` 退役（视为完成、
  待合主线），失败反馈当前走 dialog 的 `DialogSpec::Notice` 弹框；本 change
  不触碰该路径。
- dialog 模块（`crates/dialog`）是本模块的结构范本：纯内存域（无 IO、不
  登记 ServiceRegistry）、kameo actor + 效果队列 + `pending_effects()`
  测试缝、`DialogDomain::spawn(&handle)` 共享 runtime 装配、前台效果泵
  （`advance_clock` 可测）、同窗口 overlay 常驻节点。
- 仓库零音频设施（无 rodio/cpal/afplay 引用）——声音提醒已明确移出本版。
- `Docs/pending-decisions.md` 挂账的「提注意（书信面板自动展开）」以
  "notice-system 落地" 为接线前提——本模块即该前提的落地物。

约束：contract 词汇最小集（业务键/执行逻辑不进 crate，dialog D10 同款）；
spec 行为契约见 `specs/notice/spec.md`。

## Goals / Non-Goals

**Goals:**

- 与 dialog 分界清晰的瞬态提示条模块：并列、右下角、看完即走、发起即忘；
- 双通道容量/排队/上屏起算的时钟语义全部在 vm 内可测（无 GUI 依赖）；
- 跨模块脚手架开箱即用，反馈通路先通、行为后置（no-op 预留）。

**Non-Goals:**

- 声音提醒（本版不做；将来在 vm 的"上屏"事件挂副作用，不动结构）；
- 生产点接线（v1 无生产点，仅装配 + 脚手架；失败反馈/提注意等接线另行立项）；
- pending 簿记/回执对账/撤旧（notice 反馈是一次性事件，非应答）；
- `host::dialogs` 原生框、dialog 弹框语义——零改动。

## Decisions

**D1 独立 crate `crates/notice`，块划分 `contract + vm + client + view`，
不登记 ServiceRegistry。**
理由：生产点将来自多个模块（含 service crate），需要句柄注入；dialog 同款
纯内存域形态，装配零仪式。*备选：主 crate 内模块（`src/vm/notice.rs`）——
否决：跨模块方无法使用，未来接线要搬家；备选：只留 `vm + view` 不设
client——否决：跨模块反馈投递需要类型擦除端口，client 是使用方入口。*

**D2 脚手架取 O1：`NoticeClient::new(vm, me, wrap)` 类型擦除端口 +
`notify(spec)` 发起即忘；无 pending 簿记、无 `received` 对账、无 `cancel`。**
理由：notice 反馈（`Expired`/`Clicked`）是一次性事件通知，不存在 dialog
那种"答案必须配对在途操作、迟到回执必须丢"的对账问题；dialog 的
`pending: HashMap<K, DialogId>` 是其问题域产物，不是脚手架通用范式。
反馈经 `wrap: fn(NoticeFeedback) -> M` 直达发起方 mailbox（闭包=包一个
`tell`，投递失败即弃+日志，dialog 同款）。*备选：dialog 完全镜像
（`NoticeClient<K>` + 簿记 + `received`）——否决：多 ~80 行簿记与对账
测试，换不到任何语义收益。*

**D3 双通道队列：info/warning 一通道（同屏 4 槽）、error 一通道（同屏
2 槽），各自 FIFO 排队等待，互不争位。**
满位新条排队，队首出空位（超时或点击）即补位——**不丢任何通知**。
*备选：丢最旧/丢最新/按级别豁免——均否决：用户裁决"排队等待"，且提示条
排队成本低（队尾最多延迟一个时限）。备选：单通道共享 4+2 槽——否决：
error 会被 info/warning 挤出屏，失败不可见。*

**D4 超时时钟上屏才起算；默认 5s（info/warning）/ 10s（error），发起方可
按条覆盖（`NoticeSpec.timeout: Duration`）。**
排队期间不计时——dialog 弹框同款先例（"队列中等待期间 SHALL NOT 启动
超时时钟"），否则排队久的条目上屏即死。超时消亡与点击消亡走**同一出队
口**，仅反馈 kind 不同（`Expired` vs `Clicked`），队列推进不关心来源。

**D5 view 为常驻 overlay 节点，右下角提示条堆叠，挂在 dialog overlay 之后。**
`TerminalApp::render` 尾部 `.child(dialog_view)` 之后再挂 `notice_view`
——两者分层：dialog 居中、notice 右下，天然不遮挡（spec 有同屏并存
场景）。效果泵与 `dialog_wake` 同款：前台定时器 + `take_effects()`，
`advance_clock` 确定性驱动，无回调跨线程（服务/VM 侧零面板触碰）。

**D6 装配走 `Domains::bootstrap`：`NoticeDomain::spawn(&handle)` 共享
runtime handle，先于/后于 dialog 无依赖（两域互不引用）。**
不登记 `ServiceRegistry`、无 `on_crash`（dialog/detail-content 同口径）。

**D7 反馈 v1 = no-op：vm 产生 `NoticeFeedback` → 端口 `wrap` → 发起方
mailbox，发起方处理函数体留空（仅日志）。**
通路先通、行为后置：后续"点击→焦点导航"只改发起方处理函数，模块零改动。
*备选：v1 连端口都不投（消亡只留日志）——否决：脚手架"处理反馈"是
用户明确需求，空处理函数与缺通路是两回事。*

## Risks / Trade-offs

- [失败连发时队尾通知延迟上屏（最多一个时限）] → 提示条是低频瞬态反馈，
  实测延迟可接受；error 独立通道保证失败不被 info 挤掉。
- [v1 无生产点，模块"立而无用"] → 装配 + 测试即验证面；接线（失败反馈
  改道、提注意）另行立项，避免本 change 膨胀。
- [双通道语义若被误用（info 塞进 error 通道）] → 通道由级别唯一决定，
  发起方无从选择——契约上不存在"选通道"入口。
- [overlay 常驻节点与 dock/弹框的 z-order 依赖 render 挂载顺序] → 与
  dialog overlay 同一机制先例，挂载点相邻、意图明确。

## Migration Plan

进程内纯新增，无数据迁移、无 BREAKING。落地顺序：crate 骨架（contract）
→ vm（双通道队列 + 效果队列）→ client → view → 主 crate 装配 → 全量
回归。回滚 = revert（无生产点，回滚无行为影响）。

## Open Questions

（无——同屏槽位数、时长、位置、反馈种类均已由用户裁决并落入 spec。）
