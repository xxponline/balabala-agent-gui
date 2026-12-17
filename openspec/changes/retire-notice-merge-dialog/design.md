# Design

## Context

notice 红条管道的现状（动机见 proposal.md - Why）：

- 入队侧三套手工队列并存：`NoticeVM.queue`（`(action_id, 文案)` 二元组入站
  传送带）、`AnswerNotices`（`Arc<Mutex<Vec>>`，为「Entity 只能主线程改」而生）、
  app.rs 各泵直写显示位 `vm.notice`；
- 消费侧唯一出口 `app.rs` 泵拍 `take_notices().pop()`：路由键 `action_id` 判
  表单行内错误（design D7「路由按 action_id 不按文案」），文案落红条显示位
  （`SidebarSnapshot.notice`，清于 `on_open_landed`），并 `log::info!("[notice]")`
  镜像（冒烟可复制）；
- dialog 模块已有 `DialogSpec::Notice { level, title, message }`（无回执、
  现不起超时钟）、`DialogDomain::tell`（kameo 句柄，任意线程可投）、
  串行队列 + 共享效果队列 + `pending_effects()` 测试缝。

约束：contract D10「业务键（`DlgKey` 等）与执行逻辑永不进 dialog crate」；
`openspec/specs/dialog/spec.md` 中「通知框无回执」「通知框携带消息级别」两条
需求的「无超时时钟」措辞随本 change 修订（见 specs delta）。

## Goals / Non-Goals

**Goals:**

- 「对用户发声」单归属：失败反馈全部经 dialog 通知框，notice 机制零残留；
- 后台线程生产点直投（`tell` 线程安全），手工队列全灭；
- 失败一条不丢（串行队列替代 `pop()` 取最新）；
- D7 路由键语义完整保留，且业务键不进 dialog 词汇表。

**Non-Goals:**

- `host::dialogs`（fatal/exit 原生低频框）不迁移、不改动；
- console surface 的断开态通知（组件 `is_closed` 渲染）不在此列；
- 弹框视觉设计（overlay 样式、级别配色）不改；
- 测试缝工厂化（`missive_ref` 口径统一）另行处理，不并入本 change。

## Decisions

**D1 生产点改道走转发 helper，`VmEffect::Notice` 发出端不动。**
sessions 等域的效果仍以 `VmEffect::Notice(action, text)` 落效果队列；在
`Domains::dispatch` 的现有消费点改调转发 helper
`notify_dialog(dialog, action, text)`（内部：路由判归属 → `log::info!` 镜像 →
`dialog.tell(Show { spec: DialogSpec::Notice{…}, timeout: NOTICE_TIMEOUT, … })`）。
*备选：agent-service 直依赖 dialog 直发 Show —— 否决：新增 crate 边、效果队列
测试面全动。备选：保留 take_notices 旁路只改显示 —— 否决：notice 退役不留半截。*

**D2 D7 路由迁位到失败消费点，业务键不进 dialog。**
`action_id` 判归属（表单在途 + `action == SOL_ACTION_CREATE` →
`workspace.form_fail(text)`，方法已存在）从 app 泵拍迁到转发 helper 的调用方
——那里天然持有 action_id。`DialogSpec::Notice` **不加**路由键字段。
*备选：DialogSpec 加 action 路由字段 —— 否决：破 contract D10。*

**D3 `AnswerNotices` 删除，`HostAnswerPort` 改持 `DialogDomain`。**
kameo 句柄 `Clone` + `tell` 线程安全，后台 port 线程直投；`Arc<Mutex<Vec>>`
传送带与泵拍回灌整段删除。

**D4 通知框超时 = 出队推进，不走回执通路。**
`DialogVM` 现有「开框才起超时钟」扩展到通知框；超时触发关框出队（`Effect::Close`），
**不**铸回执（通知本无回执口）；队列推进条件由「产生回执」扩为「产生回执
或通知出队」——与 delta 措辞一致。contract 层零类型变化：`Show.timeout` 字段
对通知框由「忽略」转「生效」，`needs_feedback()` 不变。

**D5 失败框默认超时时长 = 8 秒。**
dialog crate 提供 `pub const NOTICE_TIMEOUT: Duration = 8s`，生产点统一引用、
个别可传参覆盖。发起点无人认领回执，过长 = 遮挡，过短 = 看不清文案；8s 取
可读完两行文案的下限余量。可调，不影响 spec（时限是「发起时指定」）。

**D6 退役顺序：先立后破。**
① dialog 超时语义落地（实现 + 对应 delta 行为）→ ② 转发 helper + 生产点改道
（此时红条与弹框双轨短暂并存）→ ③ 退役 notice 全家（`vm/notice.rs`、
`view/shell/notices.rs`、`AnswerNotices`、`take_notices/with_notice_mut`、
红条渲染、`SidebarSnapshot.notice`）→ ④ 测试迁移。每步编译绿灯推进，单 change
内完成。

## Risks / Trade-offs

- [失败连发时串行弹框逐个遮挡（即使 8s 自动关）] → 产品已裁决接受（决定 A）；
  自动超时（决定 b）保证不堆积待关；同拍多条至少全部可见（不丢失败）。
- [弹框 8s 自动关后用户没看清] → 失败同时 `log::info!` 镜像留档（冒烟可复制），
  且 dialog spec 本要求文案点名操作，可复现。
- [「弹框排队串行…直至队首产生回执」既有措辞与通知框无回执的张力] → delta
  已明文「出队后立即呈现下一个」，出队（关闭/超时）即推进条件；实现按此口径。
- [双轨期（D6 ②）同一失败可能红条+弹框各出一次] → 双轨窗口只存在于单个
  change 的中间提交，不落主干。
- [测试的超时推进依赖虚拟时钟] → overlay 测试已有 `advance_clock` +
  `run_until_parked` 泵拍样板（`drive()`），复用即可。

## Migration Plan

进程内纯重构，无数据迁移；单 change 一次落地，回滚 = revert。落地顺序见 D6，
实现期任务拆分见 tasks.md。

## Open Questions

（无——默认超时时长 8s 已定为可调常量，不阻塞任何下游决定。）
