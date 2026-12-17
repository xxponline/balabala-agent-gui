# Proposal

## Why

应用缺少"给用户看一眼"的瞬态反馈通路：dialog 模块的定位是**要用户回应**的
弹框（串行、居中、有回执），失败反馈等瞬态消息没有合适的呈现位置——旧红条
notice 机制已随 change `retire-notice-merge-dialog` 退役（视为完成待合主线），
其语义缺陷（单显示位、同拍丢失败、红条=出错了的语义污染）也不值得复活。
需要一个与 dialog 分界清晰的独立提示条模块：并列呈现、右下角、看完即走。

## What Changes

- 新增独立 crate `crates/notice`：**纯内存域**（无 IO、不落盘、不登记
  ServiceRegistry，形态对齐 dialog/detail-content），含 `vm + view + client`
  三块 + 词汇最小集：
  - **vm**：`NoticeVM` actor，**双通道队列**——info/warning 同屏 4 槽、
    error 独立同屏 2 槽；两通道各自 FIFO 排队等待（队首出空位才上屏），
    互不争位；超时时钟**上屏才起算**（排队不计时）；info/warning 默认 5s、
    error 默认 10s；点击立即出槽补位。效果队列 + `pending_effects()`
    测试缝（dialog 同款）。
  - **client**：`NoticeClient::new(vm, me, wrap)` 发起即忘脚手架——类型
    擦除端口把反馈直达发起方 mailbox；**无** pending 簿记、无对账、无撤旧
    （反馈是一次性事件，非应答）。
  - **view**：右下角提示条堆叠 overlay（与居中 dialog 分层不打架），
    info/warning/error 三色，单段 message 无 title；超时/点击消失并回投
    反馈。
- 反馈语义：每条 notice 有两种反馈 `Expired`（自然消亡）/ `Clicked`
  （点击），v1 均为 no-op（脚手架口已通，仅留日志/空处理），为后续
  "点击→焦点导航"等增强预留。
- 主 crate 装配：`Domains::bootstrap` 起 `NoticeDomain`（dialog 同款：
  共享 runtime handle、不登记注册表），`TerminalApp` 挂 view overlay 节点
  + 前台效果泵（`advance_clock` 可测）。
- **本版不做**：声音提醒（仓库零音频设施，将来在"显示"事件挂副作用）；
  v1 不接生产点（先立模块 + 脚手架，接线后置）；业务键/簿记（notice 无
  对账问题）。

## Capabilities

### New Capabilities

- `notice`: 瞬态提示条通知——双通道容量与排队、上屏起算的超时消亡、
  点击消亡、两种反馈、三级别呈现，以及发起即忘的跨模块脚手架。

### Modified Capabilities

（无——dialog 弹框语义、既有失败反馈路径均不因本 change 变化。）

## Impact

- **新增**：`crates/notice/`（contract/vm/client/view + 测试），workspace
  `Cargo.toml` 成员登记。
- **主 crate 装配**：`src/vm/mod.rs`（bootstrap 起域 + 句柄）、
  `src/app.rs`（overlay 挂载 + 效果泵）——仅装配，无生产点改道。
- **spec**：新能力 `notice`（本 change delta）；`dialog` spec 零改动。
- **依赖**：kameo/gpui 沿用既有栈，无新增三方依赖（声音将来另议）。
- **不触碰**：`retire-notice-merge-dialog`（已完成待合）、service crate
  的 `VmEffect::Notice` 发出端、host::dialogs 原生框。
