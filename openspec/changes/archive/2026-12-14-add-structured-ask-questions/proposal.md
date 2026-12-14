# Proposal

## Why

`ask_user` 的多题提问今天只是"正文里编号列出"的约定，结构信息（子问题、可选答案）全靠
自然语言承载：渲染是纯文本，操作者作答只能自由打字，agent 收回的答案也没有结构可言。
把问题升格为结构化数据后，链详情可以按题渲染单选/自答表单、一次点击预填答案，作答体验
和答案对账质量都上一个台阶——这是 `add-agent-ask-tool` 落地时就预见的下一步。

## What Changes

- `MissiveInfo` 增加 `type`（`ask_questions` / `ack_questions` / `default`）与
  `from_session` / `to_session`（可选，**仅记录**，不参与校验与路由，与复合 `from.id`
  并存）；老数据一律落 `default`。
- `content` 从纯文本变为可变形态：裸文本（默认，直接按 md 渲染）或 JSON 对象
  （`ask_questions` 的 `{context?, questions[]}`）；按 type 配独立 Schema 校验器，
  服务 `create` 时校验 type 与内容同构。
- `ask_user` 工具载荷升级：`{title, context?, questions[{index?, title, content, suggestions?}]}`
  （index 省略按位补编号，suggestions 为纯字符串数组）；`context` 可选，是题组共享背景。
- detail-content 链详情按 `type` 分支渲染（每分支一个子模块 + `default` 兜底 = 现状
  裸文本 md 渲染），链成员之间画分割线：
  - `ask_questions` 分支：每题渲染 [index][title] + context 段 + md 正文 +
    suggestions 单选 + 自答多行框；**单选即预填自答框**（自答框是唯一真值），
    Answer 按钮提交前校验全部自答框非空。
  - `ack_questions` 分支：平铺 Q/A 文本按 md 渲染。
- 作答复用 v1 骨架：`Complete(Ask)` → `Create(Ack, prev=Ask)` → `Complete(Ack)`；
  Ack content = 平铺文本（[index][title] + [answer] 逐题），**不含** context；
  送达协议 `[反馈 <书信id>] <Ack 平铺文本>` 不变。
- 书信面板（missive-view）与行渲染**不动**。

## Capabilities

### New Capabilities

（无）

### Modified Capabilities

- `agent-ask`: `ask_user` 工具载荷从 `{title, content}` 自由文本升级为结构化问题数组；
  回答记录为 `ack_questions` 类型后继书信（平铺 Q/A 文本），反馈送达文随之变为对账单文本。
- `missive-service`: 书信记录形状增加 `type` 与会话对字段、`content` 变为按 type
  解释的可变形态；新增按 type 的内容 Schema 校验不变量。
- `detail-content`: 链详情从统一正文渲染变为按 `type` 分支渲染（含表单交互分支），
  链成员间加分割线；回答入口从单一自由文本框扩展为结构化表单提交（单飞语义复用）。

## Impact

- `crates/missive-service`: `contract.rs`（MissiveInfo/请求形状）、`store/`（新列
  `type`/`from_session`/`to_session`，content 保持 TEXT 列存 JSON/裸文本）、新增
  `content` 校验子模块、`service/` create 路径接校验。
- `src/vm/ask_tool.rs`: 工具 schema、载荷校验、AskQuestions 组包。
- `src/vm/answer.rs`: `record_answer` 组 Ack（平铺文本、type 位）；复用三步骨架。
- `crates/detail-content`: `view/missive/` 按 type 拆子模块（default/ask/ack）+
  分割线；`vm/` 增 ask_questions 模块（表单状态、校验、组包提交）。
- 不动: 书信面板 / missive-view spec、会话路由（复合身份照旧）、送达协议、
  链不变量（线性、前向状态）。
- 兼容: 老 DB 行落 `default` 裸文本分支；v1 问/答书信渲染不变。
