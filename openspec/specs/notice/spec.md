# notice Specification

## Purpose

给用户"看一眼即走"的瞬态提示条：双通道并列呈现于窗口右下角，超时或点击消亡并产生反馈，与要用户回应的 dialog 弹框分界互补。

## Requirements

### Requirement: 双通道独立容量与排队
通知 SHALL 分两个独立通道：`info`/`warning` 通道同屏最多呈现 4 条，`error` 通道同屏最多呈现 2 条；两通道互不争位。同屏槽位已满时新通知 SHALL 排队等待，队首通知出空位后 SHALL 立即补位上屏。

#### Scenario: error 满位时排队等待
- **WHEN** `error` 通道同屏已有 2 条，又发起第 3 条 `error` 通知
- **THEN** 第 3 条不上屏，等待任一屏内 error 消亡出空位后按入队顺序补位

#### Scenario: 通道互不争位
- **WHEN** `info`/`warning` 通道同屏已满 4 条，发起一条 `error` 通知
- **THEN** `error` 通知直接占据 error 通道空位上屏，不受 info/warning 满位影响

#### Scenario: 满位后队列按入队顺序出队
- **WHEN** 同通道已有 2 条排队中的通知，屏上出现 1 个空位
- **THEN** 先入队的那条上屏，后入队的继续等待

### Requirement: 超时消亡且时钟上屏才起算
每条通知 SHALL 在上屏时启动超时时钟，排队等待期间 SHALL NOT 计时；默认时限 `info`/`warning` 为 5 秒、`error` 为 10 秒，发起方可按条覆盖。时限届满通知 SHALL 自动消失并出槽，队列中下一条 SHALL 随即补位。

#### Scenario: 排队不计时
- **WHEN** 一条通知入队时同屏已满，等待 10 秒后才上屏，其时限为 5 秒
- **THEN** 它上屏后再存续 5 秒才消亡，不因排队时长被提前关闭

#### Scenario: 超时自动消亡并补位
- **WHEN** 一条 5 秒 `info` 通知上屏且队列中有等待者
- **THEN** 5 秒后它消失，等待者立即上屏

### Requirement: 点击消亡
用户点击屏上任一通知时，该通知 SHALL 立即消失并出槽，队列中下一条 SHALL 随即补位；点击与超时消亡 SHALL 走同一出队通路，仅反馈种类不同。

#### Scenario: 点击立即出槽
- **WHEN** 用户点击一条尚有 4 秒时限的通知
- **THEN** 它立即消失，同通道队首等待者立即补位

### Requirement: 每条通知产生唯一一次反馈
每条通知消亡时 SHALL 恰好产生一次反馈，自然消亡为 `Expired`、点击消亡为 `Clicked`，并送达发起方；反馈 SHALL NOT 影响队列推进与其他通知。发起方 MAY 忽略反馈（反馈当前为预留通路，后续用于焦点导航等增强）。

#### Scenario: 超时反馈为 Expired
- **WHEN** 一条通知时限届满自动消亡
- **THEN** 发起方收到一次 `Expired` 反馈，且恰此一次

#### Scenario: 点击反馈为 Clicked
- **WHEN** 用户点击一条通知使其消失
- **THEN** 发起方收到一次 `Clicked` 反馈，且恰此一次

#### Scenario: 忽略反馈不影响呈现
- **WHEN** 发起方不处理反馈
- **THEN** 通知照常呈现、消亡与补位，队列推进不受影响

### Requirement: 消息级别呈现
通知 SHALL 携带级别（`info` / `warning` / `error`）且呈现上可区分；通知文案 SHALL 为单段消息，不设标题。级别 SHALL NOT 改变点击消亡与反馈语义，仅决定所属通道与默认时限。

#### Scenario: 三级别可区分
- **WHEN** 分别以 `info`、`warning`、`error` 级别发起通知并同屏呈现
- **THEN** 三条提示条按级别呈现可区分的样式，且各自进入所属通道

#### Scenario: 无标题单段文案
- **WHEN** 发起方以单段文案发起通知
- **THEN** 提示条只呈现该文案，不渲染标题区

### Requirement: 右下角呈现且不遮挡弹框
通知 SHALL 呈现于窗口右下角的提示条堆叠区，同通道多条纵向堆叠；SHALL NOT 遮挡居中的 dialog 弹框呈现，两者可同屏并存。

#### Scenario: 与弹框同屏并存
- **WHEN** 一个 dialog 弹框居中呈现的同时有通知在右下角上屏
- **THEN** 弹框保持可交互，提示条在右下角独立呈现，互不遮挡

### Requirement: 发起即忘的跨模块脚手架
系统 SHALL 提供跨模块发起口：发起一条通知只需给出规格，不要求发起方分配标识或处理发送失败；通知域不可达时发起动作 SHALL 静默失败并留日志，不阻塞、不 panic。脚手架 SHALL NOT 要求发起方做待答簿记或回执对账。

#### Scenario: 发起即忘
- **WHEN** 模块经脚手架发起一条通知
- **THEN** 调用返回后发起方无需跟踪该通知的后续状态

#### Scenario: 通知域不可达
- **WHEN** 通知域不可达时发起通知
- **THEN** 发起动作静默失败并留日志，不阻塞、不 panic，后续发起不受影响
