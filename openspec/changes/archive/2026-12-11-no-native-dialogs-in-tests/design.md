# Design

## Context

`confirm_close`（app.rs）的弹框外壳经 `cx.spawn(rfd::AsyncMessageDialog)` 拉起
原生确认框；rfd 的 macOS 实现存在两条路——NSApp runloop 活着时走异步 sheet
（零日志、不阻塞、但窗口上桌），否则**回退同步 `run_modal()`（阻塞主线程 +
stderr 提示行）**，任一条在测试里出现都是污染。现有测试靠"spawn 后、轮询前
手动 `_dialog_task = None`"的纪律躲避（`quit_pairing` 的注释原话"未轮询即
取消"），这是约定不是构造——已目击多次弹框而测试全绿。仓内已有正解先例：
`surface_fatal` 用 `#[cfg(not(test))]` + 测试 no-op，且注释记有教训
"headless 弹框会挂死测试"。另一条已记教训（app.rs embed 测试注释）：
**`cfg(test)` 只对被测 crate 自己成立**——依赖方测试拿到的是生产态实现。
动机见 proposal.md - Why。

## Goals / Non-Goals

**Goals:**
- 测试构建的任何可达路径不弹原生对话框、不阻塞等待对话框输入（spec
  `test-hermeticity` req1）。
- 弹框**决策**观测面（`dialog_op`、`_dialog_task`、判决/执行体测试）零变化。
- `rfd::` 引用被源码守卫限制在门控区域内（spec req2）。
- 生产行为逐点不变。

**Non-Goals:**
- 不改变任何生产侧确认/选择/错误框的文案、时机与语义。
- 不把弹框外壳做成可注入的 UI 框架（只求测试静默，不求测外壳）。
- 不处理测试运行中其他原生交互（进程退出、通知）——留给 `test-hermeticity`
  能力未来扩展。

## Decisions

**D1 门控方式：每 crate 自己的 `#[cfg(not(test))]` 门 + 根 crate 单一门控模块，
不采用跨 crate 共享 crate。**
共享 crate 的 `cfg(test)` 在依赖方测试里**不生效**（Context 里的教训），所以
"测试静默"只能由**被测 crate 自己**的 cfg 兑现。根 crate（app/launcher）把
全部 rfd 胶水收进单一模块（如 `src/host/dialogs.rs`），模块内 cfg 双实现：
生产 = rfd 调用，测试 = 立即完成的 no-op。其余三个 crate（lua/cpp/
workspace-service）各只有 1-2 处选择器调用，就地包 `#[cfg(not(test))]` 的
门控胶水函数（`rfd::` 只住在门控函数体内）。
备选：注入 `DialogPresenter` trait——跨 3 crate 构造面穿针引线，收益仅是
"更 OO"，弃；备选：只门控 `confirm_close`——pickers/创建确认仍是纪律管辖，
与"构造上不可能"的目标不符，弃。

**D2 测试构建 no-op 的返回语义：选择器返回 `None`（= 用户取消）。**
各选择器 spec 已定义"取消 = 什么都不发生"，`None` 天然复用该语义，既有
测试零改动。确认框（quit/create）返回 no-op 任务：`dialog_op` 照常落槽、
任务照常 spawn（`_dialog_task.is_some()` 断言不破），只是任务体不触 rfd。

**D3 `quit_pairing` 等测试的走钢丝代码简化。**
"手动取消防弹框"与"绕开 run_until_parked"的唯一存在理由是躲 rfd；门控后
移除这些注释与取消语句，测试回归直白写法（断言语义不变）。保留亦可，任务
里按最小惊讶原则做减法。

**D4 源码守卫：BANNED-token 扫描 + 门控标记。**
沿用 `log_guards` / `launcher_zone_guards` 先例：递归扫 `.rs`，每处 `rfd::`
引用必须落在门控区域内——向上看 5 行内有 `#[cfg(not(test))]` 或约定标记
`// rfd-gate: prod-only`，否则失败并点名文件与行。标记约定让守卫对格式
不敏感，也让"下一个人"一眼看懂怎么加门。

**D5 启动致命错误框（`open_main_window` 的 Failed to load workspaces）同样
打门。** 它虽只有 main 路径可达（测试碰不到），但守卫要求全域一致，门上
零成本、消掉豁免特例。

## Risks / Trade-offs

- [依赖方测试拿到生产态实现的教训重演] → D1：每个 crate 门自己，根 crate
  集中模块，守卫兜底全域。
- [测试构建与生产构建在弹框路径上编译不同代码，外壳本身永远无头测不到] →
  接受：design D2（graceful-session-close）本来就声明"外壳不测"；守卫与
  cfg 结构是本 change 的验证面。
- [守卫的回看窗口误判（属性与 `rfd::` 距离过远）] → 标记约定兜底：距属性
  超窗时改用 `// rfd-gate: prod-only` 行标记，错误信息给出修法。
- [no-op 选择器让"未来想在测试里断言选择器弹出"变得不可能] → 到时给该
  crate 加测试专用实现即可，不预建。

## Migration Plan

单 PR：门控模块 + 各 crate 门 + 守卫测试 + 走钢丝代码简化，一次合入；
生产路径零改动，回滚 = revert 该 PR。

## Open Questions

无。
