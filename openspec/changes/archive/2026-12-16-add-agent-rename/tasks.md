# Tasks

## 1. dialog Input 回执改型

- [x] 1.1 `crates/dialog/src/contract.rs`：`Answer::Input` 改为 `{ decision: InputDecision, value: Option<String> }`（新增 `InputDecision { Confirm, Cancel }`）；`DialogSpec::Input.default` 改名 `prefill`；`default_answer()` 对 Input 返回 `{ Cancel, None }`、Confirm 不变；同步更新 `vocabulary_shape_matches_minimal_set` / `reply_port_is_type_erased_closure` 与模块文档注释（D6 口径：取消/超时同路且不可区分，判决位可区分确认与取消）—— 验证：`cargo test -p dialog` 通过
- [x] 1.2 `crates/dialog/src/view/mod.rs`：`submit()` 发 `{ Confirm, Some(当前文本) }`；`cancel()` 经 `default_answer()` 对 Input 得 `{ Cancel, None }`；`ensure_input` 读 `prefill` 预填 —— 验证：`crates/dialog/src/view/tests.rs` 补断言「确定带 Confirm 判决与文本」「取消得 `{Cancel, None}` 且不回传预填文本」「prefill 仅预填」
- [x] 1.3 `src/view/dialog/overlay_tests.rs` 按新回执形状更新断言（提交 = `{Confirm, Some("fresh")}`、取消 = `{Cancel, None}`）—— 验证：`cargo test --bin balabala-agent-gui overlay` 通过

## 2. 会话显示名数据链

- [x] 2.1 `crates/contracts/src/shared.rs`：`SessionInfo` 增 `display_name: Option<String>` 与有效展示名纯函数（`label()`：trim 后非空优先否则回落 `name`）—— 验证：`cargo test -p contracts` 通过并覆盖有/无/空白显示名
- [x] 2.2 `crates/agent-service/src/service.rs`：`SessionHandle` 增 `display_name: Option<String>`（`insert_session` 初始 `None`），投影 `session_view` 带上；全仓补 `SessionInfo` 构造点的 `display_name: None`（编译器兜底）—— 验证：`cargo check --tests` 通过
- [x] 2.3 展示名冲刷：`core_query` 的 `AgentInfo.name` 与 `begin_close_confirm` 文案改用有效展示名；`workspace-service` 的 `AgentRow.name` 填 `SessionInfo::label()`；`src/vm/answer.rs` / `src/vm/handoff.rs` 的会话点名在有 `sessions_view` 时取 `label()`（找不到回落原分段）—— 验证：各 crate 既有测试全绿 + 新增断言改名后 `QueryAgents`/`AgentRow` 返回新名

## 3. 重命名动词与弹框回执

- [x] 3.1 `crates/agent-service/src/contract.rs`：`AgentMsg` 增 `BeginRename(SessionId)`；`crates/agent-service/src/service.rs`：`DlgKey` 增 `Rename(SessionId)`，新增 `begin_rename(id)`（查会话当前有效展示名 → `DialogSpec::Input { prefill }`，30s 超时，同键覆盖撤旧）—— 验证：单测断言 `begin_rename` 落一条 Show 且规格 prefill = 当前展示名、未知 id 不发框
- [x] 3.2 `on_dialog_fb` 增 `DlgKey::Rename(id)` 分支：`{Confirm, value}` → `core_rename(id, value)`（trim 非空写 `Some`，空/`None` 清回 `None`，未知 id 只留日志零动作）；`{Cancel, _}` 零动作；`core_rename` 改后 `publish()` 投影 —— 验证：单测覆盖改名发布、空确认清名、取消/超时不改状态、陈旧回执零动作

## 4. GUI 入口与命令链

- [x] 4.1 `crates/agent-service/src/vm/mod.rs`：`SessionsDomain` 增 `rename_prompt(id)` + `VmRename` 入站消息（tell 转发 `agent.tell(AgentMsg::BeginRename(id))`，服务缺位只记日志）—— 验证：单测/直断断言消息送达服务且缺位不 panic
- [x] 4.2 `crates/workspace-service`：`contract.rs` 增 `ACTION_AGENT_RENAME` 与 `agent_actions()`（单项「重命名…」，`ExecutedBy::View`）；`view/mod.rs` 为 `build_agent_row` 加 `.context_menu`（按声明项，点击发 `WorkspaceOverviewEvent::RenameAgent(id)`，不触发选中）；`view/mod.rs` 的 `WorkspaceOverviewEvent` 增 `RenameAgent(SessionId)` —— 验证：面板测试覆盖右键出现重命名项、点击发事件且 active 不变
- [x] 4.3 `src/app.rs`：`WorkspaceOverviewEvent::RenameAgent(id)` → `domains.sessions.rename_prompt(id)` —— 验证：`cargo check` 通过 + app 分派测试

## 5. 集成验证

- [x] 5.1 端到端测试（测试构建、无原生窗口）：触发 `RenameAgent` → `dialog_wake` 泵开 overlay（Input 预填当前展示名）→ 注入新文本并确认 → 泵关框 → 侧栏 `AgentRow` 与投影显示新名；再走一条取消路径断言显示名不变 —— 验证：测试通过且断言覆盖 dialog/agent-service/workspace 三段
- [x] 5.2 守卫回归：`cargo test` 全绿；`test-hermeticity` 的 grep 守卫不破；`openspec validate add-agent-rename` 通过（两条继承自既有主规格的长需求 WARNING 属预期）—— 验证：命令执行结果

## Workflow follow-up

- 实现完成、评审通过后 archive 本 change。
- Verify the archived result.
