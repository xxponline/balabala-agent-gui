# Tasks

## 1. 升 pin 与编译对齐

- [x] 1.1 在 `pi-shell-rs` 仓取当日远端 tip 并记下 sha —— 验证：`git ls-remote
      origin master` 输出的 sha 与 `git -C <pi-shell-rs> rev-parse origin/master`
      一致，且该 sha 在远端可取（`git fetch origin <sha>` 不再报 `not our ref`）
- [x] 1.2 把 `pi-shell-rs` 的 `rev` 由 `7dc431ea…` 改为 1.1 的 sha —— **两份
      manifest 同改**（`Cargo.toml:43` + `crates/agent-service/Cargo.toml:24`，
      后者是实施中发现的第二处声明，其文件内注释已写明"两处必须同一 source id"）
      —— 验证：`grep -rn 'pi-shell-rs = {' --include=Cargo.toml .` 两处均显示新 sha，
      且两文件全都不再出现 `7dc431ea`
- [x] 1.3 重解析依赖并核对 `Cargo.lock` 差异 —— 验证：让 cargo **自动最小更新**
      （`cargo metadata`，见 design D7）后 `grep -A2 'name = "pi-shell-rs"'
      Cargo.lock` 的 `source` 行为新 sha、全 lock 无 `7dc431ea`；
      `git diff --stat Cargo.lock` **恰为 1 行**（即 pin 本身），
      `cargo metadata --locked` exit 0
- [x] 1.4 全仓编译通过；若上游签名变化导致编译错，就地适配那 6 个符号的调用点
      （`RpcActor` / `RpcSession` / `GPUIAgentTerminal` / `CommandSender` /
      `resolve_binary` / `ResponsePolicy::RequireSuccess`），不改任何行为
      —— 验证：`cargo build --workspace` exit 0

## 2. 全量回归与红的归类

- [x] 2.1 跑全量测试并记录与基线的差 —— 验证：`cargo test --workspace` **EXIT=0**，
      汇总 **601 passed / 0 failed / 0 ignored**（33 个测试目标全 `ok`，无编译
      警告）。与上一次基线 **550 / 0** 相比 +51 passed、failed 持平 0。
      **归因限制**：550 是 2026-12-02 记的，其后归档了 11 个 change；且旧 pin
      `7dc431ea` 远端不可取、无法在旧 pin 上重跑对照 —— 故 +51 **不能归给本次
      升级**，本次可得的结论只有「新 pin 下全量绿」
- [x] 2.2 每条红按 design D2 三类归类，且**不许直接改断言** —— 验证：**零条红**
      （failed = 0），逐条记录为空集；D2 的三类判定本次无对象，`git diff` 中
      **未改动任何测试或断言**
- [x] 2.3 类 ③ 的条目只登记不实现 —— 验证：**条件不成立**（无红 → 无类 ③），
      本 change 未新增或改写任何 `openspec/specs/` requirement 文本
- [x] 2.4 若存在类 ②，确认改动只落在调用点或本仓守卫的**判定依据**上
      —— 验证：**条件不成立**（无类 ②）；`git diff` 确认无断言改动

## 3. 门与收口

- [x] 3.1 跑打印门（必须排在 1.3 之后）—— 验证：
      `cargo clippy --workspace --all-targets --locked` **EXIT=0**（0 error、
      0 条 `print_stdout/print_stderr` 违规；实际告警 128 条，属存量、不在本
      change 范围）
- [x] 3.2 记录 `allow_parking` 规避是否仍被需要（design D5）—— 验证：
      **结论：仍需，本轮不动**。依据：本仓 `src/app.rs:1722` 用的是
      `GPUIAgentTerminal::from_parts()`，它固定传 `SinkMode::Auto`
      （上游 `terminal.rs:607`）→ `installs_pumps()=true` → 两条泵照装、
      跨线程唤醒照在。上游给的替代是 `from_parts_with_sink(…, SinkMode::Manual)`
      + `advance_ui_events()` 手动推进，换它是**另一套推进语义**，属独立改动。
      注：上游 `embedder-contract`「唤醒机制由调用方选择」的 "MUST NOT 要求
      调用方禁用其测试调度器的非确定性检测" 覆盖的是选 `Manual` 的调用方，
      本仓选 `Auto` 不在其内。撤与不撤都不在本 change 内动手
- [x] 3.3 提交 —— 验证：commit `9394a7d` 信息为
      `chore(deps): 升 pi-shell-rs pin 至 0381823b…（对齐远端 + 全量回归）`，
      `git show --stat` **恰为 3 个文件 3 行**（`Cargo.toml` / `Cargo.lock` /
      `crates/agent-service/Cargo.toml`），无 2.x 适配改动（编译零错、无需适配）
- [x] 3.4 push 后确认 CI —— 验证：`9394a7d` 对应的 `.github/workflows/lint`
      run **#18 = `completed / success`**（约 4 分钟，非 `cancelled`，
      未踩 macOS runner 排队超时先例）
