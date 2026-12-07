# Spec Delta

## REMOVED Requirements

能力按数据边界(P2:workspace 根 + 根内持久化集)3+3 解体:持久化/创建/
数据归属 → `workspace-service`;启动流程/选择器/legacy → `launcher`。
需求行为不变,逐字平移(选择器条款与 launcher 自身预检条款去重合并,
见 `launcher` delta)。

### Requirement: Persistence write failure surfacing

**Reason**: 属边界内持久化契约(A 类)——随数据边界归 workspace-service。

**Migration**: 见 `workspace-service` → 同名需求。

### Requirement: Startup workspace restore

**Reason**: 启动门流程——归 launcher(与其 `Startup opens the Launcher
before any workspace` / `Launcher presents workspace history` 去重合并)。

**Migration**: 见 `launcher` → `Startup opens the Launcher before any
workspace` 及 `Launcher presents workspace history`。

### Requirement: Workspace opening via directory picker

**Reason**: 启动门流程——归 launcher(与其 `The Launcher validates a
choice before handing it off` 去重合并;marker 校验/创建语义的数据半边
随 T5 归 workspace 域纯函数,流程合同留在 launcher)。

**Migration**: 见 `launcher` → `The Launcher validates a choice before
handing it off`。

### Requirement: Workspace creation writes identity and solutions files

**Reason**: 属边界内持久化契约(A 类:写根)——随数据边界归
workspace-service。

**Migration**: 见 `workspace-service` → 同名需求。

### Requirement: Workspace data lives in the workspace directory

**Reason**: 此条即数据边界(P2)成文——归 workspace-service。

**Migration**: 见 `workspace-service` → 同名需求。

### Requirement: Legacy .workspaces.json migration

**Reason**: legacy 源与历史均为 app 级数据(B 类,边界外)——随 P2 归
launcher 区。

**Migration**: 见 `launcher` → 同名需求。
