# Spec Delta

## MODIFIED Requirements

### Requirement: 通知框无回执
无需反馈的错误通知框 SHALL 无回执；通知框 SHALL 在呈现时启动超时时钟，超时触发时系统 SHALL 关闭该弹框并使其出队；用户关闭与超时出队 SHALL 不可区分且均不产生回执，出队后 SHALL 立即呈现下一个弹框。

#### Scenario: 关闭通知即出队
- **WHEN** 用户关闭一个通知弹框
- **THEN** 不产生任何回执，队列中下一个弹框开始呈现

#### Scenario: 通知超时自动关闭
- **WHEN** 通知弹框呈现后超过发起时指定的时限仍无人操作
- **THEN** 该通知框关闭出队，不产生任何回执，队列中下一个弹框开始呈现

#### Scenario: 通知排队期间不计时
- **WHEN** 通知弹框在队列中等待而尚未呈现
- **THEN** 超时时钟未启动，通知框不会在呈现前自动关闭

## REMOVED Requirements

### Requirement: 通知框携带消息级别
**Reason**: 级别是 notice 提示条的词汇（唯一决定通道与默认时限），dialog 只保留错误级通知框这一种通知框型，级别由框型本身隐含 —— 三态级别枚举与级别读口随之从 dialog 词汇表退役，避免同一词汇在两个域各有一份同构定义。

**Migration**: 需要按级别区分的瞬态反馈（`info` / `warning` / `error` 三态、右下角并列呈现）一律经 notice 提示条发起；dialog 只承载用户动作当场失败的错误通知框，其规格不再携带级别字段。
