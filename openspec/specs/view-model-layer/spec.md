# view-model-layer Specification

## Purpose
定义 GUI 内服务总线与视图层之间的中间层:唯一挂总线资格、View 与
view-model 的关联合同、界面侧把模型状态落成现实的**对齐 (alignment)** 机制
(取代早期的"副作用工单队列"设想)、终端数据面的显式豁免边界,以及
"区 (shell) / 模型世界 (VM) / 产房门 (Launcher)" 三分的归属。

> 2026-12-02 修订说明:本能力的原两条需求
> "View-model influence on the interface flows only through effects" 与
> "Effects are one-shot and tolerant of a moved-on view world" 经探索
> 证伪其必要性(见 design.md D5-D8、D20-D22),重写为
> "View-models hold no interface handles; the interface aligns to model
> state" 与 "Alignment is idempotent, convergent and memoryless",
> 并新增 "Alignment distinguishes convergence from edge-following"。

## Requirements

### Requirement: Bus access is exclusive to the view-model layer

服务总线的消息收发资格 SHALL 只属于 view-model 层。View 层(shell 区内的一切
实体与面板)SHALL NOT 直接向总线提交 envelope,SHALL NOT 持有总线句柄,
SHALL NOT 经由外壳实体跳板触达总线。**裸取 transport 成员
(`manager.tell` / `manager.pending_count` / `listener.address()`)与调用
`submit_*` 同罪**——收敛面必须包含它们,否则"依赖清零"名存实亡。
视图发起的一切服务交互 SHALL 以命令形式经由 view-model 转达。

#### Scenario: A panel triggers a service operation only through its view-model

- **WHEN** the user activates any panel affordance that requires service
  work (set roots, run search, bind workspace, submit config, pick folder
  for a form field)
- **THEN** the request travels as a command into the panel's view-model,
  which submits it to the bus, and no view-layer code addresses the bus
  directly

#### Scenario: Every host seam is accounted for

- **WHEN** the change is complete
- **THEN** all six service-side host adapters (asset, missive, missives
  debug, lua, cpp, clangd) reach the bus only through view-model command
  methods, and no adapter holds a transport handle

#### Scenario: Closing stale sessions goes through a command, not a route

- **WHEN** the workspace changes and previously live sessions must be
  closed
- **THEN** the close list is decided by the session view-model and
  submitted there; no shell-side code builds an `Envelope` or names a
  `Route`

#### Scenario: Bus submission survives the view that asked for it

- **WHEN** a tab is closed while its view-model has an operation in flight
  on the bus
- **THEN** the reply is still paired and consumed by the view-model, and
  no orphaned or leaked submission remains in the view layer

### Requirement: Views reach data and actions only through their injected view-models

每个 View SHALL 在构造期获注其域的 view-model 句柄,且 SHALL NOT 在运行期
从外壳或全局抓取其它状态源。View 对域状态 SHALL 只读;一切意图 SHALL 以
view-model 暴露的命令方法进入。视图渲染所需的事实(镜像、错误条、徽标)
SHALL 来自 view-model 状态,而非总线或宿主跳板。

#### Scenario: No view-side bus façade access

- **WHEN** a view needs the session projection, a tree mirror, or an index
  snapshot for rendering
- **THEN** it reads the value from its injected view-model and holds no
  reference to the bus transport or the application shell

#### Scenario: Debug introspection also goes through a view-model

- **WHEN** a debug panel surfaces bus counters (in-flight requests,
  listener backlog, per-instance service states)
- **THEN** it reads them from a view-model snapshot refreshed by the pump,
  holding no handle to the transport or the listener

#### Scenario: Reaching across domains is impossible by construction

- **WHEN** a panel of one domain would need another domain's state
- **THEN** no handle path exists from that panel to the other view-model;
  such data must arrive via the panel's own view-model or a shell-level
  composition

### Requirement: View-model state lives in gpui-free machines bridged by entity shells

域 view-model SHALL 是不含任何 gpui 类型的纯状态机,可不开窗口驱动与断言。
每个域 SHALL 有一个薄 gpui 实体壳承载其状态并负责 notify;壳的宿主 SHALL
在 shell 区内,但**窗口根实体不得持有任何被对齐逻辑读写的域状态**——对齐
回调运行在窗口根的租约之内,根上的字段在该时刻不可达。

#### Scenario: Domain logic is testable without a window

- **WHEN** a test needs to exercise correlation pairing, watch handshake,
  or stale-receipt rejection
- **THEN** it drives the pure view-model directly (feed envelopes, advance
  ticks) with no window, no dock and no gpui context

#### Scenario: Aligned state is reachable from the alignment callback

- **WHEN** an alignment routine needs the live panel/component table to
  diff against model state
- **THEN** that table is owned by the surface entity performing the
  alignment, not by the window root view

### Requirement: Domain view-models notify their own observers only

每个域的 view-model SHALL 是独立的被观察实体:该域状态翻转 SHALL 唤醒
本域全部订阅者,且 SHALL NOT 唤醒其它域的订阅链。**同一实体在一次更新内的
重复 notify SHALL 由框架合并为一次唤醒**(gpui 的 effect 队列按发出者去重),
因此"一拍一域只 notify 一次"是实现事实而非需人守的纪律;进一步拆细实体
SHALL NOT 被用于减少 notify 次数——拆分的唯一正当判据是**读者集合不相交**。

#### Scenario: An unrelated domain flip does not wake a domain

- **WHEN** the pump lands an index snapshot for one domain while another
  domain's state is unchanged
- **THEN** only the first domain's observers re-render, and the second
  domain's render path is not invoked

#### Scenario: All panels of a domain see one truth

- **WHEN** two open panels consume the same domain's view-model and the
  model's mirror updates
- **THEN** both panels reflect the new state on the next frame without
  inter-panel messaging

#### Scenario: Burst replies are coalesced

- **WHEN** a single pump tick delivers many index snapshots to one domain
- **THEN** that domain's observers run once for the tick, not once per
  envelope, and no additional entity split is required to achieve it

#### Scenario: Entity boundaries follow business domains, not observer sets

- **WHEN** a domain is proposed for splitting into two view-model entities
- **THEN** the proposal names a business invariant group that does not
  evolve together with the rest (primary), or an IO dependency that must
  stay outside the model (mandatory); a difference in reader sets alone is
  not sufficient, because notifications are already coalesced per entity
  per update

#### Scenario: Reporting the outcome of an operation stays with its domain

- **WHEN** a debug-console invocation targets a service whose projection is
  also consumed by a user-facing panel
- **THEN** its in-flight correlation and last result remain in that
  domain's single view-model, even though two different views read
  disjoint parts of it

### Requirement: View-models hold no interface handles and the interface aligns to model state

view-model SHALL NOT 持有任何窗口、dock、面板、焦点或实体句柄,SHALL NOT
向界面侧投递"一次性动作工单"。界面侧 SHALL 通过**对齐**把模型状态落成现实:
读模型状态、读现场事实、算出差集、应用差集。差集 SHALL 由纯函数计算
(可在无 gpui 环境断言),应用 SHALL 只是一条不含量入判决的执行循环。
模型状态变更 SHALL 在同一次界面更新的收尾相位内被对齐,不得迟于下一帧。

#### Scenario: A decision lands in the same tick

- **WHEN** a bus reply changes tab membership or a session's attach state
- **THEN** the layout and the component table reflect it before the next
  frame is drawn, with no intermediate frame showing decided-but-unapplied
  state

#### Scenario: Order is not a contract

- **WHEN** a tab is opened and focused as a consequence of one reply
- **THEN** both effects are observed in the correct order because the
  alignment routine applies structural diffs before handing focus, and no
  first-in-first-out work queue is involved

#### Scenario: The dock is readable, so no shadow table is needed

- **WHEN** alignment needs to know which panels are actually present in a
  slot, in what order, and which one is active
- **THEN** it queries the layout tree for that slot, and the shell keeps no
  parallel bookkeeping of its own

### Requirement: Alignment is idempotent, convergent and memoryless

对齐 SHALL 只依据"模型状态"与"现场事实"的当前值,SHALL NOT 携带跨轮记忆
(不得记住"上次我发到哪儿")。对同一状态重复对齐 SHALL 结果不变;现场已与
模型一致时差集 SHALL 为空且 SHALL NOT 产生任何界面调用。界面侧自发变更
(用户点签、点关闭、拖拽换位、缩放)经现场通知回流至模型,回流边 SHALL 幂等
——模型侧对不存在的条目的移除请求 SHALL 静默无事。

#### Scenario: Aligning twice does nothing the second time

- **WHEN** alignment runs again with no intervening model or layout change
- **THEN** the diff is empty, no dock call is made, and no notification
  loop is generated

#### Scenario: A layout echo does not loop

- **WHEN** the layout-change notification triggered by our own alignment
  arrives back at the aligning surface
- **THEN** the recomputed diff is empty and the cycle stops within the same
  turn

#### Scenario: A report that arrives twice is applied once

- **WHEN** the same failing open result is reported again while the failure
  is already recorded
- **THEN** no second error dialog is surfaced

### Requirement: Alignment distinguishes convergence from edge-following

界面事实 SHALL 按两型之一维护:**收敛型**——现场应当持续等于模型(签的成员
与存在、终端组件挂载、sink 起停、主题应用),差集非空即纠正;**跟随型**——
仅在模型值发生翻转的那一刻做一次动作(本槽 active 翻转移交键盘焦点、工作区
打开失败由无到有弹出并退出),SHALL NOT 每轮重复施加。键盘/IME 焦点 SHALL
NOT 被任何界面侧实体持有或声称拥有:用户在非签控件(树、表单输入框、debug
命令行)上的焦点 SHALL NOT 被后续对齐夺回。

#### Scenario: Focus follows a change of the active tab, not a difference

- **WHEN** the active tab of a slot changes
- **THEN** keyboard focus is handed to that tab's panel exactly once, and a
  later alignment pass with an unchanged active tab does not move focus
  again

#### Scenario: Typing in a form survives unrelated alignment

- **WHEN** the caret is in a form input while a bus reply causes an
  unrelated tab or badge to align
- **THEN** the input keeps keyboard focus and the caret is not stolen

#### Scenario: Membership converges without being told

- **WHEN** the session projection drops a row that had a mounted component
- **THEN** the component and its sink are released by the next alignment
  pass without any explicit removal command being queued

### Requirement: Terminal frame delivery is exempt from the view-model layer

终端帧数据面 SHALL 显式豁免于本能力,且 SHALL 是**唯一**的面板级豁免:会话
挂载后,帧流由服务侧直通终端组件,不经 view-model 状态、不逐帧产生界面动作。
豁免仅限帧数据;会话的创建、挂载判决、切换与关闭的控制面 SHALL 全部经
view-model。

#### Scenario: Frames stream while the view-model stays out of the path

- **WHEN** a mounted session emits continuous output frames
- **THEN** the terminal component renders them without per-frame
  view-model state writes

#### Scenario: Control still routes through the view-model

- **WHEN** a session is created, selected, or closed
- **THEN** the operation and its receipt are handled by the session
  view-model, and the mount/unmount emerges from alignment

#### Scenario: The exemption does not spread

- **WHEN** a panel asks for its own direct channel for a reason other than
  continuous high-rate frame delivery
- **THEN** the request is refused: it reads injected view-model state or a
  command entry only

### Requirement: View-models perform no IO and external facts enter as parameters

view-model SHALL NOT 读写文件系统、 SHALL NOT 起进程、SHALL NOT 弹对话框,
SHALL NOT 承担重计算或领域规则(那是 Service 的职责)。VM 的职责限定为四件:
与服务沟通、整合数据供 View 读取、管理 View 的状态、提供 View 对外操作的
接口。磁盘 / 进程 / 对话框 / 路径规范化等能力 SHALL 属于第四个区
(宿主能力):主 crate 内的纯函数或窄能力,无 gpui 依赖,无头可测。
VM SHALL NOT 主动调用宿主能力——宿主结果 SHALL 由 shell 侧取得后作为
**命令参数**进入 VM。

#### Scenario: Reading a preference file is not the model's job

- **WHEN** the theme preference must be loaded at startup or saved on change
- **THEN** the shell performs the file access and hands the value (or the
  failure) to the theme view-model as a parameter, and the view-model holds
  only the mode and the verdict

#### Scenario: Path canonicalization is supplied, not performed

- **WHEN** a delete-gating decision needs comparable worktree paths
- **THEN** the caller passes already-normalized paths into the view-model,
  and the decision itself is a pure comparison

#### Scenario: The prohibition is mechanically checkable

- **WHEN** the change is complete
- **THEN** the view-model crate contains no filesystem, dialog, or process
  invocation reachable from grep, and no disk access happens inside a pump
  tick

### Requirement: The main window world, the model world, the host capability and the launcher door are four zones

应用内的代码 SHALL 按**能否持有 gpui 句柄**归区,而非按线程:view-model 与
界面区同线程同节拍,分界不在线程。界面区 (shell) SHALL 包含主工作台窗口的
窗口根视图、槽位 surface、面板视图、菜单、终端组件、以及"帧数据面豁免"的
两张现场表;SHALL NOT 包含总线 transport 与域判决。宿主能力区 SHALL 只
暴露可无头验证的 IO 出口,并被 shell 侧调用。Launcher SHALL NOT 属于界面区,
也 SHALL NOT 属于模型区——它先于界面区与总线存在、交棒即亡,其磁盘行为
SHALL 抽为纯函数,其交互胶水 SHALL 自持,不享有任何豁免通道。

#### Scenario: Being on the main thread does not make code view-layer

- **WHEN** code runs inside the pump tick on the main thread
- **THEN** it is still model-side if it touches no gpui handle, and bus
  access rules apply to it

#### Scenario: The launcher needs no view-model

- **WHEN** the launcher picks a folder, writes history, or marks a legacy
  workspace
- **THEN** those effects come from a pure function module addressable in
  headless tests, and no launcher view-model is created

### Requirement: View-model lifetime is independent of the GUI lifecycle

域 view-model SHALL 随应用会话存续,SHALL NOT 随面板或签的开关而创建销
毁。签的关闭 SHALL NOT 中断该域在途操作,也 SHALL NOT 丢弃该域已持有的
镜像;域状态的清理 SHALL 只由总线事实(实例状态翻转、投影脱落)驱动,
而非随 View 的生死漂移。

#### Scenario: Closing and reopening a tab resumes from model state

- **WHEN** the user closes a data-backed tab while its domain mirror holds
  state, then reopens the same object
- **THEN** the reopened view renders from the surviving view-model state
  without re-requesting facts the domain already holds

#### Scenario: An in-flight operation outlives its originating view

- **WHEN** a view-model's submitted operation is still awaiting its reply
  while every panel of that domain is closed
- **THEN** the reply is paired and applied to the mirror, and no bus
  submission is lost when a view is dropped
