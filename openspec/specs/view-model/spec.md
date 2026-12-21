# view-model Specification

## Purpose

定义 GUI 内服务总线与视图之间的纪律中间面:唯一挂总线资格、View 与
view-model 的关联合同、模型状态落成现实的**对齐 (alignment)** 机制、
view-model 之间的交往纪律,以及"界面区 / 模型世界 / 宿主能力 /
launcher 门"四区的归属。

> 更名自 `view-model-layer`:VM 结构将随 actor 迁移消亡(VM 直挂总线),
> 纪律归于**角色**而非代码层,能力名不再指涉会消失的结构。本能力的
> 两条需求同时措辞修正("层"→"角色"、单写者双形态),新增一条
> VM 间交往纪律;其余需求行为逐字平移。

## Requirements

### Requirement: Service access is exclusive to the view-model role

服务面的收发资格 SHALL 只属于 view-model 角色。View 层（shell 区内的一切
实体与面板）SHALL NOT 持有服务 actor 句柄，SHALL NOT 直接向服务提交命令，
SHALL NOT 经由外壳实体跳板触达服务。**裸取服务句柄（`ActorRef` 成员、
直发 typed 命令）与绕过 view-model 同罪** —— 收敛面必须包含它们，否则
"角色边界"名存实亡。视图发起的一切服务交互 SHALL 以命令形式经由
view-model 转达。一个 view-model SHALL 可与多个服务交往（跨域双关联），
资格按角色判定，不按代码归属判定。

#### Scenario: A panel triggers a service operation only through its view-model

- **WHEN** the user activates any panel affordance that requires service
  work (set roots, run search, bind workspace, submit config, pick folder
  for a form field)
- **THEN** the request travels as a command into the panel's view-model,
  which issues it to the service, and no view-layer code addresses a service
  actor directly

#### Scenario: Every host seam is accounted for

- **WHEN** the change is complete
- **THEN** every panel receives only injected ports — its domain
  view-model ports, the host UI port, and the tabs port — the former
  panel-side host seams are retired, and no view-layer code holds a service
  actor handle

#### Scenario: Closing stale sessions goes through a command, not a direct address

- **WHEN** the workspace changes and previously live sessions must be
  closed
- **THEN** the close list is decided by the session view-model and issued
  there; no shell-side code addresses the session service directly or names
  a transport route

#### Scenario: In-flight service work survives the view that asked for it

- **WHEN** a tab is closed while its view-model has an operation in flight
  against a service
- **THEN** the reply is still paired and consumed by the view-model, and
  no orphaned or leaked in-flight work remains in the view layer

### Requirement: Views reach data and actions only through their injected view-models

每个 View SHALL 在构造期获注其域的 view-model 句柄，且 SHALL NOT 在运行期
从外壳或全局抓取其它状态源。View 对域状态 SHALL 只读；一切意图 SHALL 以
view-model 暴露的命令方法进入。视图渲染所需的事实（镜像、错误条、徽标）
SHALL 来自 view-model 状态，而非服务句柄或宿主跳板。除域 view-model 端口
外，视图 SHALL 只可获注两个非服务宿主端口：宿主界面端口（读槽位可见性、
交付焦点、关闭坞）与签账本端口（开签/关签命令）；二者 SHALL NOT 暴露服务
句柄或允许直接触达服务。子系统视图 SHALL NOT 持有应用外壳实体句柄。

#### Scenario: No view-side bus façade access

- **WHEN** a view needs the session projection, a tree mirror, or an index
  snapshot for rendering
- **THEN** it reads the value from its injected view-model and holds no
  reference to a service actor handle or the application shell

#### Scenario: Debug introspection also goes through a view-model

- **WHEN** a debug panel surfaces service counters (per-instance service
  states, typed-path failure counts)
- **THEN** it reads them from a view-model snapshot refreshed by its
  domain's publication path (actor wake or registry sampling), holding no
  service actor handle, mailbox, or listener

#### Scenario: Reaching across domains is impossible by construction

- **WHEN** a panel of one domain would need another domain's state
- **THEN** no handle path exists from that panel to the other view-model;
  such data must arrive via the panel's own view-model or a shell-level
  composition

#### Scenario: Window and tab actions use the two injected host ports only

- **WHEN** a panel asks whether its slot is visible, hands focus back to the
  active center panel, closes a dock, or opens a tab for an object
- **THEN** it calls the injected host UI port or tabs port, and holds no
  shell entity handle and no service actor handle

### Requirement: View-model state lives in a gpui-free single writer

域 view-model SHALL 是不含任何 gpui 类型的状态机,可不开窗口驱动与断言。
每个域 SHALL 由一个**单写者**承载其状态:服务域(与服务成对迁移的域)
SHALL 由域 actor 承载(信箱顺序处理、状态独占、无跨线程可变共享);
GUI 纯态域(无服务对面的界面偏好/布局域)SHALL 由主线程单写者实体承载。
写操作 SHALL 只发生在该单写者自身的逻辑执行流上,其它执行流 SHALL NOT
直接修改域状态;跨线程交往遵循"Cross-thread contact is snapshots,
commands and effect messages"。窗口根实体 SHALL NOT 持有任何被对齐逻辑
读写的域状态——对齐回调运行在窗口根的租约之内,根上的字段在该时刻
不可达。域 actor 的崩溃 SHALL 只上报恢复权威,SHALL NOT 自行重启。

#### Scenario: Domain logic is testable without a window

- **WHEN** a test needs to exercise reply pairing, subscription handshake,
  or stale-result rejection
- **THEN** it drives the domain single-writer (or its pure core) directly —
  feed messages, advance the clock — with no window, no dock and no gpui
  context

#### Scenario: Writes are single-threaded by construction

- **WHEN** a command from the interface and a push from a service arrive
  close together
- **THEN** both are processed sequentially on the domain's single-writer
  flow in mailbox order, and no lock guards the domain's mutable state

#### Scenario: Aligned state is reachable from the alignment callback

- **WHEN** an alignment routine needs the live panel/component table to
  diff against model state
- **THEN** that table is owned by the surface entity performing the
  alignment, not by the window root view

### Requirement: Cross-thread contact is snapshots, commands and effect messages

域状态与其它执行流之间的交往 SHALL 限于三种形态:**版本化快照**——只读、
不可变、发布端原子换版本,读者无锁,渲染路径 SHALL NOT 阻塞于域计算;
**命令**——一切非只读意图 SHALL 以消息形式进入域 actor 的信箱,由其逻辑
执行流处理;**效果消息**——域侧需要界面执行的动作 SHALL 以消息发给界面
执行流在主线程应用,域 actor SHALL NOT 持有窗口、dock、面板、焦点或实体
句柄。界面 SHALL NOT 经回调被域侧驱动:唤醒 SHALL 以共享通道表达,由界面
侧前台任务自查快照版本后决定重绘。

#### Scenario: Rendering never blocks on domain work

- **WHEN** the interface renders while a domain actor is computing a large
  projection
- **THEN** the render reads the last published snapshot without waiting for
  the domain's computation to finish

#### Scenario: A non-read-only intent is a command

- **WHEN** the user activates a refresh affordance in a panel
- **THEN** the intent enters the domain actor as a command message and is
  processed on its own execution flow; the panel holds no messaging handle
  and performs no write

#### Scenario: The domain asks the interface to act without holding it

- **WHEN** a domain operation needs a dialog, a theme application, or a
  layout effect
- **THEN** it emits an effect message that the interface executes on the
  main thread, and the domain actor holds no interface handle to call

#### Scenario: No callback crosses into the interface

- **WHEN** a domain state changes while the interface is idle
- **THEN** the interface learns of it only through its own foreground
  watcher observing a new snapshot version; no domain code executes on a
  middleware or domain callback

### Requirement: Domain view-models notify their own observers only

每个域的 view-model SHALL 只唤醒本域的观察者:该域状态发布 SHALL 触发本域
watcher,SHALL NOT 唤醒其它域的订阅链。发布以**版本化快照**为单位(单调
递增版本号、快照不可变);唤醒只表达"有新版",一个唤醒间隔内到达的多个版本
SHALL 合并为一次重绘。观察者 SHALL 以版本比对判新旧(渲染时把所绘快照的
版本记为已绘版本),SHALL NOT 使用清位式标志——清位 SHALL NOT 出现在版本
传递路径上。进一步拆细域 SHALL NOT 被用于减少唤醒次数——拆分的唯一正当
判据是**读者集合不相交**。

#### Scenario: An unrelated domain flip does not wake a domain

- **WHEN** an index snapshot lands for one domain while another domain's
  state is unchanged
- **THEN** only the first domain's watcher re-renders, and the second
  domain's render path is not invoked

#### Scenario: All panels of a domain see one truth

- **WHEN** two open panels consume the same domain's snapshot and the
  domain publishes a new version
- **THEN** both panels reflect the new state on the next frame without
  inter-panel messaging

#### Scenario: Burst replies are coalesced

- **WHEN** one wake interval delivers many snapshot versions to one domain
- **THEN** that domain's views re-render once for the interval, not once
  per version, and no additional domain split is required to achieve it

#### Scenario: A version that lands between wake and paint is not lost

- **WHEN** a new snapshot version is published after the watcher decided to
  repaint but before the frame is drawn
- **THEN** the frame paints the newer snapshot and records its version; no
  update is dropped and no second wakeup is required

#### Scenario: Entity boundaries follow business domains, not observer sets

- **WHEN** a domain is proposed for splitting into two view-model actors
- **THEN** the proposal names a business invariant group that does not
  evolve together with the rest (primary), or an IO dependency that must
  stay outside the model (mandatory); a difference in reader sets alone is
  not sufficient, because wakeups are already coalesced per domain per
  interval

#### Scenario: Reporting the outcome of an operation stays with its domain

- **WHEN** a debug-console invocation targets a service whose projection is
  also consumed by a user-facing panel
- **THEN** its in-flight correlation and last result remain in that
  domain's single view-model, even though two different views read
  disjoint parts of it


### Requirement: View-models contact each other only through lightweight notifications

view-model 之间 SHALL NOT 互相拉取或搬运数据,SHALL NOT 形成请求-应答
长链;VM 间接触 SHALL 限于**轻量的通知性调用**(状态翻转提示、效果转达
等单向告知),不要求也不等待对方回执。需要跨域数据的 view-model SHALL
自行向该数据的来源(对应服务的订阅或投影)取得,SHALL NOT 经第三方
view-model 转手。

#### Scenario: Session rows aggregate by independent subscription

- **WHEN** the workspace tree needs session rows while the session domain
  holds the session projection
- **THEN** each view-model subscribes to the session projection itself,
  and neither pulls a copy through the other

#### Scenario: Notification is one-way and shallow

- **WHEN** one view-model must tell another that something happened
- **THEN** the contact is a single notification with no reply awaited and
  no intermediate hop

#### Scenario: No chained request-reply between view-models

- **WHEN** a view-model is tempted to ask a sibling view-model to fetch
  data on its behalf
- **THEN** the request is refused by construction: the needy view-model
  opens its own subscription to the source instead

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


### Requirement: Terminal frame delivery is exempt from the view-model role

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
  invocation reachable from grep, and no disk access happens inside any
  domain actor's message handling


### Requirement: The main window world, the model world, the host capability and the launcher door are four zones

应用内的代码 SHALL 按**执行流归属 + 可持有句柄**归区:域模型区 = 各域
单写者的逻辑执行流(状态与写操作的唯一居所),SHALL NOT 触碰 gpui 句柄;
界面区(shell) = 主线程(渲染、对齐、效果应用),SHALL 包含主工作台窗口的
窗口根视图、槽位 surface、面板视图、菜单、终端组件、以及"帧数据面豁免"
的两张现场表;SHALL NOT 包含总线 transport 与域判决。宿主能力区 SHALL
只暴露可无头验证的 IO 出口,并被 shell 侧调用。Launcher 门 SHALL NOT
属于界面区——它先于界面区与总线存在、交棒即亡;其内部同样遵循
view → LauncherVM → 纯函数的纪律:LauncherVM 只持 app 级数据(历史等
边界外数据)与视图态、不挂总线,其磁盘行为 SHALL 抽为纯函数,由其
内部壳层调用后作为命令参数回灌,不享有任何豁免通道。

#### Scenario: Being on the main thread does not make code view-layer

- **WHEN** code runs inside a domain single-writer's message handling
- **THEN** it is model-side even though it never touches the main thread;
  code that runs on the main thread is view-side once it may hold gpui
  handles, and bus access rules apply accordingly

#### Scenario: The launcher's view-model holds no bus access

- **WHEN** the launcher picks a folder, writes history, or marks a legacy
  workspace
- **THEN** those effects come from a pure function module addressable in
  headless tests and enter the launcher view-model only as command
  parameters; the launcher view-model holds no bus contact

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
