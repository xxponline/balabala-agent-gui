# Tasks

## 1. 契约与存储（missive-service）

- [x] 1.1 store 层加三列并扩记录字段：`type TEXT NOT NULL DEFAULT 'default'`、`from_session`/`to_session` 可空，`Missive`/`NewMissive`/`MissivePatch` 同步；sqlite 测试验证 type/会话对 round-trip、老库 ALTER 幂等、无 type 行读作 `default`（`cargo test -p missive-service` 覆盖）
- [x] 1.2 契约面字段同步：`MissiveInfo`/`CreateReq` 增 type 与会话对字段（`UpdateReq` 不进 type），`From<Missive>` 映射与契约面测试（链回执全字段）更新；`cargo test -p missive-service` 全绿
- [x] 1.3 新增 `content` 校验子模块：每 type 一个校验器（`ask_questions` = `{context?, questions[]}` 且各 item 有 title/content；`ack_questions` = 平铺对账至少一对；`default` 不校验），schema 文档与校验同源；单元测试覆盖通过/拒绝/点名字段
- [x] 1.4 服务写路径收口：`create` 与内容 `update` 按 type 校验同构，失败显式错误点名违规处且不落库；service 测试对应 spec 三场景（合法 payload 收、非法拒、update 拒）全绿

## 2. 工具与记录（root crate）

- [x] 2.1 `ask_user` 载荷升级：`ToolSpec.parameters` 结构化（`title, context?, questions[{index?, title, content, suggestions?}]`），exec shape 校验 + `index` 省略按位补号，组包 type=`ask_questions` + content JSON + 会话对字段；prompt guidance 从"正文编号列出"改写为问题数组；`cargo test --bin balabala-agent-gui ask_tool` 验证 schema 字段、坏载荷点名、补号
- [x] 2.2 `record_answer` 升级：答案 type 由问题 type 派生（`ask_questions → ack_questions`、`default → default` 原文照存），ack 平铺文本逐题 index+title+答案、不含 context，送达文即答案内容；answer.rs 测试验 Q→A 链、平铺断言与 default 路径

## 3. 链详情分支渲染（detail-content）

- [x] 3.1 渲染调度拆分：按 `m.type` 分支（`default.rs`/`ask_questions.rs`/`ack_questions.rs` 子模块），未知 type 与解析失败落 `default` 兜底（裸文本按 md 渲染），链成员间画分割线；view 测试验分支命中、兜底、分割线
- [x] 3.2 `ask_questions` 表单渲染：context（若有）一次渲染于题前，逐题 [index][title] + md 正文 + suggestions 单选预设 + 多行自答框；点预设即用其文本覆盖自答框、再编辑以框内文本为准（单一真值）；view 测试验预设覆盖与编辑后为准
- [x] 3.3 vm 增 `ask_questions` 模块：逐题答案状态、全答校验（有空题则不派发并点名）、组平铺对账文本经既有 submit 端口单飞提交、失败保留已填文本；vm 测试验校验拦截、组包内容、单飞与失败保留

## 4. 集成回归

- [x] 4.1 端到端：造 `ask_questions` 书信 → 链详情表单作答 → `Complete→Create→Complete` 落 Ack、链刷新现对账文本、旧 `default` 问题答案框路径照旧（复用 answer.rs e2e 装置）；e2e 测试全绿
- [x] 4.2 全量回归：`cargo test --workspace` 全绿且 `cargo clippy --workspace --all-targets` 对照本次改动文件零新警告

## Workflow follow-up

- Review 后归档本 change（归档即同步 agent-ask / missive-service / detail-content 三张主 spec）。
