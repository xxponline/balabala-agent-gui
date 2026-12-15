# Design

## Context

- pi 子进程经 `pi_shell_rs::rpc::process::Transport::spawn_rpc_with` 起，env 以 `Vec<(String, String)>` 叠加在继承环境上（`bridge.env` 已走此通道）；改 spawn 环境不需要动上游 pin。
- 生产 spawn 入口唯一：`src/vm/mod.rs::spawn_pi_session` → `RpcSessionIo::spawn_with_bridge_and_bin`（`crates/agent-service/src/rpc_io.rs`）；测试工厂走 `spawn_with_bin`（`src/vm/test_sessions.rs`）。两条入口最终都汇到 `RpcSession::spawn*`。
- 失败现场（proposal）：`/Users/…/.bun/bin/pi` 是 symlink → `#!/usr/bin/env node` 的 JS；node 在 nvm 目录，只在 `.zshrc`（interactive shell）里进 PATH。`zsh -lc`（login-only）**拿不到**，`zsh -ilc` 才有——已实测。
- 测试构建大量 spawn 假 pi（`tests/fixtures/fake_pi.rs`，rustc 编译的原生 exe），测试确定性纪律（`test-hermeticity` 邻域 + add-global-settings D3「测试不随环境漂移」）要求测试路径不跑用户 shell。
- 现有优先序契约（spec `global-settings`: configured > `PI_BIN` > 平台解析）只管**用哪个二进制**，本 change 不动它。

## Goals / Non-Goals

**Goals:**
- Finder/Spotlight 启动的打包 app 能正常创建会话（shebang 解释器可解析）。
- 降级安全：shell 探测任何失败都不新增失败面，行为回退到今天。
- 测试路径零 shell 副作用、零环境漂移。
- 合并逻辑可无头单测。

**Non-Goals:**
- 不修上游探活错误吞 stderr 的可诊断性缺陷（proposal Impact 挂账，等上游修）。
- 不改二进制解析优先序（`global-settings` 不动）。
- 不为 Windows 增强 PATH 解析（既有 `find_pi_on_path` 语义不变）。
- 不缓存/持久化 shell PATH 到磁盘（进程内即可）。

## Decisions

**D1 — 注入点在 `rpc_io` 的 spawn 缝，env 走既有 `bridge.env` 同通道。**
在 `RpcSessionIo::spawn_with_bin` / `spawn_with_bridge_and_bin` 起进程前计算补全 PATH，以 `("PATH", merged)` 追加进传给 `RpcSession::spawn_with_env` 的 env 切片（`spawn_with_bin` 无桥时改走 `spawn_with_env` 空桥形态）。备选：改上游 `pi-shell-rs`（否：pin rev 纪律，改动面大且换 pin 成本高）；在 `std::env::set_var` 改进程全局 PATH（否：污染进程环境、影响所有子进程与测试并行性）。

**D2 — 发现是"按需"的：仅当 shebang 解释器在继承 PATH 中不可解析时才探测用户 shell。**
读解析出的 pi 二进制（symlink 逐层解到真实文件）首行 shebang：`#!/usr/bin/env <interp>` 且 `interp` 不在继承 PATH → 触发 shell 发现；原生二进制（如测试假 pi exe）或解释器已可解析 → 完全不触发。收益：测试路径天然零 shell 副作用（假 pi 是原生 exe），生产常驻进程只在首个真会话付一次成本。备选：每次 spawn 无条件合并 shell PATH（否：测试必跑用户 shell，违反确定性纪律；且多数 spawn 无收益）。

**D3 — shell 发现：`$SHELL -ilc 'printf "\036PI_PATH\036%s\036" "$PATH"'` 一次性探测，`OnceLock<Result<Option<String>, _>>` 缓存（失败也记住，不重试）。**
`-ilc` 三个旗标缺一不可：`-i` 让 zsh/bash 读 `.zshrc`/`.bashrc`（nvm/bun 住这里），`-l` 兜住 `.zprofile`。输出用 RS（`\036`）哨兵包裹提取（shell 启动文件可能往 stdout 打噪音；不用 NUL——`printf '\0'` 各 shell 语义不一，RS 可靠且同具噪音隔离力）。shell 取 `$SHELL`，空/不可执行回退 macOS `/bin/zsh`、其余 `/bin/sh`；非 POSIX 族 shell（fish/nushell 等，按 `$SHELL` 文件名判）直接判失败走降级——它们的 `-ilc`/`$PATH` 语义不同，猜错比不猜危险。探测子进程：捕获 stdout、丢弃 stderr、限时（如 5s，`try_wait` 轮询 + 超时 kill）。备选：解析 `.zshrc` 文件（否：方言太多）；`path_helper`（否：只覆盖 `/etc/paths`，不含 nvm）。

**D4 — 合并顺序：shell PATH 各目录在前（用户工具链优先），继承 PATH 去重追加；bin 所在目录与其 symlink 真实目标目录附加在尾部（也在去重范围内）。**
去重按目录字符串首次出现胜出。纯函数 `merge_path(shell_path, inherited_path, bin_dirs) -> String`，无 IO、可注入单测。

**D5 — 失败语义：发现失败只 `log::warn!`（走 logging 体系），spawn 照常。**
唯一新增 env 为 bin 目录项（无条件、无探测依赖），即使发现失败 spec 的 binary-directory 行为仍成立。探测失败**不**弹 notice（spec: 只进日志）。

**D6 — 模块落位：`crates/agent-service/src/launch_env.rs`。**
spawn 环境装配与 `rpc_io` 同 crate 同缝（备选：`src/host/`（否：那是 GUI 宿主半边，agent-service 自身测试也走这条 spawn 缝，放本 crate 免跨 crate 注入）。结构：`merge_path`（纯）+ `shebang_interpreter`（纯，读首行）+ `needs_shell_path`（纯判据）+ `shell_path_discovery`（IO，OnceLock 缓存）+ `augment(bin) -> Vec<(String,String)>`（组装，唯一对外口）。

## Risks / Trade-offs

- [用户 shell 启动文件慢/卡（nvm 加载可到数百 ms）] → 仅按需触发 + 每进程至多一次 + 5s 超时 kill，超时即降级；阻塞发生在 spawn 缝（已有 15s 探活阻塞先例，S6 记录口径）。
- [shebang 形态多样（`#!/usr/bin/env -S node --flags`、多行、无 shebang）] → 解析保守：只认首行 `#!/usr/bin/env <单 token>`；其余一律视为"不需要发现"（安全侧：至多退化为今天行为）。
- [shell 输出噪音污染 PATH 提取] → NUL 哨兵包裹 + 取哨兵间内容；提取不出 → 按发现失败降级。
- [合并后 PATH 过长或含重复语义目录（symlink 别名）] → 字符串级去重即可，代价只是 PATH 略长；不追求 realpath 归一（过度设计）。
- [CI/其他用户机器上 `zsh -ilc` 读到花哨 .zshrc（打欢迎语、改终端标题）] → 只取哨兵间内容 + stderr 丢弃；副作用限于一个一次性子进程，与终端启动同级。
- [测试假 pi 未来若改成脚本形态会意外触发发现] → `needs_shell_path` 判据在测试中直接覆盖纯函数验证；测试 spawn 全走原生 exe 是既有夹具纪律（fake_pi.rs 注明"不依赖平台 shell"）。

## Migration Plan

无数据迁移。行为增量对现有用户只表现为"以前失败的场景现在成功"；回滚 = revert。发布前人工验收：打包 `.app` 从 Finder 启动 + 创建会话（nvm node 的 pi）成功即达标。

## Open Questions

- 上游 `pi-shell-rs` 探活报错带 stderr 尾部的修复时点（挂账在 proposal Impact，不阻塞本 change）。
