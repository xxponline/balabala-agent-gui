# Proposal

## Why

Windows 全量测试常年挂着 **20 个存量红**（fake-pi spawn ×7、cell id 分隔符 ×8、
`\\?\` 落盘 ×2、硬编码 Unix 路径 ×2、plugin trie 字节 ×1），每次跑
`cargo test --workspace` 都要人工对照基线 diff 才能判断"没改坏"，本机永远
看不到绿；`solution-git-offload` 归档时已注明"另开清理 change 处理"。现在把
这20个按真实根因清零。

## What Changes

- **A · 假 pi 夹具跨平台化（7 红）**：`fake-pi.sh` 在 Win32 无法 spawn
  （os error193）。新增共享 Rust 夹具源 `tests/fixtures/fake_pi.rs`（写
  `pwd.txt` + 循环回 JSON response，与现脚本同行为），测试辅助函数按需
  `rustc` 编译（mtime 键缓存）；替换 `shell.rs` / `app.rs`（普通 + sleepy
  两个变体）/ `embed_layout.rs` 三处 `.sh` 写入器，sleepy 以自身可执行文件
  名区分。
- **B · 元素 id 分隔符（8 红）**：`asset_overview_tests` 用
  `format!("{}/stub-dir", …)` 拼 id（字面 `/`），视图按原生分隔符注册
  （`\`）——改 `PathBuf::join` 构造。
- **C · solutions 文件存 plain 路径（2 红，产品侧微变）**：提交链路
  `canonicalize` 在 Windows 产出 `\\?\` 扩展前缀并原样写进
  `balabala.solutions.json`。落盘前剥前缀，载入时同样归一（否则新 plain
  条目与旧 `\\?\` 条目在 no-op 比对中漏判 → 重复项）。
- **D · 测试硬编码 Unix 路径（2 红）**：`solution_row_*` 断言
  `starts_with("project-name-/")`——改用实际 root 构造前缀。
- **E · plugin export trie（1 红）**：`example_plugin.rs` 在 DLL 里找
  `FINGERPRINT\x00\tNAME\x00` 字节边 patch_count=0——先侦查字节实际形态
  再修（任务含 spike）。
- **成功判据**：`cargo test --workspace --no-fail-fast` 稳定失败 = **0**。

## Capabilities

### New Capabilities

(none — 本 change 清理测试基线并修一处持久化形态，不引入新能力)

### Modified Capabilities

- `solution-service`: 新增要求 —— solutions 文件中持久化的项目路径为
  plain 形态（无 `\\?\` 扩展前缀），载入时对历史带前缀条目同样归一，
  保证 no-op 比对与文件内容一致。

## Impact

- **测试夹具**：`crates/agent-service/src/shell.rs`（write_stub）、
  `src/app.rs`（fake-pi / fake-pi-sleepy 两写入器）、`tests/embed_layout.rs`
  —— 改用共享 Rust 夹具 + rustc 按需编译辅助；`src/shell/asset_overview_tests.rs`
  （约8处 id 构造）、`src/app.rs`（2处前缀断言）、
  `crates/service-manager/tests/example_plugin.rs`（侦查+修复）。
- **产品**：`solution-service` 持久化与载入的路径归一（配置文件内容变化，
  无消息契约、无 UI 变化；旧文件可读且读出后归一）。
- **新增文件**：`tests/fixtures/fake_pi.rs`。
- **非目标**：`input_spawns_followup_burst_ticks` / `tracked_clean_three_states`
  两个既有振荡 flake（非 Windows 特有，另行处理）。
