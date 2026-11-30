# Design

## Context

创建链路对 root 本就泛型：`CreateReq{root}` → 按 root 分桶计数 →
`<root末段>/pi-N` 命名 → `factory(name, root)` 令 cwd=root → 状态栏显示
root（proposal.md 有完整链路图）。缺口只在视图与门：

- `project_row` 归组用 `s.project_root == desc.root` **精确匹配**
  （src/solution_overview/mod.rs），worktree 路径为 root 的会话无处命中
  （app.rs:2394 已注释此行为）——入口一开，孤儿即现
- `[+ agent]` 只由渲染循环挂在 project 行底部；worktree 行是叶子行
  （右键菜单 + 徽标，无子节点、无折叠态）
- `worktree_delete_blocked`（src/app.rs）已按 "project root 或 worktree
  路径" 识别会话，但状态限 `Starting|Running`——注释自述后者是"worktree
  会话进场预铺"
- agent-shell spec 对 worktree **零覆盖**（solution-git-worktree 只改了
  snapshot 层与 solution-service）；worktree 行本身在 spec 里是暗区

## Goals / Non-Goals

**Goals:**

- worktree 会话与 project 会话全链路对等：入口、归组、命名、cwd、active、
  删除门前的清场义务
- 视图改动收敛在 solution_overview 渲染与归组两处；agent-service 零改动
- 删除门规则统一为"有任何会话即拦（任何状态、两处根）"

**Non-Goals:**

- project 级孤儿类（solution 配置移除项目时既有暗角）
- worktree 行自身的折叠态（project 折叠已覆盖粗粒度）
- Exited 会话的自动清理 / 删除时连带关会话（跨服务，见 D2 备选）
- `embed-gpui-agent-terminal`（0/25）方向的协调——其 tasks 出来后对齐

## Decisions

**D1 形态 = 方案 A（对称嵌套），否决 B（扁平）与 C（右键跨服务）**

worktree 行成为父行：渲染循环里 "wt 行 → 其 agent 行 → 其 [+ agent]"
与 project 行同构（`rows.push` 三连即可，无需新折叠状态——worktree 行
仅在 project 展开时渲染，粗粒度折叠由 project 承担）。块间定序（冒烟
反馈）：project 行 → project 级（agents + 按钮）→ wt 块——"Project 的
Agent 和 + Agent 放在 Worktree 前面"。B 方案（会话仍挂
project 行、名字自带身份）省一层缩进，但按钮仍需 worktree 级入口，成本
差只剩"行是否当父行"，而嵌套的归属感与删除门"按根识别会话"的心智一致。
C 方案（走 `WorktreeNode.actions` 的 declared-action）动作由
solution-service 声明、创建却走 agent-service，需要跨服务路由，最重。

**D2 删除门 = 有任何会话（任何状态、project 根与 worktree 根同规则）即拦**

备选 (i) 接受孤儿——留下"侧栏藏了活会话/死会话"的暗角；备选 (iii) 删除
时连带自动关会话——solution-service 反向操作 agent 会话，跨服务且有惊吓
面。统一"删前清场"后代码反而简化：状态匹配整个删除，只剩根路径匹配；
notice 文案从"下有运行中的 agent"改中性"下有 agent 会话 (name)"。代价：
Exited 会话滞留的 project 将无法删其 worktree，直到用户 × 关闭——这是
D2 刻意的清场语义（spec 场景已写明）。

**D3 归组 = 按根拆分匹配，`WorktreeRow` 携带自己的 agents**

`project_row` 的过滤拆成两段：project 级会话（`== desc.root`）归 project
行，worktree 级会话（`== wt.path`）归对应 wt 行。备选"一次性匹配
root∪ 所有 worktree 再平铺"（B 形态）随 D1 否决。路径比较沿用既有裸等值
——session root 即点击时的 `WorktreeRow.path`（源自 `WorktreeNode.path`），
与 project 会话同一来源，不存在第二种写法；徽标才需要 `badge_key` 归一，
归组不需要。

**D4 agent-service 零改动**

`CreateReq`、计数器、factory、状态栏均以 root 为参数，无 project 假设。
备选"新增 worktree 感知的 CtrlOp"被否决——徒增契约面，行为无差。

**D5 删除门 requirement 保留原名走 MODIFIED**

`no running agent` 标题在 D2 下略失准，但 OpenSpec MODIFIED 按名匹配，
改名需 REMOVE+ADDED 两连；正文承载语义，标题不动。

## Risks / Trade-offs

- [渲染与 `embed-gpui-agent-terminal` 撞车（agent 行是共用区）] → 该
  change 仍0/25；apply 前读其 tasks，若动 solution_overview 行渲染则先对齐
- [既有删除门测试断言状态匹配与旧 notice 文案] → tasks 中列明改断言
  （"运行中" → 中性文案 + Exited 拦截两用例），避免漏改假绿
- [归组裸等值在 Windows 分隔符下失配] → 与 project 会话同源同写法，
  既有行为已跑通；若 worktree 路径来源出现第二种写法（如 git porcelain
  正斜杠直接进会话 root），才需要 `badge_key` 式归一——apply 时核对
  `WorktreeNode.path` 的生产来源单一性
- [worktree 被外部工具删除、会话 root 悬空] → 与 project 移除的既有
  暗角同类，非目标；删除门只约束本应用内的删除路径

## Migration Plan

行为增量，无数据/契约迁移。回滚 = revert 视图与门改动，已创建的
worktree 会话退回"侧栏不可见但中心 tab 可达"的旧行为（与今天一致）。

## Open Questions

无——形态（A）、门语义（都拦）、spec 面（2 能力 3 条）均已在探索中定案。
