# Tasks

## 1. 归组与渲染（方案 A 数据结构）

- [x] 1.1 对齐协调点：读活动 change `embed-gpui-agent-terminal`（0/25）
      的 tasks，确认其不动 solution-overview 行渲染；若动，先与其作者
      （并行会话）对齐再继续。验证：本任务下记录结论（不动 / 已对齐）
      **结论：不动**——其 25 任务全在 attach/数据面/中心 pane 终端层与
      服务侧三态推导；`rg solution_overview|worktree|agent_row|build_agent`
      对其 change 目录零命中，AgentRow 结构与侧栏行渲染均不涉
- [x] 1.2 `WorktreeRow` 增 `agents: Vec<AgentRow>`；`project_row` 过滤
      拆分——project 级会话（`== desc.root`）归 project 行不变，worktree
      级会话（`== wt.path`，裸等值、同源路径）归入对应 `WorktreeRow`。
      验证：solution_overview 归组测试——wt 会话落 wt 行、project 会话
      仍落 project 行、互不串行（spec 场景 "Worktree session renders under
      its worktree row"）
      **记录**：`solution_overview::tests::worktree_sessions_group_under_
      their_worktree_row` 绿（含折叠态用例）。教训：`gpui_kit::*` glob
      会遮蔽 `#[test]` 宏（launcher/app.rs 三处同款注记）——测试模块
      必须显式导入
- [x] 1.3 渲染循环：wt 行后依次推其 agent 行与 worktree 级 `[+ agent]`
      按钮（复用 `build_new_agent_button`，载荷 = wt 路径；空 wt 层由
      既有循环天然不渲染）。验证：渲染测试——`new-agent-<wt.path>` 锚点
      存在、`feat-x/pi-1` 行缩进在 wt 行下；project 版按钮回归不断
      （spec 场景 "Empty worktree layer renders no button"）
      **记录**：`app::tests::worktree_row_renders_sessions_and_new_agent_
      button` 绿——元素 id 序断言 + 按钮数 3 + 空层 wt 行数 1（agent 行
      无 test_text，顺序断言走 elements() id 序）。**冒烟反馈 2**：定序
      "Project 的 Agent 和 + Agent 放在 Worktree 前面" → 渲染块交换
      （project 级行块紧随 project 行、wt 块整段后移），断言改钉
      `a2<b2<w`（project 会话与按钮先于 wt 行）+ `w<a1<b1`（wt 块完整）
      + `b1<b3`（with-wt 段先于 without-wt 段）；spec 增场景
      "Project block precedes worktree blocks"

## 2. 创建链路（服务零改动）

- [x] 2.1 worktree 按钮点击 → `NewAgent(wt.path)`（事件载荷 PathBuf
      本就泛型）→ `CreateReq{root=wt.path}`。验证：e2e——点按钮后
      `sessions_view` 新会话 `project_root == wt.path`（cwd 语义 =
      spec 场景 "Cwd equals worktree path"）且成为 active、中心 pane
      切入
      **记录**：`app::tests::worktree_button_click_creates_session_with_
      worktree_root` 绿——真点 `new-agent-label-<wt>`、真 spawn
      （.pi_bin→stub）、`pwd.txt` canonicalize 等值 wt 目录、状态栏显
      wt 路径、新建即 active、名 `feat/pi-1`
- [x] 2.2 计数独立：project 与 wt 各建一会话，断言 `foo/pi-1` 与
      `feat-x/pi-1` 并存、互不顶号（按 root 分桶，agent-service 零改动
      即达成）。验证：测试断言两名并存（spec 场景 "Counters are
      independent per container"；含 "First session in a worktree" 的
      标签断言）
      **记录**：`app::tests::worktree_and_project_counters_are_independent`
      绿——`<proj末段>/pi-1` 与 `feat/pi-1`（夹具目录名 feat）双双为
      pi-1（共用桶会让 wt 侧变 pi-2）+ 两行均渲染

## 3. 删除门升级（D2 删前清场）

- [x] 3.1 `worktree_delete_blocked` 去掉状态匹配：owner project 根或
      worktree 根下存在**任何状态**（含 Exited）的会话即拦；notice 文案
      中性化（"下有运行中的 agent" → "下有 agent 会话 (name)"）。
      验证：既有门测试改断言 + 三用例——wt 根 Exited 拦（点名）、
      project 根 Exited 拦、无任何会话放行（spec 场景
      "Exited session in the worktree/owning project blocks deletion"、
      "Clean idle worktree is removed"）
      **记录**：测试改名 `worktree_delete_gated_by_any_session`，四态全绿
      （Running 拦 / project-Exited 拦+文案无"运行中" / wt-Exited 点名拦 /
      无会话放行 sends==1）；调用点与门 doc 注释同步
- [x] 3.2 清扫断言旧文案/旧状态语义的相关测试（含 solution-git-worktree
      遗留的 Starting|Running 断言）。验证：
      `cargo test -p balabala-agent-gui` 相关用例全绿
      **记录**：rg 全局唯一命中 = service_layer.rs `sol_action_sends` 文档
      注记（"Exited 放行 ⇒ 增1"）已同步为新门语义；整包 **214+1+1+2 全绿**

## 4. 集成验证

- [x] 4.1 全量 `cargo test --workspace --no-fail-fast` → 稳定失败 0
      （基线：fix-windows-test-baseline 已清零；命中
      `input_spawns_followup_burst_ticks` / `status_badge_refreshes` 振荡
      类则复跑确认并记录于本任务下）；`cargo fmt` 仅保本次改动区域干净
      （rustfmt hunk 与改动区间零交集）
      **记录**：fmt 后终局全量 **514 通过 / 0 失败**。首轮命中
      `input_spawns_followup_burst_ticks`（`8..48ms 少一拍 5≠6`，
      agent-service 本 change 未动一字节），隔离复跑 F×3→ok×2 确认系
      基线登记的时序振荡（高负载期）；fmt：逐文件 rustfmt hunk ∩
      git-diff 区间 = **0/0/0**（app 剩79、solution_overview 剩14、
      service_layer 剩29 均存量在外；修复含 use 块按出现序跳过
      wt-rows 存量测试的 Nth 替换）
- [x] 4.2 Windows 冒烟（用户手动，通过后由助手记录于本任务下）：
      真实 workspace 建 worktree → wt 行建会话 → 核对命名
      `feat-x/pi-1`、嵌套位置、状态栏显示 wt 路径、cwd=wt 目录 →
      Exited 后删 worktree 被点名拦下 → × 关闭后再删成功
      **记录（首轮反馈，待修复后复跑）**：反馈1 日志报错——
      ① `window not found`（gpui-pre window.rs:2202，active-status 回调
      竞态：窗口已销毁、焦点事件后到）与② 退出时 `Invalid window
      handle` ×5（DWrite/DXGI 对已销毁 HWND 的清理）均在外部
      gpui-pre(-windows) 窗口生命周期内；本 change diff 零窗口 API
      （6a6461a 中 window 字样全为测试 harness 的
      update_window/render_frame），仓内唯一关窗路径 = launcher
      `remove_window`（存量功能）；data/logs 仅存 rCURRENT 无法证历史
      存量——归因需复现时记出错前最后动作。反馈2 定序已修（见 1.3
      记录）；`cargo run` 另见 `loader.rs:39 irrefutable if-let` 警告 =
      fix-windows 引入（SolutionItem 单变体），已改 `let` 直构解构，
      `cargo check -p solution-service` 零警告
      **记录（复跑，2026-11-30 23:04，冒烟通过）**：五步全过（建
      `balabala-agent-gui-1796051094902` → 会话/命名/嵌套/状态栏 ✓ →
      删除拦截与清场后删除成功 ✓；日志见创建/删除 notice 与两次会话
      spawn）。日志报错二次定位实锤：① 两次均落在 **globset 建完后
      8-16ms**、首窗 = Launcher（main.rs:71 启动关卡设计，先于主窗）
      —— 交棒 `handoff` 同批摘窗，Launcher 失活事件下一 pump 才入队 →
      撞已销毁实体（zed gpui 快照 `log_err`，非致命）；修复 = 延迟一拍
      摘窗（见后续 commit）。② 退出期 DWrite/DXGI 清理 = zed
      gpui-pre-windows 关窗噪声，进程收尾无功能影响

## Workflow follow-up

- 实现完成并经用户确认后：`openspec archive "agent-worktree-sessions" --yes`
  → `openspec validate --specs`（对基线 warnings）→ 提交并推送
