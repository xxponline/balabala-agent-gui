# Spec Delta

## Purpose

定义 GUI 内服务总线与视图层之间的中间层:唯一挂总线资格、View 与
view-model 的关联合同、界面副作用(execution effects)的出栈与执行相位,
以及终端数据面的显式豁免边界。

## ADDED Requirements

### Requirement: Bus access is exclusive to the view-model layer

服务总线的消息收发资格 SHALL 只属于 view-model 层。View 层(面板、编辑器、
外壳)SHALL NOT 直接向总线提交 envelope,SHALL NOT 持有总线句柄,SHALL NOT
经由外壳实体跳板触达总线。视图发起的一切服务交互 SHALL 以命令形式经由
view-model 转达。

#### Scenario: A panel triggers a service operation only through its view-model

- **WHEN** the user activates any panel affordance that requires service
  work (set roots, run search, bind workspace, submit config)
- **THEN** the request travels as a command into the panel's view-model,
  which submits it to the bus, and no view-layer code addresses the bus
  directly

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

### Requirement: Domain view-models notify their own observers only

每个域的 view-model SHALL 是独立的被观察实体:该域状态翻转 SHALL 唤醒
本域全部订阅者,且 SHALL NOT 唤醒其它域的订阅链。定向投递(只通知某个
面板)SHALL NOT 被尝试——通知按域整体生效。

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

### Requirement: View-model influence on the interface flows only through effects

view-model SHALL NOT 持有窗口、dock、面板或焦点句柄。view-model 改变界面
世界的唯一通道是出栈一次性动作(effects);动作由外壳在当次状态更新收尾、
视图租约释放之后统一执行,SHALL NOT 延迟到后续节拍。同一批 effects SHALL
按入队顺序执行。

#### Scenario: A reply that demands a layout change lands within the same pump tick

- **WHEN** a bus reply causes the view-model to queue tab-structural
  effects (open, close, select, mount)
- **THEN** the layout change is observable in the same pump tick's frame,
  with no intermediate frame showing the decided-but-unapplied state

#### Scenario: Effects are ordered as decided

- **WHEN** a view-model queues an open-tab effect followed by a
  focus effect for the new tab
- **THEN** the tab is added before focus is applied, and keyboard input
  following the tick lands in the new tab

### Requirement: Effects are one-shot and tolerant of a moved-on view world

effect SHALL 只承载动作,不承载持续状态;需要重试或自愈的事实 SHALL 留在
view-model 状态而非重放队列。执行时目标已不存在(签被用户手关、窗口已毁)
的 effect SHALL 静默跳过,不报错、不重放;界面真实状态经回调同步回相应
view-model。

#### Scenario: A close effect for an already-closed tab is silent

- **WHEN** the user closes a tab before the queued close effect for it
  executes
- **THEN** the effect is dropped without an error surface, and the tab
  model ends consistent with the actual layout

### Requirement: Terminal frame delivery is exempt from the view-model layer

终端帧数据面 SHALL 显式豁免于本能力:会话挂载后,帧流由服务侧直通终端
组件,不经 view-model 状态、不逐帧产生 effects。豁免仅限帧数据;会话的
创建、挂载决策、切换与关闭的控制面 SHALL 全部经 view-model。

#### Scenario: Frames stream while the view-model stays out of the path

- **WHEN** a mounted session emits continuous output frames
- **THEN** the terminal component renders them without per-frame
  view-model state writes or effects

#### Scenario: Control still routes through the view-model

- **WHEN** a session is created, selected, or closed
- **THEN** the operation and its receipt are handled by the session
  view-model, which may queue mount/focus effects for the shell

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
