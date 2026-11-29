# Tasks

## 1. 测试侧机械修（B + D，10 红）

- [x] 1.1 `src/shell/asset_overview_tests.rs`：元素 id 构造改 `PathBuf::join`
      （原生分隔符），替掉 `format!("{}/…", …)` 字面 `/` 拼接（约8处）；
      验证：`cargo test asset_overview` 全绿（8 个原红：copy_path /
      file_click / refresh / right_click / tree_adapter / tree_click×2 /
      full_chain）
- [x] 1.2 `src/app.rs` 两处 `starts_with("project-name-/")` 断言改用夹具
      实际 root 构造前缀；验证：`solution_row_renders_above…` 与
      `solution_row_click_toggles…` 两测试绿

## 2. 产品侧：solutions 文件 plain 路径（C，2 红 + spec delta）

- [x] 2.1 `strip_verbatim_prefix`（`\\?\UNC\x`→`\\x`、`\\?\C:\…`→`C:\…`、
      其余原样、非 Windows no-op）；服务 `on_create` 在 no-op 比对**之前**
      归一入参并归一落盘，loader 载入时归一历史条目；验证：helper 单测
      （三形态 + 非 Windows）+ 归一后 roundtrip 单测
- [x] 2.2 验证既有2红转绿并补防重复断言：
      `submit_success_closes_tab_and_appends` / `duplicate_root_blocks_second_submit`
      绿；新增用例：文件里预置 `\\?\` 前缀旧条目 → 再提交同 plain 路径 →
      no-op 不产生重复项（spec 场景 Historical prefixed entries）

## 3. 假 pi 夹具跨平台化（A，7 红）

- [x] 3.1 新增 `tests/fixtures/fake_pi.rs`（写 `./pwd.txt`=cwd + 循环回
      JSON response，sleepy 由自身可执行文件名含 `sleepy` 触发 sleep1）与
      按需 rustc 编译辅助（workspace root 定位源、mtime 键缓存、唯一名
      临时文件+rename 防并发）；替换 `src/app.rs` 两个 `.sh` 写入器；
      验证：`solution_overview_select_grants… / input_kick… / status_badge… /
      adaptive_grid… / full_chain_create…` 5 测试绿，pwd.txt 内容=cwd
- [x] 3.2 `crates/agent-service/src/shell.rs` `write_stub` 改用夹具（编译
      辅助按 D1 就近复制一份，源仍单点）；验证：
      `shell::tests::resize_dedupes_and_shutdown_stops_propagation` 绿
      （含 pwd 断言）
- [x] 3.3 `tests/embed_layout.rs` 写入器改用夹具；验证：
      `input_box_sits_at_bottom_of_vt100_grid` 绿

## 4. example-plugin export trie（E，1 红）

- [x] 4.1 侦查（只读）：对 `target/debug/example_plugin.dll` 搜
      `NAME` / `FINGERPRINT` / `\t` 邻域字节，定位 NAME 边真实形态；
      验证：结论记于本任务 —— DLL 里只有线性导出名表
      `…CONTRACT_FINGERPRINT\0SERVICE_CONTRACT_NAME\0`（唯一出现），
      `FINGERPRINT\0\tNAME\0` 不存在；`\0\t` 是 macOS dyld export-trie
      兄弟边后的 ULEB 偏移字节，Windows PE 线性表结构上不可能有 →
      改走导出名本体（见 4.2）
- [x] 4.2 按 D4 顺位落第一个可行 fallback（放宽邻域匹配 / 换稳定标记 /
      运行时 export 校验替代字节 patch），保持"缺符号被拒"前置意图；
      验证：`task_contract_missing_symbol_refused_explicitly` 绿

## 5. 集成验证

- [x] 5.1 `cargo test --workspace --no-fail-fast` → **稳定失败 0**
      （原20红全消；若命中既有 flake —— input_spawns 振荡 / tracked_clean
      高负载偶发 —— 复跑确认并记录于本任务下）；`cargo fmt` 仅保本次改动
      区域干净
      **记录**：最终全量 **423 通过 / 0 失败**（+3 = 本 change 新增测试）；
      中途一轮命中 `input_spawns_followup_burst_ticks`，三连跑
      ok/ok/FAIL 确认系既有振荡（非本 change 引入），tracked_clean 本轮
      未再命中；fmt：逐文件对照 rustfmt hunk 与本次改动区间 —— 均无交集
      （app 84=基线 84、service 54<55、其余持平或更少，剩余均为存量）
- [x] 5.2 分包裸跑复核（夹具不得依赖 --workspace 全量构建）：
      `cargo test -p agent-service` 与根包单测各自全绿
      **记录**：清缓存（rm fake-pi*）冷启下双分包全绿 —— 根包 181 +
      embed 1、agent-service 47。过程中发现并修掉冷路径竞态：并行首跑
      各起 rustc 拖过等待预算 + 同名 tmp 互踩 → 三份助手统一加
      进程内编译锁（等锁期间用赢家产物）+ 唯一 tmp（seq）+ 孤儿 pdb 清理

## Workflow follow-up

- 全量绿后：`openspec archive "fix-windows-test-baseline" --yes` 同步
  delta（solution-service +1 要求）到主 specs，`openspec validate --specs`
  复核，提交并推送。
