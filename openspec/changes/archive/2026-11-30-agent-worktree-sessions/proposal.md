# Proposal

## Why

Agent 创建入口只长在 project 行底部（载荷 = project root），而 worktree 已是
hierarchy 第三层——"在 worktree 里开 agent、cwd 落在 worktree 目录"这条路径
没有入口。删除门的既有注释早已写明"worktree 自身路径下有会话……为 worktree
会话进场预铺"：solution-git-worktree 预留了门，这次补上进场本身。不补的话，
会话一旦以 worktree 路径为 root，`project_row` 的精确匹配会把它渲染成侧栏
孤儿（app.rs:2394 已注释此行为）。

## What Changes

- **对称嵌套（方案 A）**：worktree 行成为父行——自己的 agent 列表 + 自己的
  `[+ agent]` 按钮（镜像 project 行模式，无独立折叠态，project 折叠覆盖粗
  粒度）；worktree 会话行嵌套渲染于该 worktree 行之下；块间定序（冒烟
  反馈）：project 行 → project 级（agents + 按钮）→ wt 块
- **归组过滤**：会话按 `project_root == project.root || == worktree.path`
  归入对应行，消除孤儿类
- **创建链路零服务端改动**：`CreateReq{root}` 本就泛型——载荷换 worktree
  路径后自动获得 `<worktree>/pi-N` 命名、按 root 独立计数、cwd = worktree
  目录、状态栏显示 worktree 路径
- **删除门升级（D2，"删前清场"）**：拒绝条件从"project 或 worktree 根下有
  Starting|Running 会话"改为"**有任何状态的会话（含 Exited）**，project 根
  与 worktree 根**两处都拦**"；notice 文案从"运行中的 agent"改中性表述
- 不改：命名规则、计数器、徽标观测、同步子菜单、embed/terminal 链路

## Capabilities

### New Capabilities

（无——worktree 会话是 agent 创建/归组既有语义的延伸，不是新能力）

### Modified Capabilities

- `agent-shell`:
  - **ADDED** `Worktree session creation`——worktree 行 agent 列表底部的
    `[+ agent]`；载荷 = worktree 路径；`<worktree>/pi-N` 每 worktree 独立
    计数（与 project 计数互不相扰）；行嵌套渲染于 worktree 行下；创建后
    成为 active session（镜像 project 版全部语义）
  - **MODIFIED** `Session working directory`——cwd 从"= owning project's
    root"扩为"= 所属容器根"：project 会话 → project root，worktree 会话 →
    **worktree 路径**（非 project root、非 workspace）
- `solution-service`:
  - **MODIFIED** `Worktree deletion requires no running agent and git's own
    cleanliness check`——拒绝条件扩为：owner project 根或 worktree 根下
    存在**任何状态**的会话（含 Exited，两处同规则）；新增两个场景
    （project 根 Exited 拦、worktree 根 Exited 拦），"clean idle" 场景改为
    "无任何会话"；requirement 原名保留（MODIFIED 按名匹配，改名需
    REMOVE+ADDED 两连，不值得）

## Impact

- `src/solution_overview/mod.rs`：渲染循环（project 级行块紧随 project
  行、整段先于 wt 块；wt 行后跟其 agent 行 + 按钮）、`WorktreeRow` 增
  agents、`project_row` 过滤拆分、新按钮构建函数
- `src/app.rs`：`worktree_delete_blocked` 去状态匹配 + notice 文案；
  `SolutionOverviewEvent::NewAgent` 载荷本就 PathBuf，零改动
- `crates/agent-service`：**零改动**（CreateReq/counters/factory 对 root
  无 project 假设）
- 测试：solution_overview 归组/渲染用例、删除门 Exited 拦截用例
  （app.rs 既有 worktree 门测试改断言）、既有
  `agents_group_under_project_roots...` 回归
- 协调点：`embed-gpui-agent-terminal`（0/25，若动 agent 行渲染，出 tasks
  后对齐）；project 级孤儿类（配置移除项目时的既有暗角）为非目标
