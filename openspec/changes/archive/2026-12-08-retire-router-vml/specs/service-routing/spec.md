# Spec Delta

## REMOVED Requirements

### Requirement: Envelope and typed payload
**Reason**: envelope 总线整册退役（change retire-router-vml 甲案：service-manager
crate 消亡）。六服务数据面已全部 typed（kameo ask/tell/PushPort），信封 +
`Payload` 下装不再存在。
**Migration**: 无继任总线 —— 各域 typed 消息面见 `asset-service` /
`workspace-service` / `agent-service` / `missive-service` /
`lua-language-service` / `cpp-language-service` 各自 spec 的 ask/tell/推口
需求。

### Requirement: Actor participation path
**Reason**: 参与者对等语义随 envelope 总线退役 —— 服务直起 kameo actor，
无信封入站口。
**Migration**: 各域 service spec 的 actor 装载面；GUI 侧资格见 `view-model`
→ ADDED `Service access is exclusive to the view-model role`。

### Requirement: Instance and service-name addressing
**Reason**: 两级寻址（实例 id / 服务名）随 Router 退役 —— 直起后句柄在
构造期注入，无运行期寻址。
**Migration**: 无继任（bootstrap 直起返回 actor 句柄，见 change design）。

### Requirement: Request/reply with router-held timeouts
**Reason**: Router 持超时的 ask 面随 Router 退役。
**Migration**: 各域 typed ask 截止语义见 `workspace-service`（`OP_TIMEOUT`
操作截止）与各域 service spec 的超时需求。

### Requirement: Fail-fast delivery with zero hidden buffering
**Reason**: envelope fail-fast（目标非 available 即拒 / 有界 outlet 满即败）
随 Router 退役。
**Migration**: kameo 有界信箱 `try_send` fail-fast 是同一纪律的 typed 承载，
见各域 service spec 与 `view-model`（跨线程接触 = 快照/命令/效果消息）。

### Requirement: Participant parity
**Reason**: 宿主/GUI/插件三类信封对等参与者随插件面退役 —— 插件不再直挂
总线。
**Migration**: 插件能力将来经单独的"插件对外节点"处理（未来 change，本票
Non-Goal）；GUI 侧见 `view-model` 角色资格需求。

### Requirement: Mailbox polling for host-driven participants
**Reason**: GUI 拉模式 mailbox（Listener）与泵随 vml 消亡退役。
**Migration**: 域状态由域 actor 自驱发布；debug 采样见 `debug-console`
→ Threads and pipeline section（可见时采样）与 `view-model` 的 debug
introspection 场景。
