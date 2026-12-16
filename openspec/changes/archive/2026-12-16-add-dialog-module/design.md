# Design

## Context

- 仓库已有六个 kameo 域，线程模型定型：自建 1-worker tokio 运行时（`src/vm/runtime.rs`，thread_name `service-layer`），有界信箱 + 裸 `handle.spawn`（无 supervision、crash 只上报不拉起），actor→GUI 一律 effect 队列 + `cx.spawn` 前台泵（asset wake 同款，无回调跨线程、测试可按拍驱动）。
- 现有弹框手段：原生 rfd（`host::dialogs`，`no-native-dialogs-in-tests` 门控；`MessageDialog` 无文本输入能力）与 `app.rs` 的 `dialog_op` 单槽（fatal/quit 路径专用，与 `IdleOp` 硬编码耦合）。
- 动机与范围见 proposal.md。首个使用方：AgentService 的**关闭会话确认框**（`DialogSpec::Confirm`，default = `false` —— 取消/超时都按"不关"兜底）。
  - 原计划的 Rename 弹框改作 Confirm（操作者拍板 C）：改会话名会打断既有书信的复合身份路由（`composite_id(root, name)` 在 spawn 时固化），身份稳定不在本 change 边界；`Input` 三型能力保留给 overlay 与后续使用方。

## Goals / Non-Goals

**Goals:**
- 跨边界弹框通路：发起一行、对账一行，业务键与执行逻辑零穿透。
- 排队串行、超时兜底、单赢家回执、同键覆盖撤旧。
- GUI overlay 呈现走既有泵纪律，测试全链路可断言、零原生窗口。

**Non-Goals:**
- 不做独立窗口/置顶窗口（overlay 先行，有需求再议）。
- 不迁移既有 `host::dialogs` fatal/exit 路径与 `dialog_op` 单槽语义。
- 不做弹框历史/审计、多选/富表单等复杂框型（先 Confirm/Input/Notice 三型）。
- 不区分"超时兜底"与"人工选择默认值"（回执只带值）。

## Decisions

### D1 回执形态：tell 回发起方 mailbox（形态 1）
回执由 DialogVM `tell` 发起方的消息（`wrap: fn(Feedback) -> M` 构造），作为普通消息进入发起方 mailbox，发起方在自己的消息臂里 `received` 对账 + 执行。
- 备选 A（弃）：发起方 `runtime.spawn` 等 oneshot 再 tell 自己——"待答"状态藏进游离任务栈，覆盖/取消语义无处安放，任务寿命管理成新负担。
- 备选 B（弃）：共享槽拉式回执（asset `take_effects` 同款）——全拉式最同构，但偏离已拍板的形态 1，且回执有"不可丢、一次性"属性，轮询取件语义不合。
- 理由：待答簿记（Key→DialogId）本就是发起方业务状态，形态 1 让它落在它本来在的地方。

### D2 使用方脚手架：P1 无泵纯封装（已拍板）
`DialogClient<K>` 只有 `show / received / cancel` 三个调用面，无定时器无 outbox。
- 备选（弃）：P2 出侧泵（show 入队、tick flush）——批次化与确定性节拍有吸引力，但发起方 actor 的 mailbox 本身就是天然的"到达点"，多一跳一拍延迟换不到实质收益；失败臂（try_send 失败落日志）一行足够。
- 回执口类型擦除：`Arc<dyn Fn(Feedback) + Send + Sync>`，由 `new(vm, me, wrap)` 一次性构造——闭包只是"包一个 tell"，由发起方提供构造器，Dialog 模块对 Feedback 的全部动作是调用该口，业务类型不进本 crate。

### D3 超时机制：sleep 自投消息 + pending 查表裁决
开框时 `spawn(sleep(timeout) → self.tell(Timeout{id}))`；人答（GUI tell）与超时都成普通消息，先到者赢：查 pending 命中 → 赢家（落 Close 效果 + 回执 + 移除 pending），后到者查表落空 → 静默丢弃。
- 备选（弃）：`tokio::select!{ rx, sleep }`——需要在 actor 内持有跨消息的 select 状态，破坏"消息处理原子"的简单性；自投消息下 actor 串行天然单赢家，无共享竞态、可测性好（测试直接投超时消息）。

### D4 超时钟在开框时起，不在发起时起
排队等待不计时（spec req: 排队期间不计时），否则用户会收到一个从未见过的框的默认反馈。

### D5 呈现形态：同窗口 overlay（已拍板）
- 备选 A（弃）：独立 `gpui_kit::open_window`——launcher 有先例，但窗口焦点/层级/关窗联动是额外负担，且测试观测要走窗口句柄。
- 备选 B（弃）：继续 rfd 原生——`MessageDialog` 无文本输入，带输入的框做不出来；且原生框在测试里是 no-op，观测面要旁路。
- overlay 走 effect 队列 + `dialog_wake` 泵（app.rs 第 7 个前台泵），in-app 可直接断言。原生 `host::dialogs` 原样保留（fatal/exit 低频框）。

### D6 取消/X = 默认值经同一回执
与"不区分"原则自洽：发起方只见 `Answer`（= default 值），无"被取消"分支。需要反馈的框只给明确的确认/取消按钮（结构上保证必须给答案）；通知框只有 dismiss。

### D7 排队串行（已拍板）
DialogVM 单队列、队首才开框；同时至多一框，与既有 `dialog_op` 单槽纪律一致。超时钟只在队首 arm，队列不会被卡死。

### D8 DialogId 进程级唯一
`dialog-service` 内 `static NEXT: AtomicU64`，多发起方 client 共享计数，避免各自计数撞 id（对账错配）。

### D9 DialogVM 装配同域范本
`mailbox::bounded` + `PreparedActor` + 裸 `handle.spawn`，crash → log + `on_crash` 只上报不拉起；`Domains` 装配点在 `src/vm/mod.rs`（第 7 个 spawn_service）。

### D10 跨 crate 边界词汇最小集
`contract.rs` 仅：`DialogSpec(Confirm|Input|Notice)`、`Answer(Confirm|Input)`、`Feedback{id, answer}`、`DialogId`、`Show/Cancel`、`Effect(Open|Close)`。`DlgKey` 与执行逻辑永不出发起方 crate。

## Risks / Trade-offs

- [1-worker 运行时被 DialogVM 阻塞] → DialogVM 内不得同步等待：超时用 spawn 自投，回执用 try_send 即弃；禁止 `block_on`。
- [overlay 与既有原生框/`dialog_op` 并存期的焦点层级] → overlay 单槽渲染（当前框单例），fatal 路径仍走原生且不入队列；两套不互相感知，先接受。
- [回执投递失败（发起方停/信箱满）] → 按 spec 丢弃 + 日志，不重试；发起方自身陈旧臂由 `WeakActorRef::upgrade` 兜。
- [泵拍延迟一拍才画框] → 人交互秒级，50–100ms 无感；测试用 `advance_clock` 按拍驱动。
- [同键覆盖撤旧的迟到回执] → pending 查表对账天然丢弃；风险仅在"新旧框 id复用"，由 D8 全局计数消除。

## Migration Plan

纯增量：新 crate + 新视图目录 + `Domains` 追加一个装配点，不改既有六域与 `host::dialogs`。回滚 = 摘除第 7 域装配与 agent-service 使用臂即可，无数据迁移。

## Open Questions

- Notice 通知框是否需要"自动 N 秒关闭"（当前：纯手动 dismiss）——首个使用方出现前不定，不改 spec（通知无超时是当前口径）。
- overlay 的视觉规格（样式/位置/动画）——交给 view 层实现时按 theming 现有约定走，不入本 change。
