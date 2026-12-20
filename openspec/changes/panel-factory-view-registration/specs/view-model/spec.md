# Spec Delta

## MODIFIED Requirements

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
