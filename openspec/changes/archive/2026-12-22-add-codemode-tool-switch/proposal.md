# Proposal: add-codemode-tool-switch

## Why

模板的工具开关词汇表只覆盖 pi 的 8 个内置硬编码工具与 3 个本应用注入工具，
缺少 pi 内置扩展注册的工具。`codemode`（脚本化批调工具）已由 pi 官方
`--tools` 纯名字列表支持，但模板模型没有这一项，导致任何模板都无法启动
带 codemode 的会话 —— 而这正是 `add-agent-templates` 设计文档 Risks 中
已记录的已知缺口。

## What Changes

- `ToolSwitches` 新增 `codemode` 布尔开关，带 `#[serde(default)]` 使既有
  `.balabala.agent.json` 配置无感加载（默认关闭，行为不变）
- 工具开关词汇表从二元分类（内置 8 + 注入 3）扩为三类，新增第三类
  "pi 扩展工具"，`codemode` 为该类首个成员；`tool_search` 留位但本次不加
- `allowlist()` 将 `codemode` 纳入 `--tools` 允许列表，随启动尾部透传给 pi
- Agent Templates 配置面板增加 `codemode` 开关行（11 → 12 项）
- Default 模板的 `codemode` 为关闭，保持既有启动行为
- 更新 `agent-templates` 规格的词汇表、Default 配方、allowlist 三处需求

不改 `filter_injected_tools`：codemode 是 pi 自带扩展工具，不经本应用的
注入工具 manifest。

## Capabilities

### New Capabilities

（无）

### Modified Capabilities

- `agent-templates`: 工具开关词汇表新增第三类 "pi 扩展工具" 及 `codemode`
  成员（含 serde 兼容与 Default 关闭）；`--tools` 允许列表需求扩展到
  codemode；配置面板开关清单 11 → 12

## Impact

- 代码：`crates/core/src/contract/agent.rs`（`ToolSwitches` / `allowlist` /
  `default_template`）、`crates/agent-subsystem/src/view/panel.rs`
  （`TOOL_LABELS` / `tool_on` / `toggle_tool`）、`crates/agent-subsystem/src/rpc_io.rs`
  （仅注释，逻辑不变）
- 测试：contract serde round-trip、`tests/bridge_injection.rs` allowlist
  断言、`view/panel_tests.rs`
- 规格：`openspec/specs/agent-templates/spec.md` 三处需求文本
- 配置兼容：既有工作区 `.balabala.agent.json` 不迁移、不回写，缺字段按
  关闭加载
- 依赖：无新增；依赖 pi CLI 对 `--tools codemode` 的既有支持（官方帮助
  示例 `pi --tools read,bash,codemode,...`）
