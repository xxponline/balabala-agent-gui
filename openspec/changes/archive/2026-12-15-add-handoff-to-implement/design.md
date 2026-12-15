# Design

## Context

既有机制决定了大部分形状（详见 proposal.md - Why）：

- 体裁与内容同构（missive-service contract D2）：`default` 裸文本、`ask_questions` 结构化 JSON、`ack_questions` 平铺文本；类型列为文本，旧数据落 `default`。
- `src/vm/ask_tool.rs` 是注入工具模板：`ToolSpec` + 执行上下文走 `OpCall{Create}` 落书信，宿主身份后覆盖；成功 `terminate` 转 idle。
- `src/vm/answer.rs` 是送达先行模板：路由（复合身份重建比较）→ 存活闸 → `AnswerOutbox` 取 `FeedbackSink`（生产 = `CommanderSink`，pi RPC `followUp` prompt 注入）→ 记录三连。三结局：Delivered / Failed（零记录可重试）/ Dead（照记 + 未送达红条）。
- 行动作描述符由服务随快照下传（`MissiveInfo.actions`，spec: menu items come from the descriptors the service attached）；今天恒为单条 `打开`。
- 会话投影 `SessionInfo`：`status: Starting|Running|Exited` + `busy: bool`；`IsIdle(id)` ask 是现成的逐会话 idle 查询（2s 超时，`None` = 不可答）。
- 节点 id 路径锚：`project_node_id(root)` / `solution_node_id(root)`；v1 中 solution path == project root。

## Goals / Non-Goals

**Goals:**
- `handoff_to_implement` 从工具调用到内容注入目标会话的全链路，行为锚定本 change 的 spec deltas。
- 交付语义与回答流同构（送达先行、记录第二、三结局），仅在"非 IDLE 不排队"一点上刻意分叉。
- 零新存储 schema：类型列文本扩词即可。

**Non-Goals:**
- 选择栏内创建新 agent（`+ agent`）、转发竞态加锁（claim 抢锁）、自动 finalize。
- 跨 project 转发（含跨 solution）；solution 维度过滤。（同 project 的 **worktree 已入范围** —— 见 D10）
- 向源会话回执"已交付"；handoff 结果汇报链。
- 链 viewer 内的转发入口（动作面只在面板行菜单）。

## Decisions

**D1 体裁与内容**：`MissiveType` 增 `HandoffToImplement`（wire `handoff_to_implement`）；content = 平铺 md 裸文本，与 `default` 同口径不作 schema 校验（delta: Content validates）。`Display`/serde/JsonSchema 同步扩词。

**D2 工具面**：`handoff_to_implement`，参数 `{title, content}`（CreateReq.title 必填，两个都收）；`ToolSpec` 一句话描述、`prompt_snippet`/`prompt_guidelines` 不做——调用由使用者 Skill 显式驱动（探索决策 #2）。工具声明照常注入每个会话（Skill 才有得调用）；命名遵守 agent-ask 的保留名拒绝规则。执行器仿 `execute_ask`：宿主身份后覆盖（`from` = 复合身份、`to = user:operator`、`from_session` = 复合身份、`prev = None`），成功报新书信 id + 交接语 + `terminate`（探索决策 #10）。

**D3 project 补填**：执行器补填 `project = project_scope(tree, &ctx.root).project`（**属主归一** —— change 后续决议：wt 会话造的 handoff 也记**属主 project 节点 id**，而不是 `project://<wt路径>`；树缺位 / 根不在树里 → 退回 `project_node_id(&ctx.root)` 现口径），`solution` 不填（探索决策 #5；v1 同目录，solution 条件省略）。

**接树方式（晚绑定归属解析口）**：bootstrap 建好 workspace 域后把 `owner: Fn(&Path) -> Option<String>` 装进共享槽，工厂 → `spawn_pi_session` → `AskContext` 逐层携带；执行器同步读 workspace 域快照（arc-swap 无锁读，零阻塞、零新 ask）。不动 bootstrap 依赖序（agent 工厂先于 workspace 域），测试可用现成 `set_tree_view_for_test` 注入同一棵树。

**D4 QueryAgents**：agent-service 新增 typed ask（kameo `Message` 落 `service`，载荷落 `contract`）：`QueryAgents(AgentFilter)`，`AgentFilter { project: Option<String>, worktrees: Vec<PathBuf>, idle: Option<bool> }`——filter 形态可携带、当前只消费 project + worktrees + idle。registry 直答（读内存行，零 RPC 零探针）：root 匹配 = `project_node_id(&s.project_root) == filter.project` **或** `s.project_root ∈ filter.worktrees`（逐字路径比较，与 `agent_rows_for` / `worktree_gate` 同纪律；两者皆空 = 不按 root 过滤）；idle 匹配 = `status == Running && !busy`（探索决策 #7）。**归属解析在调用方**（服务没有树）：宿主查询前用 `project_scope(tree, parse_project_node(H.project))` 得 scope，解析不到 → 退回精确 project 匹配。返回 `Vec<AgentInfo { id: composite_id(root, name), name: SessionInfo::name }>`——`id` 即路由/outbox 词汇，选中即可注入。

**D5 转发交付流水线**（新模块 `src/vm/handoff.rs`，与 `answer.rs` 并列）：`deliver_first` 顺序——链读/快照取 H → 路由目标（composite 重建比较）→ 存活闸（找不到/Exited = **Dead**）→ **IDLE 二次闸**（探索决策 #8/#9）：新鲜投影复查 `Running && !busy` + `IsIdle` RPC 精查，`false`/`None`/超时一律折 **Failed**（零记录、H 留 `new` 可重试，**不** followUp 排队）→ outbox 取通道注入 `handoff_payload(id, content)` = `[交付 <id>]` + `\n` + content 原文（镜像 `feedback_payload` 形态，无引导语）。通道缺失/注入失败 = **Failed** 同上。

**D6 记录形态**（探索决策 #9）：Delivered/Dead 记录 = `UpdateReq(H, to = 目标复合身份)` → `Complete(H)`（`new → PhaseDone`），**不建后继书信**、**不 finalize**（探索决策 #12）。先改 `to` 后 `Complete`：状态机是终步，`Complete` 撞 `IllegalTransition` = 对方已记（双投容忍，delta: Racing forwards），`UpdateReq` 重复改写同值无害。`to_session` 不动（UpdateReq 无此字段；身份由 `to` 承载，会话对本就仅记录）。Dead 分支同记录 + 未送达红条点名会话（`AnswerNotices` 传送带复用）。

**D7 动作描述符**：`missive_actions()` 常量改为按行构造：恒附 `打开`；`missive_type == HandoffToImplement && status == New` 再附 `转发`（label 服务持有、view-executed）。随快照下传不变，菜单零往返（delta: Published missive rows）。

**D8 选择栏**：面板行菜单激活 `转发` → 弹选择栏（复用右键菜单同款 popup 机制）：候选 = `QueryAgents`（`scope = project_scope(H.project)`、`idle = true`），按 `name` 展示；空列表就空列表、无创建入口（探索决策 #13）。选中即一次转发 dispatch（`{missive_id, agent_id}` 进流水线），视图不自行送达/记录；行状态随快照回来（delta: missive-view）。

**D9 链 viewer**：`handoff_to_implement` 成员不渲染回答面（delta: detail-content）；正文渲染零改动——无专属渲染分支，自动落 `default` 分支（raw text as markdown）。

**D10 同 project 跨 worktree 候选（操作者决议，后续增补）**：转发目标必须包含**同 project 不同 worktree** 下的 idle 会话。两侧分工：
- **创建侧（键归一）**：handoff 的 `project` 记**属主 project 节点 id**（D3）—— 语义 "belongs to project P" 对 worktree 会话也成立；
- **查询侧（装集）**：worktree↔project 这条边只活在树里，`AgentFilter` 必须携带该 project 的 worktree 路径集（D4），服务多一个 OR 分支；
- **解析函数单源**：`workspace_service::contract::project_scope(tree, root) -> Option<{project, worktrees}>` —— 纯函数零 IO（`worktree_gate` 同纪律：逐字路径比较，比较键由调用方传入），同时接受**根路径**与**该 project 下的 worktree 路径**两种入参；
- **存量不管**（决议）：不写迁移；查询侧 scope 两种键都能解，旧 `project://<wt>` 行自然被归到属主 project；
- **树缺位兜底**：创建退回 `project_node_id(root)`、查询退回精确 project 匹配 —— 候选可能为空，**不静默扩范围**。

## Risks / Trade-offs

- [探测与注入之间的窗口：目标可能刚好转 busy，`followUp` 会把它排队] → 排队面被压到最小（探测在注入前一拍）；spec 只禁"已知非 IDLE 硬塞"，窗口内排队按重复送达同级容忍。
- [双投：两个转发同时过闸] → spec 明示容忍重复注入、`Complete` 状态机拒第二笔记录；`UpdateReq` 幂等（同值改写）。
- [`IsIdle` 探测 2s 超时拖转发手感] → 探测只对**选中的一个**目标发生，选择栏数据源纯投影（O(n) 内存过滤），无 N 个探针。
- [旧书信 `project` 为 Null（ask_user 现状）] → 转发只出现在 handoff 行，handoff 一律补填 project；Null 过滤结果为空列表，行为成立。
- [composite id 是不透明串，改名/迁移会失配] → 与 answer.rs 既有路由同风险同缓解（重建比较、陈旧条目出不了投影把关）。
- [树未加载 / 根不在树里（新建工作区、游离 worktree）→ 归属解析不到] → 创建退回 `project_node_id(root)` 现口径、查询退回精确 project 匹配：**候选可能为空，但不静默扩大范围**（D10 兜底面）。

## Migration Plan

类型列为文本、serde 缺省 `default`：旧数据零迁移；回滚 = 撤工具与 UI 入口，存量 `handoff_to_implement` 行按无专属分支渲染兜底（`default`），不坏读写。工具名走既有保留名拒绝面，冲突即拒注入并留日志，不阻塞会话启动。

`project` 字段口径变更（D10，**不写迁移、不管存量**）：新 handoff 记属主 project 节点 id；存量 `project://<wt>` 行由查询侧 `project_scope` 自然归到属主 project（两种键同解），其余读者（视图按 spec 本就不消费 project）零影响。
