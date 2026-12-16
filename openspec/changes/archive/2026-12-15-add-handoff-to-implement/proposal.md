# Proposal

## Why

Agent 之间没有工作交接的正门：一个 agent 想把"实现某块工作"移交出去，今天只能靠操作者读会话输出、手工开新会话复述任务。书信是既有的 durable 叙事载体，缺的只是一种"交接"体裁与它的转发闭环——由操作者选定目标 agent，把任务书正文注入过去。

## What Changes

- `MissiveType` 增加 `handoff_to_implement`（wire `handoff_to_implement`）：content 为平铺 md 裸文本（与 `default` 同解析口径）。
- 新增注入工具 `handoff_to_implement`（参数 `{title, content}`，极简描述、无 prompt 面调教）：创建一封 `handoff_to_implement` 书信（`from` = 调用会话复合身份，`to = user:operator`，`status = new`，无前驱，补填 `project`），调用成功即结束回合转 IDLE。工具声明仍注入每个会话；调用由使用者的 Skill 在项目工作流中显式驱动，不靠模型自发。
- `MissiveInfo` 行的动作描述符：`handoff_to_implement` 且 `new` 的行在既有 `打开` 之外附加 `转发`（view-executed，随快照下传）。
- `AgentService` 增加查询接口：按 project（节点 id）+ idle（`Running && !busy`）过滤，返回匹配会话的复合标识 + 展示名（转发选择栏数据源）。
- 书信面板：`转发` 菜单项弹出 Agent 选择栏（候选 = 同 project 且 idle 的会话），选定即提交转发。
- 转发交付（送达先行、记录第二，与回答流同构）：交付前二次探测目标 IDLE，非 IDLE 即交付失败；成功注入 `[交付 <书信id>]` + 正文原文，然后只流转原书信（`to` 改写为目标 agent、`new → PhaseDone`），不建新书信、不自动收口；注入失败/通道缺失/非 IDLE = 零记录可重试；目标已死 = 照记 + 未送达红条。
- 链 viewer：`handoff_to_implement` 成员不渲染回答面（动作面在面板的 `转发`）。

## Capabilities

### New Capabilities
- `agent-handoff`: 工作交接闭环——`handoff_to_implement` 工具与书信创建语义、回合收束、转发的送达先行/记录第二（含交付时 IDLE 二次闸、失败与死路分支、容忍重复送达）。

### Modified Capabilities
- `missive-service`: 体裁词汇增加 `handoff_to_implement`（平铺文本、不作 schema 校验）；`handoff_to_implement` 且 `new` 的发布行附加 `转发` 动作描述符。
- `agent-service`: 增加按 project + idle 的会话查询（返回复合标识 + 展示名）。
- `missive-view`: 右键菜单出现 `转发` 项（来自服务描述符）；激活弹出 Agent 选择栏并提交转发。
- `detail-content`: 链 viewer 的回答面分支——`handoff_to_implement` 成员不渲染回答面。

## Impact

- `crates/missive-service`: `contract.rs`（MissiveType / 动作描述符）、`content.rs`、`ops.rs`、store（类型列）。
- `src/vm/ask_tool.rs`（或同址新模块）: 工具 spec + 执行器（造书信、补填 project、terminate 转 idle）。
- `crates/agent-service`: `contract.rs`（查询载荷）、`service.rs`（registry 直答）。
- `src/vm/answer.rs` 同域扩展（或并列模块）: 转发交付流水线（IDLE 二次探测、`[交付]` 注入、流转/红条）。
- `src/view/shell`（missives 面板）: `转发` 菜单行为 + Agent 选择栏弹层。
- `crates/detail-content`: 回答面分支（`handoff_to_implement` 无回答面）。
- 无存储 schema 破坏：类型列为文本，旧数据仍落 `default`。
