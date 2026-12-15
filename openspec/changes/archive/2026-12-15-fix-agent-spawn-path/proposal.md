# Proposal

## Why

打包成 macOS `.app` 后从 Finder 启动，创建会话失败：`无法启动 pi (…/pi): pi 探活失败 (get_state): transport: stdout closed`。

根因：GUI 进程从 Finder 启动时只拿到 launchd 最小 PATH（`/usr/bin:/bin:/usr/sbin:/sbin`），不含用户交互 shell 才有的工具链目录（nvm 的 `node`、bun 等）。`pi` 入口是 `#!/usr/bin/env node` 脚本，子进程 shebang 解析找不到 `node` 立即退出，探活只看到 stdout 关闭。同一台机器从终端启动一切正常，因为终端 PATH 已含 nvm。这不是打包缺陷，是 spawn 子进程环境的 PATH 缺损；今天任何以脚本形态安装的 agent（依赖 node/bun/python 等解释器）在 GUI 启动路径下都无法运行。

## What Changes

- 新增 spawn 环境装配：创建会话起 pi 子进程时，向子进程 env 注入**补全后的 PATH**——以用户 login+interactive shell 的 PATH（`$SHELL -ilc 'printf %s "$PATH"'` 一次性探测，进程内缓存）为主，当前进程 PATH 去重追加，另补解析出的 pi 二进制所在目录（含 symlink 真实目标目录），使 shebang 解释器与 agent 工具链可被找到。
- shell PATH 探测失败（shell 缺失/超时/非零退出/输出不可用）→ 不改 env、行为与今天逐字节一致，仅记 warning 日志；不引入新的失败面。
- 装配逻辑可无头单测（shell 输出注入式纯核心 + 真实 spawn 辅助验证）；Windows 不走 shell 探测路径。
- 上游 `pi-shell-rs` 探活报错吞掉子进程 stderr（真实死因 `env: node: No such file or directory` 不可见）的可诊断性缺陷**不在本 change 修复**（改动面在 pin 的上游 rev），记入 Impact 挂账。

## Capabilities

### New Capabilities

- `agent-spawn-env`: 会话 spawn 时 pi 子进程环境（PATH 补全、env 注入、探测失败的降级语义）的装配契约。

### Modified Capabilities

（无 —— `global-settings` 的二进制解析优先序不变；本 change 只改解析出的二进制起进程时的环境，不改"用哪个二进制"。）

## Impact

- `crates/agent-service`：`rpc_io.rs` spawn 路径追加 env 注入；新增 `launch_env`（或等价模块）承载 shell PATH 探测 + 合并纯核心。
- 受影响行为：所有形态的 pi spawn（生产工厂 `spawn_with_bridge_and_bin` / `spawn_with_bin`）——测试工厂、无桥形态是否同样注入由 design 定。
- 日志：探测失败新增 warning（走 `logging`，不 print）。
- 无 API/协议破坏；`pi-shell-rs` pin 不动。
- **挂账（本 change 不修）**：上游探活失败错误信息应带子进程 stderr 尾部，否则 `env: node: …` 这类真死因不可见——建议上游 `pi-shell-rs` 修，本仓换 pin 后受益。
