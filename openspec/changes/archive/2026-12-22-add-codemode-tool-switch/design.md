# Design

## Context

`add-agent-templates` 建立了"模板 → `ToolSwitches` → `allowlist()` →
`launch_tail()` 拼 `--tools` → argv 透传给 pi"的链路（见
`crates/agent-subsystem/src/rpc_io.rs`）。词汇表当时是二元的：pi 硬编码
内置工具 8 个 + 本应用注入工具 3 个。其 Risks 一节已记录缺口：pi 的
扩展工具（如 `codemode`）不会出现在模板模型里，除非显式加上。

pi 侧的事实（`dist/cli/args.js`、`docs/settings.md`、`docs/cli.md`）：

- `--tools` 纯名字列表是**整体替换**语义，且官方示例即
  `pi --tools read,bash,codemode,'mcp__radius__*'` —— `codemode` 是合法条目
- `codemode` 由内置扩展 `builtin:codemode` 注册，默认 inactive，
  被 `--tools` 点名即激活；不依赖 MCP
- `codemode` 不经本应用的注入工具 manifest，它不是桥注入的工具

## Goals / Non-Goals

**Goals:**

- 模板可按会话开关 `codemode`，随 `--tools` 允许列表生效
- 既有工作区配置文件无感兼容（缺字段 = 关闭）
- Default 模板行为与当前完全一致（codemode 关）
- 词汇表开第三类，为 `tool_search` 等后续扩展工具留位

**Non-Goals:**

- 不加 `tool_search`（无 MCP 时无用武之地，等 MCP 路线立项）
- 不做按模板的 `codemode.mode` / `inlineBudget` 设置（那是 pi settings，
  非启动旗标，模板只有工具开关这一层）
- 不动 `filter_injected_tools` 与注入 manifest
- 不动 MCP 相关的既有结论（pending-decisions 中的 future spike 不变）

## Decisions

### D1 — 词汇表开第三类 "pi 扩展工具"，而非并入"内置"

`ToolSwitches` 的三类来源语义不同：内置是 pi 核心硬编码、注入是本应用
桥带来、扩展是 pi 内置扩展注册。合并成两类会让"为什么 `codemode` 不在
`filter_injected_tools` 里"变得难解释。备选：直接塞进 `builtin_tool_names`
—— 拒绝，因为 `builtin_tool_names` 的输出被测试与注释当作"pi 内置 8 个"
断言，混入会破坏该契约的可读性。`tool_search` 是同类第二个成员，本次
留位不实现。

### D2 — `codemode: bool` 加 `#[serde(default)]`

与 `common_missive` 完全同构的先例（`contract/agent.rs` 已有注释说明）。
备选：迁移函数改写配置文件 —— 拒绝，spec 明确"首次保存才创建文件"，
读路径不应写文件。

### D3 — allowlist 中 `codemode` 排在内置之后、注入之前

`allowlist()` = 内置（稳定序）+ `codemode` + 注入（稳定序）。排序只影响
argv 字符串与测试断言，无功能影响；按"来源层级"排列最可读。

### D4 — 仅 codemode 开时走 `--tools codemode` 而非 `--no-builtin-tools`

`launch_tail` 现有分支是"allowlist 空 → `--no-builtin-tools`，否则
`--tools`"。codemode 单开时列表非空 → 走 `--tools codemode`，纯列表替换
语义已隐式关闭所有内置工具，语义正确且与 pi 官方示例一致。备选：为
"无内置但有扩展"单开一个 `--no-builtin-tools` + `--tools` 组合 —— 拒绝，
两个旗标并存语义未验证，纯列表已够。

### D5 — 面板三处机械扩展

`TOOL_LABELS`（11→12）、`tool_on`、`toggle_tool` 各加一个 `codemode`
分支。不引入通用反射式开关表 —— 现有 match 显式、可 grep，重构超出本
change 范围。

## Risks / Trade-offs

- **pi 上游改名/移除 `codemode` 扩展** → `--tools codemode` 成为无效条目，
  按纯列表替换语义可能静默禁用全部工具 → 缓解：allowlist 断言测试钉住
  argv 形态；pi 升级时跑 `bridge_injection` 契约测试即可发现
- **`codemode` 单开的会话只有脚本通道**，模型仍可正常对话（codemode 是
  附加声明工具，不替代内置）→ 无需缓解，语义即如此
- **词汇表第三类只有 1 个成员**，看起来为单个工具开一类有过度设计之嫌
  → 反面：不分类则 `tool_search` 到来时要再改一次契约；分类成本为零
  （纯命名）
- **面板开关数 12 项在窄行可能换行/拥挤** → 现有面板是纵向列表 + 测试
  文本，无布局约束问题；如需分组展示留待后续视觉调整

## Migration Plan

无数据迁移：`#[serde(default)]` 让旧配置直接加载为 codemode 关闭；不回写
配置文件。回滚 = 移除开关（旧代码读到多余字段会被 serde 忽略）。

## Open Questions

（无 —— 词汇表分类、默认值、allowlist 归组均已在探索中确认。）
