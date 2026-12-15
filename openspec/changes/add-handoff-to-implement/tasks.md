# Tasks

## 1. 契约与体裁（missive-service）

- [ ] 1.1 `contract.rs`：`MissiveType` 增 `HandoffToImplement`（wire `handoff_to_implement`）+ `Display`/serde/JsonSchema 扩词，`content.rs`/`ops.rs` 平铺文本口径与 `default` 同列——验证：类型 round-trip、旧数据缺省 `default`、平铺 md 内容原样存取的单测通过
- [ ] 1.2 `contract.rs`：`missive_actions()` 改按行构造——恒附 `打开`；`handoff_to_implement` 且 `new` 再附 `转发`——验证：动作描述符条件在场/缺席的单测通过（含非 new 与非 handoff 行只有 `打开`）
- [ ] 1.3 store（`sqlite.rs`）：`handoff_to_implement` 落库/读回零 schema 改动确认——验证：存量 store 测试全绿 + 新增 handoff 记录持久化用例

## 2. handoff 工具（src/vm/ask_tool 域）

- [ ] 2.1 `handoff_to_implement` 的 `ToolSpec`（`{title, content}` 双参数、一句话描述、无 prompt 面）——验证：spec 形状单测（name/params/description 在场、无 guidelines）
- [ ] 2.2 执行器 `execute_handoff`：宿主身份后覆盖（from/from_session = 复合身份、to = `user:operator`、prev = None）、补填 `project = project_node_id(root)`、solution 不填、`OpCall{Create}` 落书信——验证：成功造且仅造一封（type/from/to/status/project 断言）、失败（服务不可达/超时）零记录且错误点名原因的单测通过
- [ ] 2.3 回合收束：成功报新书信 id + 交接语 + `terminate` 转 idle；失败不 terminate——验证：工具结果载荷与 terminate 旗标的单测通过

## 3. AgentService 查询（contract + service）

- [ ] 3.1 `contract.rs`：`AgentFilter { project: Option<String>, idle: Option<bool> }` + `QueryAgents` typed ask + `AgentInfo { id, name }` 载荷——验证：类型面编译 + serde/调试面单测
- [ ] 3.2 `service.rs`：registry 直答——project 重建比较（`project_node_id(project_root)` == filter）、idle = `Running && !busy`、返回 composite_id + name、读不扰动——验证：仅同 project 的 idle 会话命中（busy/Exited/他 project 排除）、查询零状态变化的单测通过

## 4. 转发交付流水线（src/vm/handoff.rs，与 answer.rs 并列）

- [ ] 4.1 `handoff_payload(id, content)` = `[交付 <id>]` + `\n` + 原文——验证：载荷形态单测
- [ ] 4.2 `deliver_first`：路由（复合身份重建比较）→ 存活闸（找不到/Exited = Dead）→ IDLE 二次闸（新鲜投影复查 + `IsIdle` 精查，`false`/`None`/超时 = Failed）→ outbox 注入——验证：三结局（Delivered/Failed/Dead）与"非 IDLE 零记录、不排队"的单测（stub sink，镜像 answer.rs 测试形态）通过
- [ ] 4.3 记录：`UpdateReq(H, to=目标)` → `Complete(H)`；`IllegalTransition` 容忍为已记；Dead 同记录 + 未送达红条（`AnswerNotices` 复用）——验证：成功流转（to 改写 + `new → PhaseDone`、无后继、无 finalize）、双投单记录、死路照记 + 红条点名的单测通过

## 5. 视图：转发入口与选择栏（missives 面板）

- [ ] 5.1 行菜单按描述符渲染 `打开` + `转发`（仅携带该描述符的行）——验证：菜单项与描述符同构的 UI 测试通过（handoff-new 行两项、其余一行一项）
- [ ] 5.2 `转发` 激活弹选择栏：候选 = `QueryAgents(project=H.project, idle)`，按 name 展示；空列表无创建入口——验证：候选列表正确、空列表弹层不出创建项的 UI 测试通过
- [ ] 5.3 选中即一次转发 dispatch（`{missive_id, agent_id}`）并收起弹层；失败后行仍 `new` 且 `转发` 仍可点——验证：单次 dispatch、失败可重试的 UI 测试通过

## 6. 链 viewer 分支（detail-content）

- [ ] 6.1 `handoff_to_implement` 成员不渲染回答面；正文落 `default` 渲染分支——验证：new handoff 链无回答面、正文照常渲染的视图测试通过

## 7. 集成验证

- [ ] 7.1 端到端：tool 造书信 → 面板行 `转发` → 选择栏选中 → 注入目标会话 → 书信 `PhaseDone` 且 to 改写——验证：跨面集成测试（或既有 e2e 挂点）通过
- [ ] 7.2 `openspec validate` 本 change 通过；`cargo test` 全绿

## Workflow follow-up

- 评审后 archive 本 change（sync specs 入主仓）。
