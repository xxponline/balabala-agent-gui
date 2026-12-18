# Proposal

## Why

change `add-notice-module` 已把瞬态提示条域（`notice-subsystem`）立起来并完成
bin 装配，但 proposal 明写「v1 不接生产点，接线后置」—— 于是**两套机制并存**：
49 个"看一眼即走"的失败/完成反馈里，37 个仍在走 dialog 的 `DialogSpec::Notice`
（居中 440px 模态卡 + 0.45 黑底 + 单槽串行队列），而 notice 域的右下角双通道
提示条**零生产点**。dialog 的单槽与模态语义本就是为"要用户回应"的框设计的，
拿它承载瞬态反馈会让通知互相排队、且遮挡用户正在进行的操作。

## What Changes

- **37 个生产点改道 `notice-subsystem`**（发起即忘、右下角双通道、上屏起钟）：
  - 后台组 8：资产注册自愈重试、git 操作完成事件、op 异步执行失败、
    会话控制异步回执失败 ×4、答案送达死会话
  - view 操作流转组 29：agent/workspace 服务缺位 5、missive 转发前置 4、
    asset 刷新/动作 8、lua/cpp 面板注入与配置 12
- **dialog 只保留 12 个 Error 通知框**（`src/app.rs` 的同步投递即败 10 +
  前置 gate 拒绝 2）—— 用户拍板：这两类是"用户刚点的动作当场没成"，需要居中
  强制确认。
- **BREAKING** `DialogSpec::Notice { level, title, message }` →
  `DialogSpec::NoticeError { title, message }`：级别由变体名承担，
  `MessageLevel` 枚举与 `level()` 读口从 dialog crate 整个移除（它与 notice 的
  `NoticeLevel` 同构，那边已有；只剩一态的枚举不是词汇）。
- **转发口一分为二**：`Domains::notify_dialog` 拆成 `notify_dialog`（→ dialog，
  12 处，`action` 参数恒 `None` 故删除）与 `notify_notice`（→ notice，5 个泵/
  分发上游）；`form_fail` 路由（表单在途 + `ACTION_CREATE` → 行内错误）随
  workspace 泵搬进 `notify_notice`，否则表单失败会丢行内错误。
- **级别重判**（迁过去的 37 条）：git 操作**成功**分支 → `Info`（现被硬标
  Error + 标题"操作失败"，"拉取完成"会弹红卡）；资产注册自愈重试 → `Warning`；
  其余真故障 → `Error`；missive 两条既有 `Info` 不变。级别必须随效果走 ——
  workspace 与 asset 各加一个效果变体（`Completed` / `Retrying`）携带区分，
  级别仍由 bin 泵唯一映射到 `NoticeLevel`（design D4.1）。
- **`src/view/test_kit.rs` 五个失败反馈读口改双域窥视**（同时扫 dialog 与
  notice 两个效果队列），45 个调用点零改写。

## Capabilities

### New Capabilities

（无 —— `notice` 能力已由 change `add-notice-module` 立起，本 change 只是接线。）

### Modified Capabilities

- `dialog`: 移除「通知框携带消息级别」需求（级别退出 dialog 词汇）；「通知框
  无回执」改指 error 级通知框（唯一剩下的通知框型），语义不变。
- `agent-handoff`: 「Starting a forward presents valid agents through the
  dialog module」的两条通知场景改走 notice 提示条（单选框仍走 dialog）；
  「Repeated forward activation replaces the in-flight dialog」的撤旧范围
  缩到单选框（提示条无簿记、重复激活会并列堆叠）。

## Impact

- **改道**：`src/vm/mod.rs`（漏斗拆分 + 路由搬家）、`src/app.rs`（12 处改名
  + 5 个效果泵改道）、`src/vm/answer.rs`（死会话通知直投 notice）、
  `crates/missive-subsystem/src/vm/mod.rs`（4 处改走 notice，撤掉
  `DlgKey::Forward` 对提示条的簿记）。
- **dialog crate**：`contract.rs`（变体改名、删 `MessageLevel`/`level()`）、
  `view/mod.rs`（删级别配色分支，恒 `theme.danger`；渲染分支改名）、
  `lib.rs` re-export、四组测试。
- **测试**：`src/view/test_kit.rs` 双域窥视；`src/view/dialog/overlay_tests.rs`、
  `src/view/shell/missives_tests.rs`、`src/vm/mod.rs`、`src/vm/answer.rs`、
  `crates/missive-subsystem/src/vm/tests.rs` 断言口径随迁。
- **spec**：`dialog` 与 `agent-handoff` 两个能力的 delta；`notice` 零改动
  （7 条需求已完整覆盖迁移后的行为）；其余 spec 只写 "a notice SHALL name…"、
  不锁子系统，零改动。
- **发出端**：workspace 与 asset 各新增一个效果变体（`Completed` / `Retrying`）
  供级别判别，**现有 `Notice` 变体的失败语义与断言零改写**；agent / lua /
  cpp / missive 及 bin 直调点级别单一，发出端不动。
- **不触碰**：`notice-subsystem` crate 本体（词汇/VM/view 全部复用）、
  `host::dialogs` 原生框、各域 `VmEffect::Notice` **既有变体**（只加不改）。
