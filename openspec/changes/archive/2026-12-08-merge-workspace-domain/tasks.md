# Tasks

验收总纲（贯穿所有组）：**行为零变化 = 全仓测试断言零改写**。任何一处
测试断言被改写即视为该处方案破功，回退该处重新设计（design.md
Risks 第 3 条）。

**例外口径（change 期定，仅限 API 形状被迫变的迁移）**：断言的
**期望值/消息串/逻辑逐字保留**；仅当被测 API 形状变化导致断言的
**subject 绑定**无法原样存在时（如 `vm.history` 字段随 B 类数据出列
而消失），允许只改 subject 绑定、不改期望值。纯搬家（含测试整体
迁移）仍要求逐字不变。已知实例：task 2.2 的
`push_history_decides_order_dedup_and_cap` 第 3/4 行（
`vm.history.len()` → `history.len()`、`WorkspaceVM::HISTORY_MAX` →
`MAX_RECENT`，两者同为 10）。

**消息串例外（仅 1 处，已定案）**：消息串通常也逐字保留；仅当消息串
**点名了被退役的类型/域本身**时允许随改名跟进（期望值不动）。已知
实例：task 3.1 的 `unrelated_domain_flip_does_not_wake_a_domain` ——
`"solution 壳应被本域翻转唤醒一次"` → `"workspace 壳应被本域翻转唤醒一次"`
（`SolutionModel` 随 SolutionVM 退役改为 `WorkspaceModel`，期望值
`1/0/1` 逐字）。除本实例外，消息串一律不改。

## 1. workspace-service crate 归位（A 类纯函数先行）

- [x] 1.1 `solution-service` crate 更名 `workspace-service`（目录、crate
  名、全仓 use/引用路径、测试夹具）：`cargo build --workspace` 绿。
- [x] 1.2 增 `lifecycle` 纯函数模块（loader/valid_checker 同形）：把
  `launcher/model.rs` 的 precheck/create 数据语义（marker 校验、写
  `.balabala.workspace.json` + `balabala.solutions.json`）与
  `project_model/files.rs` 的两文件契约实现平移进来（方案 C）；
  `launcher/model.rs` 留薄壳 re-export，`project_model/files.rs` 留
  re-export 缝。验证：lifecycle 单测随迁（断言零改写），
  `cargo test -p workspace-service` 绿。
- [x] 1.3 `project-model` 的 spec 契约与调用点不动（方案 C：实现迁入
  `workspace-service::lifecycle`，`project_model::files` 留 re-export 缝
  —— `marker_status` / `create_workspace_files` **实现全仓唯一**，不复制）。
  验证：`cargo test -p workspace-service` + `cargo test project` 绿；
  grep `fn create_workspace_files|fn marker_status|fn precheck` 只命中
  `lifecycle.rs`（本 change 前已存在的同名无关函数除外）。

## 2. B 类数据归位（launcher 区，P2）

- [x] 2.1 `src/workspace/{history,store}.rs` 迁 launcher 区（模块路径改
  `src/launcher/history.rs` / `store.rs` 或同级），`src/workspace/` 目录
  退役。验证：全仓编译绿，测试随迁断言零改写。
- [x] 2.2 WorkspaceVM 的历史判决抽纯函数 `history::push_mru`（MRU 排序/
  去重/封顶，现 `push_history` 内逻辑原样）；WorkspaceVM 退掉
  `push_history`/`note_history_loaded` 字段（B 类数据出列）。验证：
  `push_history_decides_order_dedup_and_cap` 等既有测试改为调纯函数
  （断言零改写）。
- [x] 2.3 commit 链写历史改调 B 类纯函数 + `History::save_recent_at` 同形
  的 shell 调用（D25"shell 调 IO、结果作参数回灌"）。验证：`commit_open`
  既有历史写测试绿（断言零改写）。

## 3. WorkspaceVM 合并 + VM 拓扑（T1/T2）

- [x] 3.1 SolutionVM 字段并入 WorkspaceVM（树镜像/仓徽标/表单乐观态），
  `SolutionVM` 类型退役，vml 再导出与 `DomainHandles` 跟进。验证：
  solution 域既有 VM 测试随迁为 WorkspaceVM 测试（断言零改写）。
- [x] 3.2 删 worktree 会话前置门自 `app.rs::invoke_solution_action` 迁
  WorkspaceVM（`worktree_delete_blocked` 判决变 VM 方法；树镜像 +
  会话投影同手）；shell 只转发命令。验证：会话门既有测试（拦截/放行/
  点名）随迁断言零改写。
- [x] 3.3 双订阅（T2 甲）：WorkspaceVM 订阅 agent-service 投影；
  `solution_overview::snapshot` 的 solution+session join 自 view 迁
  WorkspaceVM（view 只读 VM 快照）。验证：`agent_rows_for`/`snapshot`
  组装测试随迁为 VM 测试（断言零改写）；view 层无 join 逻辑残留（grep）。
- [x] 3.4 清场关会话改 WorkspaceVM 直调 agent-service（B2；原
  `commit_open` 手写 `close_all_sessions` 循环的判决半边迁 VM）。
  验证：切换清场既有测试绿（断言零改写）；`app.rs` 无逐 id
  `KIND_CLOSE` 手写循环。
  **追加（用户批准的选项 3）**：原验收空转——既有切换测试全程未建会话、
  发 0 条 close，清场投递路径无人钉。补
  `switching_workspace_clears_old_sessions`：建两会话 → 切走 → 断言
  旧 id 从投影消失 + 每 id 恰发一条 `KIND_CLOSE` → agent（router 出站
  trace）。**已验证有牙**：临时摘掉清场调用 → 该测试超时红。
- [x] 3.5 VM 间交往纪律自查（P1）：VM 间调用全 grep 过一遍，只留通知性
  调用；长链（拉数据喂另一 VM）清零。验证：grep 门 + 3.3 的双订阅
  断言在位。

## 4. launcher 独立区重构（T5）

- [x] 4.1 LauncherVM（B 类数据显示副本：历史列表、预检错误文案、创建
  态）；launcher view 只碰 LauncherVM；fs 由内部壳层调 1-2/2-1 的纯
  函数后作命令参数回灌（不挂总线）。验证：launcher 既有测试随迁断言
  零改写。
- [x] 4.2 三层纪律零例外验证：launcher 区 grep 无 view 直调 fs/无 VM
  触 IO；`view-model` 四区条款场景（launcher VM 不挂总线）可断言。
  验证：grep 门测试或断言脚本 + `cargo test` 绿。

## 5. view 层重组（workspace-overview）

- [x] 5.1 `src/solution_overview/` 更名重组 `workspace-overview`（左槽树
  + add-solution 表单签），`SolutionOverviewEvent` 等类型名跟进；
  渲染读口全部走 WorkspaceVM 快照（3.3 后 view 已无 join）。验证：
  签行为测试随迁断言零改写，窗口集成测试绿。
- [x] 5.2 `DomainHandles`/装配点收口：`solution` 句柄并入 `workspace`
  句柄，`TerminalApp::new` 一处装配。验证：`cargo build --workspace`
  绿，生产装配 expect 文案更新。
  **注**：本项已在 3.1（SolutionVM 并入 WorkspaceVM）一并落地 ——
  `DomainHandles::solution` 字段已删、4 个读口（`repo_badge`/`tree_view`/
  `solution_form_error`/`clear_solution_form_error`）改走 `workspace`、
  `TerminalApp::new` 装配点唯一且无 solution 项、expect 文案全为
  `WorkspaceVM 句柄`。此处复核确认，无新增改动。

## 6. 集成验证

- [x]  6.1 全仓 `cargo test`：642+ 用例全绿，**逐条 diff 确认无断言
  改写**（`git diff` 里出现 `assert`/`expect` 行改动即回退该处）。
- [x]  6.2 `cargo clippy --workspace --all-targets --locked` exit 0（print
  门不退）；`openspec validate "merge-workspace-domain" --type change`
  通过。
- [x]  6.3 行为抽样：打开工作区（合法/坏 marker/缺失创建）、删 worktree
  （会话门拦截 + 点名）、切换清场、历史 MRU——与 HEAD 逐项对照无可见
  差异。

## Workflow follow-up（归档时，非本票任务）

- `openspec sync`：六份 delta 落主 specs（含 view-model-layer → view-model
  更名）。
- 归档后另立 change `workspace-kameo-migration`（kameo 整对迁移 + probe/
  load 合一 + 顺带裁 asset 注册/书信绑定命令归属）。
