# Spec Delta

## MODIFIED Requirements

### Requirement: 通知框无回执
无需反馈的弹框（通知）SHALL 无回执；通知框 SHALL 在呈现时启动超时时钟，超时触发时系统 SHALL 关闭该弹框并使其出队；用户关闭与超时出队 SHALL 不可区分且均不产生回执，出队后 SHALL 立即呈现下一个弹框。

#### Scenario: 关闭通知即出队
- **WHEN** 用户关闭一个通知弹框
- **THEN** 不产生任何回执，队列中下一个弹框开始呈现

#### Scenario: 通知超时自动关闭
- **WHEN** 通知弹框呈现后超过发起时指定的时限仍无人操作
- **THEN** 该通知框关闭出队，不产生任何回执，队列中下一个弹框开始呈现

#### Scenario: 通知排队期间不计时
- **WHEN** 通知弹框在队列中等待而尚未呈现
- **THEN** 超时时钟未启动，通知框不会在呈现前自动关闭

### Requirement: 通知框携带消息级别
通知框规格 SHALL 携带消息级别（`info` / `warning` / `error`），供呈现面区分；级别 SHALL NOT 改变通知框无回执与超时自动关闭的语义。

#### Scenario: 开框效果携带级别
- **WHEN** 发起方以 `info` 级别的通知框发起弹框
- **THEN** 呈现的开框效果携带该通知框规格与 `info` 级别

#### Scenario: 级别不带来回执
- **WHEN** 用户关闭一个 `error` 级别的通知框
- **THEN** 不产生任何回执，队列立即呈现下一个弹框
