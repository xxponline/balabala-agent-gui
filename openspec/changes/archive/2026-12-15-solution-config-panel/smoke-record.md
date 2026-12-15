# Headed 冒烟记录 — solution-config-panel (task 5.3)

无头层已覆盖等价行为（`solution_row_config_entry_dispatches_event_without_invoke` /
`edit_mode_dirty_gate_and_no_self_close` / `edit_mode_tick_follows_mirror_and_preserves_user_edit` /
`edit_mode_unavailable_solution_disables_save` /
`two_solutions_yield_two_form_tabs_and_reentry_selects` /
`builder_resolves_edit_mode_from_key_alone` /
`configure_seam_saves_both_flags_and_names_rejection`），
但 tasks.md 指定的是 **headed** 冒烟 + 记录留存，故单独跑本记录
（形态对齐 `openspec/changes/archive/2026-11-24-solution-overview/smoke-record.md`）。

**执行环境**：macOS Aqua 会话，仓库根目录。
**执行者**：用户手动（b.f.peng）　**日期**：2026-12-15

---

## 0. 夹具

临时工作区 `/tmp/balabala-smoke-cfg/ws`，一个 `simple` solution
（`register_to_asset_manager: true` / `git_enabled: true` 缺省双 true）：

```bash
mkdir -p /tmp/balabala-smoke-cfg/ws/proj
# 写 marker（launcher 校验）—— 用应用自身入口建工作区更省事：
#   cargo run → Launcher → new workspace… → 选 /tmp/balabala-smoke-cfg/ws
# 或手工复制既有工作区的 .balabala* marker 文件。
```

历史备份：`workspace_history.json.bak`（同目录）。测完还原。

---

## 5.3a 右键 → 「配置…」→ 预填 tab

1. `cargo run`，打开上述工作区
2. 右键 `proj · simple` 行
3. **预期**：菜单**只有一项** `配置…`（无 `注册到资产树` / `git 管理`
   两个勾选项 —— 那两个开关已随本 change 从菜单退役）
4. 点 `配置…`
5. **预期**：
   - 中槽开出 SolutionConfig tab，标题 = `proj · simple`
   - **path 只读**（显示 `/tmp/balabala-smoke-cfg/ws/proj`，无输入框、
     无 browse… 按钮）
   - `注册到资产树` **勾选**、`git 管理` **勾选**（镜像预填，双 true 基线）
   - 三预检行（path not empty / unique solution / existing directory）**不渲染**
   - 提交钮文案 = `save`，且**灰/禁用**（开净 → 不脏）
   - 无系统文件选择器弹出

记录：**☑ 通过**

---

## 5.3b 一次 Save 持久化两 flag → 行与资产树反应 → 重开见新值

1. 在该 tab 里**取消勾选** `注册到资产树`、**取消勾选** `git 管理`
   （两格都翻）→ `save` 变可点（脏）
2. 点 `save` 一次
3. **预期**：
   - `save` 在 ~1s 内回到禁用（镜像追平 → 脏门自关），**tab 不自关**
   - 左槽 solution 行下方的 project 行**仍在**（全量集保留），但右侧
     **资产树少掉 `proj` 根**（注册关 → 交树收缩）
4. 校验写回：
   `cat /tmp/balabala-smoke-cfg/ws/balabala.solutions.json`
   **预期**：该项 `"register_to_asset_manager": false` 且
   `"git_enabled": false` —— **一次写入两个新值**
5. 关掉该 tab，再右键 → `配置…` 重开
   **预期**：两格均为**未勾选**（重开见保存值），`save` 禁用

记录：**☑ 通过**

---

## 5.3c Cancel（关签不提交）零写入 + 无原生对话框

1. 翻动两格（不点 save）
2. 直接点 tab 的 **×** 关闭
3. **预期**：
   - `balabala.solutions.json` **字节不变**（关签零写入）
   - **无任何原生对话框/文件选择器**出现（`test-hermeticity`：
     `cargo test` 全程亦不得弹原生框 —— 无头回归已钉，此处目视复核）
4. 重开 `配置…` → 两格回到服务里的保存值（未提交的编辑被丢弃）

记录：**☑ 通过**

---

## 结果

| Task | 结果 | 备注 |
|---|---|---|
| 5.3a 右键 → 配置… → 预填 tab | **☑ 通过** | 菜单只剩一条 `配置…`; tab 预填双勾、path 只读、无预检行、`save` 禁用、无系统 picker |
| 5.3b 一次 Save 两 flag + 行/资产树反应 + 重开见新值 | **☑ 通过** | 一次写入 `register_to_asset_manager:false` + `git_enabled:false`; save ~1s 回禁用且签不自关; 重开两格未勾 |
| 5.3c Cancel 零写入 + 无原生对话框 | **☑ 通过** | 关签不提交, solutions 文件字节不变; 全程无原生对话框 |

> 三条全通过 → task 5.3 勾上，可进入 archive。
> 夹具 `/tmp/balabala-smoke-cfg` 已删除，历史已还原，备份已清。
