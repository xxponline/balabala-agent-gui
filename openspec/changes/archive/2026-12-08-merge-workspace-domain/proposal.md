# Proposal

## Why

workspace 与 solution 实为一个域的混血：打开链路（probe → load → commit）横跨两域、
删 worktree 的会话门在 shell 查另一个域的投影、侧栏树的 solution+session join 在 view
里做。且命名与数据边界倒置——`src/workspace/` 装的是 app 级历史（边界外），
`launcher/model.rs` 操作的是工作区根内持久化（边界内）。按数据边界（workspace 根 +
根内持久化集）归位并统一为 workspace-service / WorkspaceVM / workspace-overview 三层，
是 actor 迁移阶段 3 的地基：上一笔挂账 "solution/workspace 混血劈分" 的两难
（一域两执行流 vs 编排搬 SolutionVM）由"拆界不如抹界"消解。

## What Changes

- **workspace-service crate**：`solution-service` 整体并入（solutions 解析/树快照/
  动作/git/worktree）+ workspace 生命周期 A 类纯函数（marker 预检/创建写根，自
  `launcher/model.rs` 迁出数据语义，`loader`/`valid_checker` 纯函数同形）。
- **WorkspaceVM 合并 SolutionVM**（树镜像/仓徽标/表单乐观态）；B 类数据出列
  （历史/legacy 归 launcher 区，`push_history` 判决变纯函数）。
- **workspace-overview 视图层成立**：左槽树 + add-solution 表单（`solution_overview`
  更名重组）；launcher 保持独立模块，内部改为 LauncherVM + 纯函数 store。
- **VM 拓扑**：WorkspaceVM 双关联（workspace-service + agent-service 订阅/命令）；
  删 worktree 的会话前置门从 shell 迁入 WorkspaceVM（D3 路线 A 保持）；工作区落定
  清场关会话由 VM 直调 agent-service；**服务间零边**。VM 间只允许轻量通知性调用。
- **spec 六份归位**（行为合同文字平移，零行为变化）：`workspace-service` /
  `workspace-overview` 新建；`solution-service` / `workspace-management` 退役
  （后者按数据边界 3+3 分流）；`agent-shell` 瘦身 9 条树行条款；`launcher` 吸收流程
  条款并去重；`view-model-layer` 更名 `view-model` + 三条纪律措辞。
- **本 change 行为零变化**（验收：全仓断言零改写）；kameo 迁移（打开编排合一、
  LoadState/corr 台账蒸发）另立 change `workspace-kameo-migration`。

## Capabilities

### New Capabilities

- `workspace-service`: workspace 域服务面 —— solutions/project/git/worktree 全功能
  （自 `solution-service` 平移）+ workspace 生命周期持久化契约（创建写身份/solutions
  文件、数据住工作区目录、持久化写失败红条）。
- `workspace-overview`: 左槽树（solution/project/worktree/agent 行）与 add-solution
  表单的渲染与交互（自 `agent-shell` 迁入 9 条树行条款）。
- `view-model`: 纪律契约 —— 更名自 `view-model-layer`（代码层后续消亡后名字不再
  说谎），措辞"层"→"角色"，新增"VM 间只允许轻量通知性调用"条款。

### Modified Capabilities

- `agent-shell`: 9 条树行条款迁出至 `workspace-overview`（文字平移，行为不变）；
  收敛为终端/会话行为（键盘转发/选区/attach/重连/状态栏/控制失败反馈）。
- `launcher`: 吸收 `workspace-management` 的启动恢复与选择器打开流程条款（与自身
  预检条款去重合并）、legacy 迁移条款；数据语义（marker 校验/创建）改由 workspace
  域纯函数承担，流程合同不变。

### Removed Capabilities

- `solution-service`: 并入 `workspace-service`（14 条平移）。
- `workspace-management`: 按数据边界 3+3 分流 —— 持久化写失败/创建写文件/数据住
  工作区 → `workspace-service`；启动恢复/选择器流程/legacy 迁移 → `launcher`。
- `view-model-layer`: 更名 `view-model`（12 条中 10 条平移、2 条措辞修正、1 条新增）。

## Impact

- **crates**：`solution-service` → `workspace-service` 更名重组（增 `lifecycle` 纯函数
  模块）；`src/workspace/` 退役（history/store 迁 launcher 区）；`launcher/model.rs`
  数据语义迁 workspace 域。`project-model` 不动。
- **主 crate**：SolutionVM 并入 WorkspaceVM；删 worktree 会话门与清场关会话从
  `app.rs` 迁 WorkspaceVM（业务逻辑出 shell）；`solution_overview` → `workspace-overview`
  模块重组；commit 链写历史改调 B 类纯函数。
- **测试**：**断言零改写**（`introduce-view-model-layer` 先例）；结构搬家测试随迁。
- **后续（本 change 不做）**：change `workspace-kameo-migration`（kameo 整对迁移、
  probe+load 合一 ask、LoadState/corr 台账/InboundBatch.solution 桶蒸发）；pi-N
  命名语义归位 agent 域（随 agent/sessions 票）；asset 注册/书信绑定命令归属。
