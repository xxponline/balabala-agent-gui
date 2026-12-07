# Design

## Context

见 proposal.md — Why（workspace/solution 混血 + 命名与数据边界倒置）。
本文记录探索会话的决策（P1/P2、T1–T5）与施工口径。

当前形态的关键事实：

- 打开链路 = `WorkspaceVM.LoadState`（主线程 Entity）驱动 solution-service
  的 corr 台账（`pending_loads`/`load_results`），泵三臂（重试/拉取/超时）
  在 `app.rs::advance_open`；`SolutionVM` 是 corr 台账的宿主。
- 删 worktree 的会话前置门在 `app.rs::invoke_solution_action`（shell 查
  SessionsVM 投影再放行）；侧栏 solution+session join 在
  `solution_overview::snapshot`（view 里做数据拼装）。
- `src/workspace/{history,store}.rs` 装 app 级数据（历史/legacy）却挂
  workspace 名；`launcher/model.rs` 操作根内持久化（marker 预检/创建写根）。
- asset/lua/cpp/missive 四域已按 "一个域 = service/vm/view 三块 +
  contract.rs" 模板迁 kameo；vml 对它们只是再导出壳。

## Goals / Non-Goals

**Goals:**

- workspace 域三层归位：workspace-service（服务）/ WorkspaceVM（VM）/
  workspace-overview（view）；launcher 独立区内部同纪律。
- 业务判决出 shell：删 worktree 会话门、清场关会话迁入 VM。
- 数据按边界归位（P2）；spec 六份归位（T3-C）。
- **行为零变化**：全仓测试断言零改写。

**Non-Goals:**

- 不迁 kameo（打开编排合一、LoadState/corr 台账蒸发 = change
  `workspace-kameo-migration`）。
- 不动 agent-service / SessionsVM 内部（attach/焦点/终端链路一字不动）。
- 不做 pi-N 命名语义归位（随 agent/sessions 票）。
- 不定 asset 注册/书信绑定的命令归属（change 2 再议）。

## Decisions

**P1（用户裁示）VM 间交往纪律。** VM 间只允许轻量、通知性调用，禁止长链
通信。已成文 `view-model` → "View-models contact each other only through
lightweight notifications"。推论：树投影聚合只能"各自订阅 agent-service"，
不能一 VM 拉数据喂另一 VM。

**P2（用户裁示）数据边界。** workspace 数据边界 = 一个独立 workspace 根 +
其包含的持久化集。A 类（marker/solutions/worktree）归 workspace 域；
B 类（MRU 历史、legacy 源，住用户数据目录/app 根）归 launcher 区，
**不进 workspace-service、不进 WorkspaceVM**。历史判决
（MRU 排序/去重/封顶）变纯函数 `history::push_mru`；commit 链写历史由
shell 调 B 类纯函数（与今日 `History::save_recent_at` 同形）。

**T1 VM 层双关联、服务层零关联。** WorkspaceVM 同时关联 workspace-service
与 agent-service；workspace-service 对 agent-service **零感知**。
- B1 删 worktree 会话门：从 shell 迁入 WorkspaceVM 前置检查（VM 手里有
  树镜像 + 会话投影，数据齐备）。**D3 路线 A 保留**（会话门 VM 侧 +
  git 干净门服务侧，两门各司其职）——方案"服务间 ask"被否（会翻 D3 且
  引入服务边）。竞态窗口与今日等宽，spec 零改动。
- B2 清场关会话：WorkspaceVM 直调 agent-service（用户裁示）。
- B2.5 create-session root 校验：不做（root 来自树行身份，已信）。

**T2 甲 双订阅。** WorkspaceVM 与 SessionsVM 各自订阅 agent-service 投影；
SessionsVM 瘦身为终端域（attach/焦点/控制回执），树投影归 WorkspaceVM。
否"SessionsVM 拉数据喂 WorkspaceVM"（P1 禁长链）与"合进一个大会话域 VM"
（主动扩大最脆域的接触面）。双份 SessionView 内存可忽略；两份各自过
16ms wake 门，时差 ≤16ms 不构成行为变化。

**T3-C spec 按行为归位。** 六份布局见 proposal Capabilities。细节：
- `workspace-management` 解体 3+3（后端 3 条 → workspace-service，流程
  3 条 → launcher）；与 launcher 既有预检条款去重合并。
- agent-shell 9 条树行条款平移 workspace-overview（原文一字不动）。
- `view-model-layer` 更名 `view-model`：VM 结构将消亡（VM 直挂总线），
  纪律归于角色；措辞修正 2 条（"层"→"角色"、单写者双形态 —— 同时消解
  GUI 三域 spec 豁免挂账）+ 新增 P1 条款。
- **勘探发现的既有漂移**：wm `Legacy .workspaces.json migration` 的
  file_tree 补拷条款已随 file-filter-prune D9 退役（store.rs 模块注记
  为证），原文陈旧；迁入 launcher 时按现状收录，不含已退役条款。

**T4 乙 两票刀口。** change 1（本票）= 结构合并，验收"断言零改写"
（introduce-view-model-layer 先例）；change 2 = kameo 迁移，套 asset
模板（第 5 次）。两触的代码是"LoadState 搬家一次、删除一次"——平移不重写。
否一票全做（体量 = clean-batch ×2，四类异质工作混 review）。

**T5 launcher 独立区 + LauncherVM。** launcher 不并入 workspace-overview
（启动门、独立窗口、交棒即亡），但内部服从三层纪律：
view → LauncherVM → 纯函数。LauncherVM 只持 B 类数据（历史显示副本、
预检错误文案、创建确认态），**不挂总线**（服务未起）；fs 由内部壳层调
纯函数后作命令参数回灌。否"现状 + spec 记豁免"（永久豁免口子违背
D25 "grep 可审计"的初衷）。

> **取代关系（实施期补记，用户拍板）**：本条**取代已归档 D17 的
> 「替代一（建 LauncherVM）……否决」**。D17 否决的理由是"立 VM 须给
> view-model 能力补一条 VM 不必挂总线的例外，等于让原则为特例让路"；
> 本 change 把该例外**写成 delta 明文条款**（"不挂总线、不享有任何豁免
> 通道"），例外从隐性破例变为成文规定，D17 担心的"原则被悄悄让路"
> 并未发生。**D17 的实际产出继续有效**：磁盘调用抽纯函数（1-2/2-1 已
> 落地并强化），渲染体内零 I/O —— 新增的只是把 view 自持的**数据显示**
> 状态移入不挂总线的 LauncherVM。主 spec 四区条款的"Launcher 也 SHALL
> NOT 属于模型区"随本 change delta（view-model-layer REMOVED /
> view-model ADDED）一并改写。

**lifecycle 纯函数落点（方案 C，实施期定）。** marker 预检/创建的数据语义
（`launcher/model.rs` 的 precheck/create/`Choice`）与
`project_model/files.rs` 的两文件契约实现，迁 workspace-service crate 的
`lifecycle` 纯函数模块（loader/valid_checker 同形：服务未起也可调）。
依赖方向是硬约束：workspace-service 不能反向依赖主 crate，主 crate 也不
直连服务 crate（D2，唯一通道 `view_model_layer::types` 门面），所以实现
只能单向落地 workspace 侧；`project_model::files` 与 `launcher::model` 各
留 re-export 缝，调用点与 spec `project-model` 零改动。原计划的
"lifecycle 调 project_model 不复制" 字面不可行（会成环），改为
"**实现迁入 lifecycle、缝保留、全仓不复制**"。launcher 流程合同（预检失败就地报错/缺失确认）留 launcher spec。

**VM 直挂总线的终局注记。** vml crate 随阶段 4 消亡（Root/InboundBatch/
泵分发死）；共享小件（16ms watcher、push_notice）沉淀为 shell helper，
不复活"层"。R1 执法从 crate 边界退到角色边界（主 crate 只持不透明句柄，
SinkRef 先例）。

## Risks / Trade-offs

- [双订阅两份投影 16ms 相位差] → 与今日多面板不同拍等价；不引入跨 VM 同步
  硬化（那会违反 P1）。
- [B1 门竞态窗口（门查完到 git 执行完之间新开会话）] → 与今日等宽；spec
  场景只覆盖 invoke 时点，行为契约不变。
- [断言零改写承诺被搬家破坏] → 搬家全部机械平移（含测试）；跑全仓测试
  逐条 diff，改写断言即回退该处方案。
- [launcher 重构面（model.rs 拆数据/流程）] → model.rs 仅 ~130 行 + 5-6
  测试；precheck/create 语义平移进 lifecycle，launcher 测试随迁不断言。
- [spec 平移量大（~30 条搬家）] → 全部原文平移 + REMOVED 侧 Migration
  指路（rename-tickets-to-missive 先例）；validate 已过（3 条长文本 WARNING
  为既有文风，零行为变化不改写）。

## Migration Plan

1. change 1（本票）：结构合并 + spec 归位，行为零变化，全绿落地。
2. change 2 `workspace-kameo-migration`（另立）：workspace 域整对迁
   kameo，probe+load 合一成 `open(path)` 单 ask（actor 持 5s 截止、
   代际守卫取代 epoch），LoadState/corr 台账/InboundBatch.solution 桶蒸发；
   顺带裁 asset 注册/书信绑定命令归属。
3. 阶段 3 第二笔 `agent/sessions`（另立）：pi-N 命名语义归位、attach/焦点
   迁移；阶段 4 删 Router 大杂烩、vml crate 消亡。

回滚：change 1 纯结构平移，revert 即回原状（无数据迁移、无持久化格式
变化）。

## Open Questions

- pi-N 命名语义（per-project/per-worktree 计数）归属 agent 域后，
  workspace-overview 的创建需求是否拆"渲染半边/语义半边"——随
  agent/sessions 票一并裁，不影响本票。
- asset 注册/书信绑定的命令归属（shell 同步点保留 vs 归 WorkspaceVM
  统一发）——change 2 与 kameo 迁移一并裁。
