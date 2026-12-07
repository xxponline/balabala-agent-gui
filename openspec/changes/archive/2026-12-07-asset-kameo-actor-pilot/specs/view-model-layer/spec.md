# Spec Delta

> 2026-12-06 修订说明(change `asset-kameo-actor-pilot`, 阶段 1/4): 域
> view-model 的承载形态从"gpui 实体壳"换代为"域 actor"(单写者逻辑执行流),
> 跨执行流以版本化快照 + 命令 + 效果消息交往,wake 通道替代 notify/pump
> 广播。首域 asset 试点;未迁移域的既有条款(实体壳、pump tick 措辞)对其
> 继续有效,随迁移表逐域退役。

## RENAMED Requirements

- FROM: `### Requirement: View-model state lives in gpui-free machines bridged by entity shells`
- TO: `### Requirement: View-model state lives in gpui-free domain actors`

## ADDED Requirements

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

## MODIFIED Requirements

### Requirement: View-model state lives in gpui-free domain actors

域 view-model SHALL 是不含任何 gpui 类型的状态机,可不开窗口驱动与断言。
每个域 SHALL 由一个域 actor 承载其状态:**写操作 SHALL 只发生在该 actor
自身的逻辑执行流上**(信箱顺序处理、状态独占、无跨线程可变共享),其它
执行流 SHALL NOT 直接修改域状态;跨线程交往遵循"Cross-thread contact is
snapshots, commands and effect messages"。窗口根实体 SHALL NOT 持有任何
被对齐逻辑读写的域状态——对齐回调运行在窗口根的租约之内,根上的字段在该
时刻不可达。域 actor 的崩溃 SHALL 只上报恢复权威,SHALL NOT 自行重启。

#### Scenario: Domain logic is testable without a window

- **WHEN** a test needs to exercise reply pairing, subscription handshake,
  or stale-result rejection
- **THEN** it drives the domain actor (or its pure core) directly — feed
  messages, advance the clock — with no window, no dock and no gpui context

#### Scenario: Writes are single-threaded by construction

- **WHEN** a command from the interface and a push from a service arrive
  close together
- **THEN** both are processed sequentially on the domain actor's own
  execution flow in mailbox order, and no lock guards the domain's mutable
  state

#### Scenario: Aligned state is reachable from the alignment callback

- **WHEN** an alignment routine needs the live panel/component table to
  diff against model state
- **THEN** that table is owned by the surface entity performing the
  alignment, not by the window root view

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
  mailbox backlogs, per-instance service states)
- **THEN** it reads them from a view-model snapshot refreshed by that
  domain's publication path (envelope pump or actor wake, per migration
  state), holding no handle to the transport, the mailbox, or the listener

#### Scenario: Reaching across domains is impossible by construction

- **WHEN** a panel of one domain would need another domain's state
- **THEN** no handle path exists from that panel to the other view-model;
  such data must arrive via the panel's own view-model or a shell-level
  composition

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

应用内的代码 SHALL 按**执行流归属 + 可持有句柄**归区:域模型区 = 各域 actor
的逻辑执行流(状态与写操作的唯一居所),SHALL NOT 触碰 gpui 句柄;界面区
(shell) = 主线程(渲染、对齐、效果应用),SHALL 包含主工作台窗口的窗口根
视图、槽位 surface、面板视图、菜单、终端组件、以及"帧数据面豁免"的两张
现场表;SHALL NOT 包含总线 transport 与域判决。宿主能力区 SHALL 只暴露可
无头验证的 IO 出口,并被 shell 侧调用。Launcher SHALL NOT 属于界面区,也
SHALL NOT 属于模型区——它先于界面区与总线存在、交棒即亡,其磁盘行为 SHALL
抽为纯函数,其交互胶水 SHALL 自持,不享有任何豁免通道。

#### Scenario: Being on the main thread does not make code view-layer

- **WHEN** code runs inside a domain actor's message handling
- **THEN** it is model-side even though it never touches the main thread;
  code that runs on the main thread is view-side once it may hold gpui
  handles, and bus access rules apply accordingly

#### Scenario: The launcher needs no view-model

- **WHEN** the launcher picks a folder, writes history, or marks a legacy
  workspace
- **THEN** those effects come from a pure function module addressable in
  headless tests, and no launcher view-model is created
