# Spec Delta

## REMOVED Requirements

能力整体更名——VM 结构将随 actor 迁移消亡(VM 直挂总线),纪律归于
**角色**而非代码层。需求行为随能力迁入 `view-model`(两条措辞修正:
"Bus access is exclusive to the view-model layer" → "...role"、
"View-model state lives in gpui-free domain actors" → "...a gpui-free
single writer";一条新增:"View-models contact each other only through
lightweight notifications");其余需求逐字平移。

### Requirement: Bus access is exclusive to the view-model layer

**Reason**: 能力更名 + 措辞修正("层"→"角色";补跨域双关联按角色判定)。

**Migration**: 见 `view-model` → `Bus access is exclusive to the view-model role`。

### Requirement: Views reach data and actions only through their injected view-models

**Reason**: 能力更名——行为不变,逐字平移。

**Migration**: 见 `view-model` → 同名需求。

### Requirement: View-model state lives in gpui-free domain actors

**Reason**: 能力更名 + 措辞修正(单写者双形态:服务域 = 域 actor,
GUI 纯态域 = 主线程单写者实体,消解 "domain actors 字面 vs 主线程
单写者现实" 的挂账)。

**Migration**: 见 `view-model` → `View-model state lives in a gpui-free single writer`。

### Requirement: Cross-thread contact is snapshots, commands and effect messages

**Reason**: 能力更名——行为不变,逐字平移。

**Migration**: 见 `view-model` → 同名需求。

### Requirement: Domain view-models notify their own observers only

**Reason**: 能力更名——行为不变,逐字平移。

**Migration**: 见 `view-model` → 同名需求。

### Requirement: View-models hold no interface handles and the interface aligns to model state

**Reason**: 能力更名——行为不变,逐字平移。

**Migration**: 见 `view-model` → 同名需求。

### Requirement: Alignment is idempotent, convergent and memoryless

**Reason**: 能力更名——行为不变,逐字平移。

**Migration**: 见 `view-model` → 同名需求。

### Requirement: Alignment distinguishes convergence from edge-following

**Reason**: 能力更名——行为不变,逐字平移。

**Migration**: 见 `view-model` → 同名需求。

### Requirement: Terminal frame delivery is exempt from the view-model layer

**Reason**: 能力更名 + 标题随 "层"→"角色" 措辞跟进;行为不变。

**Migration**: 见 `view-model` → `Terminal frame delivery is exempt from the view-model role`。

### Requirement: View-models perform no IO and external facts enter as parameters

**Reason**: 能力更名——行为不变,逐字平移。

**Migration**: 见 `view-model` → 同名需求。

### Requirement: The main window world, the model world, the host capability and the launcher door are four zones

**Reason**: 能力更名 + launcher 门条款随 T5 措辞跟进(launcher 内部
view → LauncherVM → 纯函数纪律);"no launcher view-model" 场景由
"launcher VM 不挂总线" 场景取代。

**Migration**: 见 `view-model` → 同名需求。

### Requirement: View-model lifetime is independent of the GUI lifecycle

**Reason**: 能力更名——行为不变,逐字平移。

**Migration**: 见 `view-model` → 同名需求。
