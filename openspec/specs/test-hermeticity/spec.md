# test-hermeticity Specification

## Purpose

保证测试运行的隔离性：测试构建在任何可达路径上都不弹原生对话框、不阻塞等待
对话框输入，而中断/创建确认等弹框**决策**的可观测面在测试中完整保留；生产
构建的原生交互行为不受影响，原生对话框胶水被限制在单一生产门控模块内。

## Requirements

### Requirement: Test builds never surface native dialogs

测试构建 SHALL 在任何可达路径上不显示原生对话框，且 SHALL NOT 阻塞测试
执行等待对话框输入；在生产构建中会弹出确认框、文件选择器或错误框的同一
代码路径，在测试构建中 SHALL 只完成其决策记录而不产生任何原生窗口。

#### Scenario: Interrupt confirmation branch stays silent in tests

- **WHEN** 测试执行走到生产构建中会弹出 "Interrupt and quit/close?" 的
  关闭或退出确认分支
- **THEN** 动词槽与判决观测面照常落位、执行体照常分派，屏幕上不出现任何
  原生对话框窗口，测试不等待任何对话框输入

#### Scenario: Picker and creation-confirm paths stay silent in tests

- **WHEN** 测试构建中触发会弹出文件选择器或创建确认的界面动作
- **THEN** 原生外壳缺席，决策入口的既有测试观测面与断言语义保持不变

### Requirement: Native dialog references are confined to the production gate

原生对话框库的引用 SHALL 只出现在单一生产门控模块内，其余模块 SHALL NOT
直接引用该库；该约束 SHALL 有源码守卫测试按 grep 口径强制执行。

#### Scenario: Source guard accepts only the gated module

- **WHEN** 源码树按 grep 检索原生对话框库的引用
- **THEN** 全部命中均位于生产门控模块内，守卫测试通过

#### Scenario: A new direct reference fails the guard

- **WHEN** 任意非门控模块新增一处原生对话框库引用
- **THEN** 守卫测试失败并点名该文件与行
