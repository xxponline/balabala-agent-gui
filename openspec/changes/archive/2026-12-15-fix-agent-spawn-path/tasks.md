# Tasks

## 1. launch_env 纯核心（无 IO 面）

- [x] 1.1 新增 `crates/agent-service/src/launch_env.rs`：实现纯函数 `merge_path(shell_path, inherited_path, bin_dirs) -> String`（shell 目录在前、继承去重追加、bin 目录尾部去重），随 `lib.rs` 挂出模块；单测覆盖顺序、去重、空输入，`cargo test -p agent-service launch_env` 全绿
- [x] 1.2 同模块实现纯函数 `shebang_interpreter(bytes) -> Option<&str>`（只认首行 `#!/usr/bin/env <单 token>`，其余形态回 `None`）+ `needs_shell_path(bin_path, inherited_path)` 判据（原生二进制/解释器可解析 → 不触发）；单测覆盖：`#!/usr/bin/env node` 缺 node、已有 node、`#!/usr/bin/env -S …`、多行/无 shebang、symlink 首行读取，`cargo test -p agent-service launch_env` 全绿
- [x] 1.3 实现 `bin_dirs(bin_path) -> Vec<PathBuf>`（bin 所在目录 + symlink 逐层解出的真实目标目录，去重）；单测覆盖直接路径与两级 symlink，`cargo test -p agent-service launch_env` 全绿

## 2. shell PATH 发现（IO 面，进程内一次）

- [x] 2.1 实现 `discover_shell_path()`：`$SHELL -ilc` 哨兵提取（空/不可执行回退 `/bin/zsh`；fish/nushell 按文件名判失败降级），stdout 捕获、stderr 丢弃、`try_wait` 轮询限时 5s 超时 kill；结果（含失败）入 `OnceLock` 缓存，失败不重试；单测用注入假命令验证提取/噪音隔离/超时/失败缓存，`cargo test -p agent-service launch_env` 全绿
- [x] 2.2 实现唯一对外口 `augment(bin: &str) -> Vec<(String, String)>`：`needs_shell_path` 为真才触发发现，发现失败 `log::warn!` 一条（走 logging，不 print）；组合出 `("PATH", merged)` 返回；单测覆盖触发/不触发/降级三分支的返回值与零副作用，`cargo test -p agent-service launch_env` 全绿

## 3. spawn 缝注入 + 验证

- [x] 3.1 `crates/agent-service/src/rpc_io.rs`：`spawn_with_bin` 与 `spawn_with_bridge_and_bin` 起进程前取 `launch_env::augment(bin)` 追加进 env（`spawn_with_bin` 改走 `spawn_with_env` 空桥形态合并 env），既有行为零改动；`cargo test -p agent-service` 全绿（bridge_injection 等 e2e 不回归）
- [x] 3.2 新增 spawn 级验证：起假 pi（`tests/fixtures/fake_pi.rs` 的 rpc 假 pi）断言子进程实际拿到补全后的 PATH（假 pi 落盘 env 或经协议回读）+ 原生 exe 形态不触发 shell 探测；`cargo test -p agent-service` 全绿
- [x] 3.3 `cargo test --workspace` 全量回归 + `cargo clippy` 零新告警（workspace `print_stdout`/`print_stderr` deny 不破）

## 4. 人工验收

- [x] 4.1 打包 macOS `.app`，Finder 启动（不经过终端），用 nvm node 的 pi 创建会话成功、探活通过；`Docs/pending-decisions.md` 另册挂账「上游探活报错应带子进程 stderr 尾部（pi-shell-rs）」一行

## Workflow follow-up

- 归档本 change 前跑 `openspec validate --strict`，归档后同步主规格 `agent-spawn-env`。
