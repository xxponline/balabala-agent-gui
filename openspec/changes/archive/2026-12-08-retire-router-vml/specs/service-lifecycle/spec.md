# Spec Delta

## REMOVED Requirements

### Requirement: Catalog construction and unified registration
**Reason**: DLL 目录扫描建 Catalog 与统一登记随 service-manager crate 退役
—— 插件面退役后无 DLL 发现流，服务由 bootstrap 显式直起。
**Migration**: 无继任；起动入口见 change design 的直起面。

### Requirement: Explicit catalog reload
**Reason**: Catalog 与 reload 面随 service-manager 退役。
**Migration**: 无继任。

### Requirement: Build fingerprint verification
**Reason**: DLL 构建指纹校验随插件装载链退役（无 DLL 装载即无校验点）。
**Migration**: 无继任；插件能力将来经单独的"插件对外节点"（未来 change）。

### Requirement: Single-instance loading per contract
**Reason**: `load()`/`unload()` 与契约单实例强制随装载流退役 —— 直起下每
服务恰一个 bootstrap 起动点，单实例由构造保证而非运行期强制。
**Migration**: bootstrap 直起的单点起动见 change design。

### Requirement: Contract identity declaration
**Reason**: 契约身份符号与宿主契约表随 Catalog/装载流退役。
**Migration**: 无继任（`ContractId` 表不再被消费）。

### Requirement: State transition event delivery
**Reason**: 状态翻转经总线投递（订阅路由规则 + mailbox 顺序到达）随
Router/Listener 退役。
**Migration**: 状态消费改为 debug 可见时读登记件快照 —— `debug-console`
→ Threads and pipeline section（采样换血）与 `view-model` 的 debug
introspection 场景。

### Requirement: Per-instance state machine
**Reason**: 四态状态机（含 `loading` 中间态与 `offline` 停用面）随直起
同步化与停用面退役 —— 生产无停用调用方，debug 停用按钮随面删除；直起
下无异步 init 中间态。
**Migration**: 见同 delta ADDED `Runtime service registry`（两态登记 +
显式重起语义）。

## ADDED Requirements

### Requirement: Runtime service registry

服务的运行时登记由**启动登记件**承载：每个已直起的服务实例 SHALL 恰持
`available`（已起且在跑）或 `error`（起动失败或崩溃）之一。转移：直起
成功 → `available`；直起失败 → `error`；崩溃 → `error`；登记条目删除
SHALL 仅从 `error` 接受。未直起的服务 SHALL NOT 存在于登记表；登记件
SHALL NOT 隐式拉起服务 —— 起动只经显式直起调用（bootstrap）。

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

## MODIFIED Requirements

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
