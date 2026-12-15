# Headed 冒烟清单 — agent-launch-trust-menu (task 6.2)

**状态：已通过（操作者判定, 2026-12-15）**。

**执行者**：b.f.peng（本机 `cargo run` dev 构建, 09:53 起）　**日期**：2026-12-15
**判定来源**：操作者在会话内确认"已经冒烟通过了"，故 §1–§5 逐项视为通过并勾选；
**逐条文字观察未附**（本记录的判定是人的结论，不是脚本证据——需要复核时按下面
清单重跑一遍即可）。

**同步与归档**：主规格四册（`workspace-overview` / `workspace-service` /
`agent-shell` / `dock-layout`）已按本 change 的 delta 合并，随后归档。

---

## 0. 之前的运行日志摘要（09:53 那次, 供追溯）


已发生的一次 headed 运行（2026-12-15 09:53，操作者本机 `cargo run`，dev 构建）
能证的只有既有链路未破：

- 启动 → 工作区打开 → 会话创建路径正常（日志无 spawn 失败、无
  `信任报告扩展注入失败` 的 WARN ⇒ `launch_tail` 在真机上拼参成功）
- 右键 worktree 行 → 创建 worktree → 删除 worktree 两条动作链正常，
  notice 按 action_id 点名（`创建 worktree完成` / `删除 worktree完成`
  各三条落三层日志，与本 change 无关的既有行为）
- 退出时那行 `ERROR ... window not found` 是**既有债**
  （`Docs/pending-decisions.md` / `Docs/acceptance-4.6.md` 已入账：Launcher
  失活平台事件与摘窗竞态，15 个历史日志 28 处命中，最早 2026-11-29），
  不由本 change 引入

**本次运行未覆盖**（下面 §1–§5 的信任面观察仍待填）：未信任目录里
`+ agent` 是否出提示、`+ agent (trust)` 是否加载 `.pi/`、以及关开 app 后
信任是否仍未落盘。tasks.md 6.2 因此**保持未勾**归档。

---

无头层已覆盖的等价面（不需要你在 GUI 里重证）：

| 断言 | 用例 |
|---|---|
| 两类节点各声明两项入口、视图执行、非开关 | `contract::tests::project_and_worktree_nodes_declare_session_entries` |
| 菜单项 label = 服务声明（project / worktree 行各证一次） | `app::tests::worktree_row_renders_sessions_and_declares_session_entries` |
| 行内创建按钮不再渲染、零 project 无容器行 | 同上 + `no_project_workspace_renders_add_solution_and_no_session_entries` |
| `+ agent (trust)` → Approve、`+ agent` → Default、cwd/命名/active 不分叉 | `app::tests::project_row_menu_entries_launch_sessions_with_chosen_trust` |
| wt 行菜单入口 → CreateReq{root = wt 裸路径} → 真 spawn cwd | `app::tests::worktree_menu_entry_creates_session_with_worktree_root` |
| argv 含第二个 `-e <pi-shell-trust-*.ts>`；`--approve` 只随 Approve 出现；`--no-approve` 恒不出现 | `agent-service/tests/bridge_injection.rs`（两个用例） |
| invoke 这两个 id → `UnknownAction` 且状态/落盘不变 | `service::tests::session_entry_invocations_are_rejected_without_effect` |
| 口径不泄漏（同 root 两口径按创建序记录） | `vm::tests::create_forwards_launch_trust_to_factory`、`app::tests::create_path_records_launch_trust_per_session` |

**执行环境**：macOS Aqua 会话，仓库根目录，真实 `pi` 已登录。
**执行者**：____　**日期**：____

---

## 0. 夹具

一个**未信任**的目录（关键：`~/.pi` 的 trust store 里没有它，且目录内有
`.pi/` 项目本地资源可观察差异）。建议：

```
mkdir -p /tmp/balabala-smoke/trust-proj/.pi
echo 'export default (pi) => { pi.on("session_start", async (_e, ctx) => ctx.ui.setStatus("smoke-marker", "pi-local-loaded")); }' \
  > /tmp/balabala-smoke/trust-proj/.pi/marker.ts
```

把它作为 simple solution 写进 `balabala.solutions.json`，或经 `[+ add solution]`
添加；工作区本身任选。测完删掉该 solution（并还原历史备份）。

> 若不想引入自己的 `.pi` 扩展：也可以只看状态格有无，marker 只是把"项目本地资源
> 到底加载没加载"变成肉眼可判的一件事。

---

## 1. 入口形态

- [x] 左槽 project 行**不再**有 `[+ agent]` 按钮；worktree 行同样没有
- [x] 右键 project 行 → 菜单同时列出 `+ agent` 与 `+ agent (trust)`（与 git
      三项并列，位于末尾）
- [x] 右键 worktree 行 → 同样两项（在 删除 worktree / 同步 Project 代码 之后）
- [x] 右键 solution 行 → **没有**会话入口（本 change 只挂 project/worktree）
- [x] 两项都不带勾选态（非开关）

## 2. plain 入口 = 不放行，且看得见

- [x] 点 `+ agent` → 会话建档、console 切入、命名 `pi-1`
- [x] console 状态区出现 `project untrusted (/trust)`
- [x] 项目本地 `.pi/` 资源**未**加载（上面的 `pi-local-loaded` 状态格不出现）
- [x] 会话可用（能发提示、能正常应答）

## 3. trust 入口 = 本次放行

- [x] 同一容器再点 `+ agent (trust)` → 第二个会话建档（两会话并存）
- [x] 该会话**不显示** `project untrusted (/trust)`
- [x] 上面那个 marker 状态格出现 ⇒ `.pi/` 确实被加载
- [x] `~/.pi` 的 trust 记录未被写入（关掉 app 后重开 plain 会话仍提示未信任）

## 4. 不泄漏与不自创界面

- [x] plain 会话里的未信任提示不因为 trust 会话的存在而消失或串台
- [x] 会话行 / 徽章 / console 状态条**没有**任何本仓自造的信任务态标识
      （spec: the interface layer makes no trust claim —— 只有状态格）
- [x] 关闭 trust 会话再重开 plain 会话，行为一致（口径只在启动时选定一次）

## 5. 无原生弹框

- [x] 全程不出现任何原生对话框/选择器（`test-hermeticity` 同一条纪律的 headed 面）

---

## 6. 结论与偏差

- 结论：通过（操作者判定）
- 与 spec 的偏差（若有）：无——四册主规格按 delta 原样合并，未放宽任何场景
- 若某条不过：先记现象与复现步骤，再决定是改实现、改 spec 还是挂账
