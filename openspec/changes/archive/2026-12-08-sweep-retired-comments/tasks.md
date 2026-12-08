# Tasks

## 1. T0 · 过期自述清零

- [x] 1.1 删除 `src/actor_runtime.rs:11` 与 `src/service_registry.rs:12` 的
      `TODO(retire-router-vml 3.2): … 完成后移除本行` 两行（条件已满足），
      验证：grep `移除本行` 全仓为空，且 `cargo test --workspace` 通过

## 2. T2n · 考古测试名去叙事化改名（断言体零触碰）

- [x] 2.1 改名 `git_op_finished_envelope_is_retired_and_op_notices_name_action`
      → `git_op_finished_pushes_op_notices_naming_action`（src/service_layer.rs），
      验证：旧名 grep 为空、同测试 `cargo test git_op_finished_pushes` 通过
- [x] 2.2 改名 `embed_data_plane_bypasses_envelope` → `embed_data_plane_is_direct`
      （src/app.rs），验证：旧名 grep 为空、同测试通过
- [x] 2.3 改名 `git_op_finished_payload_round_trips_and_envelope_has_no_corr`
      → `git_op_finished_payload_round_trips`（workspace-service/contract.rs），
      验证：旧名 grep 为空、同测试通过；随后全量 `cargo test --workspace`
      回归一把（D5 分档测试点）

## 3. T1 · 失实注释改写为现状 + 连带死常量删除

- [x] 3.1 改写 `crates/workspace-service/src/vm/mod.rs` 模块头（:19
      `clear_all_sessions 持 Arc<Router> 直发`）与 `clear_all_sessions` 文档
      （:515-517 `close 经 router 直发 / router/addr 缺位 → no-op`）为现行
      `close_port` 直调语义，验证：该文件 grep `router|Router` 仅剩确证的
      历史叙述或归零，且 `cargo test -p workspace-service` 通过
- [x] 3.2 改写 `src/service_layer.rs:896-902` 清场历史块（`经注入的 router
      直发` / `逐 id KIND_CLOSE 循环`）为 `WorkspaceVM::clear_all_sessions`
      经 `ClosePort` 直调的现状描述，验证：该块 grep `router|KIND_CLOSE`
      为空，且 `cargo test --workspace` 通过
- [x] 3.3 删除 `crates/contracts/src/shared.rs:133` 死常量 `KIND_CLOSE`
      （全仓零活引用）及其文档注释，验证：`grep -rn KIND_CLOSE --include=*.rs`
      全仓为空，`cargo build` 零警告（D2 编译期兜底）

## 4. T2 · 纯考古句出清（逐文件过目，非批量正则）

- [x] 4.1 `src/service_layer.rs`（37 命中的约半数）：按 D3 判定线逐条处置
      "envelope 入站臂退役""corr 台账退役"类死物叙述，保留仍解释现状的半句，
      验证：复扫该文件命中逐条可归入 T3 tag 骨架或现状解释，`cargo test` 通过
- [x] 4.2 `src/app.rs`（19 命中的约半数）：同上处置（含 2460/2540/3318 三处
      测试文档中的 trace/envelope 叙述），验证：同 4.1，`cargo test` 通过
- [x] 4.3 服务 crates（workspace/agent/asset/missive/cpp/lua 的
      contract/service/vm/pairing/lib 头注释）：删"自旧 Envelope 驱动版搬壳
      /语义逐字对齐旧 envelope 版 / 原 envelope 版靠信封 from 身份"类句子，
      保留 change-tag 骨架，验证：逐文件 grep 剩余命中均为 T3/T4，
      `cargo test --workspace` 通过
- [x] 4.4 其余零散文件（src/main.rs、project_model、shell/*、log_viewer、
      launcher/history、theme_preference、debug/*、vm_lifecycle_tests、
      embed_spikes、logging/*、contracts/lib+payload、service_layer/test_sessions、
      bus_health、asset/missive 各 view）同线处置，验证：全仓 grep 复扫产出
      **对照清单**——每条剩余命中标注 T3 骨架或 T4 白名单编号，人工过目

## 5. 收口验证门（D6 五门）

- [x] 5.1 `cargo test --workspace` 561/0 ×2（改名不改数），验证：两轮输出
      `561 passed / 0 failed`
- [x] 5.2 `cargo build` 零警告 + `cargo clippy --locked` exit 0 且
      warning ≤ 160，验证：命令输出
- [x] 5.3 `KIND_CLOSE`、三个旧测试名、`移除本行` 全仓 grep 为空；
      `service-config` 的 `struct Envelope<T>`、`VM_BUS_BANNED`、log_guards、
      tabs_vm 豁免理由完好未触碰，验证：grep 对照 + git diff 范围核对
- [x] 5.4 `openspec validate --all` exit 0，验证：命令输出

## Workflow follow-up

- 提交（中文 commit，按 T0/T2n/T1/T2 分组列明）并推送 origin/master。
- 归档 `sweep-retired-comments`（inline sync 评估：skip_specs 无 delta，
  直接 mv 至 archive）。
