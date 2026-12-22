# Tasks

## 1. 契约模型：`ToolSwitches` 加 `codemode`

- [x] 1.1 在 `crates/core/src/contract/agent.rs` 的 `ToolSwitches` 新增
      `#[serde(default)] pub codemode: bool`（含 `Default::default` 归 false），
      验证：`cargo test -p core contract::agent` 中新增的 legacy 缺字段加载
      用例通过（无 `codemode` 字段的 JSON 反序列化成功且值为 false）
- [x] 1.2 在 `ToolSwitches` 增加第三类归组：`allowlist()` 输出顺序为
      内置（稳定序）→ `codemode` → 注入（稳定序），验证：
      `cargo test -p core` 中新增的 allowlist 顺序断言用例通过
- [x] 1.3 `default_template()` 中 `codemode: false`，验证：
      `cargo test -p core` 中 Default 配方断言（codemode 关闭）通过，
      既有 Default 用例不回归

## 2. 启动链路：allowlist → `--tools` argv

- [x] 2.1 在 `crates/agent-subsystem/tests/bridge_injection.rs` 新增用例：
      模板启用 `read`+`bash`+`codemode` → argv 的 `--tools` 恰为
      `read,bash,codemode`，验证：`cargo test -p agent-subsystem --test
      bridge_injection` 通过
- [x] 2.2 新增用例：仅 `codemode` 开、其余全关 → argv 含
      `--tools codemode` 且**不含** `--no-builtin-tools`（design D4），
      验证：同上命令通过
- [x] 2.3 新增用例：`codemode` 关时 `--tools` 列表无 `codemode` 条目，
      且 `filter_injected_tools` 行为不变（codemode 不进注入 manifest），
      验证：同上命令通过
- [x] 2.4 确认 `rpc_io.rs::launch_tail` 无需逻辑改动（仅在模块注释中补
      第三类说明），验证：`cargo test -p agent-subsystem` 全绿

## 3. 配置面板：第 12 个开关

- [x] 3.1 `crates/agent-subsystem/src/view/panel.rs` 三处机械扩展：
      `TOOL_LABELS` 加 `("codemode", "codemode")`（11→12）、`tool_on`
      与 `toggle_tool` 各加 `codemode` 分支，验证：
      `cargo test -p agent-subsystem` 中 panel 用例通过
- [x] 3.2 在 `crates/agent-subsystem/src/view/panel_tests.rs` 新增用例：
      表单切换 `codemode` 后提交的 `TemplateDraft.tools.codemode` 为 true，
      验证：同上命令通过

## 4. 集成验证

- [x] 4.1 全量 `cargo test` 通过，确认无既有用例因词汇表 11→12 回归
      （重点：`contract.rs` round-trip、`vm/mod.rs`、`panel_tests`），
      验证：`cargo test` 退出码 0
- [x] 4.2 `openspec validate add-codemode-tool-switch --strict` 通过，
      验证：命令退出码 0、无 warning

## Workflow follow-up

- 实现完成后离开 explore/规划阶段，按项目评审要求归档该 change。
