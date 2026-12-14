# Design

## Context

动机见 proposal.md - Why。现状约束：

- `MissiveInfo` / store `Missive` 是 11 字段 1:1 镜像，`content: String` 纯文本；
  SQLite 表已存老书信（v1 自由文本问/答）。
- `ask_user`（`src/vm/ask_tool.rs`）载荷 `{title, content}`，多题靠"正文里编号列"
  约定；回答走 detail-content 链详情答案框 → `record_answer`（`src/vm/answer.rs`）
  三步骨架 `Complete(Q) → Create(A, prev=Q) → Complete(A)`，送达 `[反馈 <id>] <文本>`。
- 会话路由真值 = 复合 `from.id`（`project_root + \x1f + name`，重建比较，宿主自造
  服务不解析）。
- 服务哲学：shape-only 校验在边沿、业务不变量由服务在存储侧拒绝（`ops.rs`）。

## Goals / Non-Goals

**Goals:**

- `type` 驱动的链详情分支渲染与作答表单；老数据零迁移兼容。
- type 与 content 的同构校验全仓一份（服务收口，渲染端复用）。
- 回答复用 v1 骨架与送达协议，链不变量（线性、前向状态）不动。

**Non-Goals:**

- 书信面板 / `missive-view` 的任何改动。
- 会话路由改造：复合 `from.id` 仍是路由真值，`from_session`/`to_session` 仅记录。
- 提问到达提注意（pending-decisions 挂账）、suggestions 升格为富对象、
  一 Ask 多答 / 重答（线性链 = 至多一 Ack，维持现状）。
- `context` 进 Ack 文本（明确不进）。

## Decisions

**D1 Content 可变形态 = TEXT 列存"裸文本 或 JSON 对象"，解释权归 `type`。**
`default` 永远按裸文本、不 JSON 解析；`ask_questions` 的 content = `{context?,
questions[]}` 对象。备选：JSON 列类型 / 独立内容表 / Rust 枚举列——都要求迁移或多
表 join；TEXT 单列让老数据天然落裸文本分支（spec: Older records without a type
are treated as default）。

**D2 type 词汇 = `ask_questions` / `ack_questions` / `default`，列值即枚举串。**
新列 `type TEXT NOT NULL DEFAULT 'default'`；v1 问/答书信本来就是自由文本，落
`default` 语义正确。备选：`kind` 命名——与 `ActorType` 的 `type` 字段语境撞车，
保持字段名 `type`（记录的"体裁"），列名不复用 Actor 的 type。

**D3 会话对字段仅记录。** `from_session`/`to_session` 可空 TEXT 列，创建时由宿主
填写（当前会话），不参与校验与路由——与 `solution`/`project` 的"仅记录"先例同款；
复合 `from.id` 路由不动。将来 notice/路由需要显式会话时再升格（挂账的接线点）。

**D4 内容 Schema 校验器住 `missive-service/src/content/` 共享子模块，服务收口。**
每 type 一个校验器（op-schema 风格：schema 文档与校验同源），服务 `create` 与内容
`update` 按 type 校验同构（spec: Content validates against its type）；detail-content
渲染端**复用同一模块**解析出渲染结构，解析失败按 spec 落 `default` 分支兜底。备选：
宿主侧校验、服务保持 content 不透明——被否：`type` 已是服务级字段，"type 与
content 同构"是数据完整性不变量，按仓哲学该服务在存储侧拒绝；渲染端另写解析会漂移。

**D5 工具载荷 = `{title, context?, questions[{index?, title, content, suggestions?}]}`。**
`index` 省略由宿主按位补 `"1","2",…`，仅是展示标签、不校验唯一性；`suggestions`
纯字符串数组（升格为对象是未来事，老数据落字符串分支）。`ToolSpec.parameters`
上结构化 schema，exec 校验 shape 级；语义完整性（每 item 有 title/content）走
D4 的校验器。

**D6 表单单一真值：自答框即答案，单选是预填器。** 点击 suggestion = 给该题
自答框赋值；没有独立的"radio 选中态"，互斥从状态机塌缩成一次赋值。校验/收集/
互斥收敛为同一处遍历字段（spec: The question form renders one answer group
per question / submits a complete answer set）。

**D7 回答记录逐字复用 v1 骨架。** `Complete(Ask) → Create(Ack, prev=Ask,
type=ack_questions, content=平铺文本) → Complete(Ack)`；平铺文本 = 逐题
`index title` 行 + 答案文本行（不含 context）。**答案 type 由问题 type
派生**（`ask_questions → ack_questions`、`default → default` 原文照存）——
submit 端口签名因此不用改（`record_answer` 拿到问题 type 即知答案形态）。
不变量免费继承：线性链 = 至多一 Ack，`PredecessorHasSuccessor` 等拒绝照旧。
送达协议不动（`[反馈 <id>]` 前缀 + 答案内容文本）。

**D8 渲染拆子模块，分支调度 + 兜底。** `view/missive/` 下 `default.rs` /
`ask_questions.rs` / `ack_questions.rs` 三个分支文件 + 按 `m.type` 的调度（未知
或解析失败 → `default`）；链成员间画分割线。VM 层 `ask_questions` 模块持表单
状态（逐题答案文本）、全答校验、组包提交——经既有 submit 端口出（端口签名从
"一段文本"不变，载荷变平铺文本）。

## Risks / Trade-offs

- [TEXT 列裸文本/JSON 二义] → 解释权归 `type`；`default` 不做 JSON 解析，无二义。
- [index 不唯一/乱序标签] → 仅展示标签、不作 key；平铺对账按 items 顺序，接受。
- [服务被内容形状耦合] → 校验集中在 `content/` 单模块，服务只认"过/不过 +
  点名字段"；新 type 在同一处加校验器。
- [表单状态易失（关 tab/刷新丢草稿）] → 与 v1 答案框同款现状；失败保留已填
  文本（spec 保证），关 tab 丢弃按既有 close 语义。
- [`MissiveInfo.content` 形态变化波及消费方（answer.rs、detail-content vm
  测试、debug 视图）] → 同一 change 内统一改造；消费方一律"按 type 解释"，
  裸文本路径等价旧行为。

## Migration Plan

- SQLite `ALTER TABLE ... ADD COLUMN` 三列（`type DEFAULT 'default'`、
  `from_session`/`to_session` 可空），启动时幂等执行；老行读出即 `default`
  裸文本，零数据迁移。
- 回退安全：旧二进制按列名读表，多出的列不感知；新二进制对老库同样成立。
