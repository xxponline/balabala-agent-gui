# service-lifecycle Specification

## Purpose

管理可加载服务的完整生命周期：目录扫描建 Catalog、装载/停用/重载与按契约身份的单实例强制、每实例标准状态机（loading/available/offline/error）及其事件语义——服务进出生死的唯一权威。

## Requirements

### Requirement: Runtime service registry

服务的运行时登记由**启动登记件**承载：每个已直起的服务实例 SHALL 恰持
`available`（已起且在跑）或 `error`（起动失败或崩溃）之一。转移：直起
成功 → `available`；直起失败 → `error`；崩溃 → `error`；登记条目删除
SHALL 仅从 `error` 接受。未直起的服务 SHALL NOT 存在于登记表；登记件
SHALL NOT 隐式拉起服务 —— 起动只经显式直起调用（装配期 `declare`/`wire`）。

#### Scenario: Successful start registers available

- **WHEN** a service is direct-started and its actor task is running
- **THEN** its registry entry is `available`

#### Scenario: Start failure lands in error

- **WHEN** direct-starting a service fails
- **THEN** its registry entry is `error` and no actor task runs for it

#### Scenario: Deletion only from error

- **WHEN** the host requests registry entry removal while the entry is
  `available`
- **THEN** the request is refused; removal is accepted only from `error`

### Requirement: Supervisor-only recovery

恢复权威只在**显式动作**：actor SHALL 裸 spawn（无 supervision 链，kameo
自动 restart 结构上不存在）；崩溃 SHALL 只上报（登记件落 `error` + 日志
留痕），SHALL NOT 自动重启。重建只经显式重起调用或应用重启；起动失败与
崩溃后的 typed 发送 SHALL fail-fast（打不到死 actor），直到重起落地。

#### Scenario: Crash lands in error without auto-restart

- **WHEN** a running service actor crashes
- **THEN** its registry entry transitions to `error`, the crash is reported
  with a log record, and no actor is restarted automatically; typed sends to
  it fail fast until an explicit restart

#### Scenario: Only explicit action restores a crashed service

- **WHEN** a registry entry is `error`
- **THEN** it returns to `available` only through an explicit restart call
  or an application restart, never by itself

### Requirement: Assembly-time port validation

应用启动装配 SHALL 先由各子系统声明其端口需求与提供，再统一对拍（对账）：
每个被需求的端口 SHALL 恰有一个提供方；存在缺口、同一端口重复提供或依赖
环时 SHALL 拒绝启动并点名（子系统、端口）；对拍 SHALL 在构造任何服务实例
之前完成。无人需求的提供方 SHALL 告警点名但不阻断启动。端口提供方 SHALL
按依赖拓扑序构造（被依赖方先于依赖方）。

#### Scenario: Missing provider fails startup naming the gap

- **WHEN** a subsystem declares a required port and no subsystem provides it
- **THEN** startup fails before any service instance is constructed, naming
  the subsystem and the missing port

#### Scenario: Duplicate provider is rejected

- **WHEN** two subsystems provide the same port key
- **THEN** startup fails naming the port and the providers

#### Scenario: Dependency cycle is rejected

- **WHEN** declared port dependencies form a cycle
- **THEN** startup fails naming the keys in the cycle and no service starts

#### Scenario: Unused provider is reported

- **WHEN** a port is provided and no subsystem requires it
- **THEN** a warning names the port, and startup proceeds

#### Scenario: Providers are wired in topological order

- **WHEN** provider A requires a port provided by B
- **THEN** B is constructed before A, and A's provider receives B's port
