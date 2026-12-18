# Pending Decisions

记录当前 demo 阶段先简化、但未来需要重新评估的设计权衡。

最近一次对齐: 2026-12-10 —— **清理已消解条目, 一次移除 14 节**：
- 对账判定"已消解但从未销号" 5 节: 统一 sidebar 事件处理器 / 右 dock 关闭后
  本会话无法恢复 / kameo INFO 淹没 / `set_center` 首次换底 / 只读 viewer
  主线程同步读盘 —— 这五节留着会骗人去修已修好的东西（其中 `set_center`
  那条经核实**从记下那天就是死代码**，bug 构造不出来）；
- 文档自标已结 9 节: println!/print! 清理（含其"已定路线"与落地记录）、
  终端尺寸 resize、Agent 关闭的优雅退出、rfd 文件夹选择、持久化路径选择、
  一步切 pane focus、pi-shell-rs Tab 键、文件树过滤配置界面、三条 GUI 测试。

**随之丢失、不再有档的事实**（原本只记在 println! 节里）：① CI macOS
runner 排队 15 分钟会 `cancelled`（不是 clippy 红）的先例；② "clippy 豁免
看编译单元不看文件名"的双条件真值表。需要时重查 `git log -S` 或上游文档。

文件只留**真正待决**的 18 节。

最近一次对齐: 2026-11-30 (change `embed-gpui-agent-terminal` 落地后) ——
渲染层换代波及节逐节重写/改述, 受影响条款对照 `openspec/specs/agent-shell`。
上一次: 2026-11-19 (change `agent-service` 落地后), 对照 `openspec/specs/`
七份主 spec (原五份 + service-lifecycle / service-routing)。
再上一次: 2026-11-15 (embed-pi-shell 换代)。

## CI 三平台测试矩阵 (跑测试那一刀)

**状态**: 待立项 (2026-12-02 从 print 挂账拆出; 本次 print change 只含
lint job, 不含跑测试)。

**当前选择**: 仓里目前**没有任何 workflow** (`.github/` 不存在), 全量回归靠
本机 `cargo test --workspace` (上次基线 485/0)。C-3 拟加的 lint job 不跑
测试, 只钉 print 回归。

**未来需要重新评估的信号**:
- 要发版 / 多人接手, 需要"改动即全量回归"的红绿可见性
- Windows 基线再次漂移 (先例: `fix-windows-test-baseline` 20 红、
  `fix-nonmacos-embed-test-compile`、假 pi 夹具跨平台移植 12 红)

**要做的事 (立项前须先 spike 定死三件事)**:
- macOS runner 上 `gpui-kit` `test-support` 的无头窗口能否起 (Metal 可用性)
  —— 这是整个矩阵的咽喉, 5 分钟可见分晓
- Linux: 需要哪些系统库 / 是否要 xvfb, 无头窗口与 X11 的关系
- 墙钟预算: 485 条测试 × 三平台, 加 gpui 全量编译时长 (target 缓存 or
  sccache 策略); `target/` 下已有 `x86_64-pc-windows-msvc` /
  `x86_64-unknown-linux-gnu` 说明交叉构建已在做

**备选方案**:
- A: 只 macOS 跑测试 + 三平台跑 clippy (最省, 覆盖大部分回归面)
- B: 三平台全量矩阵
- C: 不做矩阵, 发版前手工三平台冒烟 (现状)

## clippy 既有告警 109 条 / 是否走 `-D warnings`

**状态**: 待立项 (2026-12-02 从 print 挂账显式拆出)。

**当前选择**: print change **不动**这 109 条。实测 HEAD 基线 = 2 error +
109 warning; 清掉 2 error 即 exit 0 —— 存量告警与门绿不绿无关, 只有当 C-3
升级成 `-- -D warnings` 时才变硬前置。

**成分** (按 `cargo clippy --workspace --all-targets` 归类):

| 告警 | 条数 | 性质 |
|---|---|---|
| let-binding has unit value | 35 | 测试里 `let x = …()` 返回 () |
| `if` 可折叠 | 19 | 机械 |
| 多余引用 (立即被解绑) | 8 | 机械 |
| `AnyWindowHandle` 同型转换 | 5 | 机械 |
| `assert_eq!` 比字面 bool / clone 造 slice / 复杂类型 / 未用 `cx` / **non-binding `let` on a future** / Default 后字段赋值 / doc 列表缩进 | 4/4/3/3/**3**/3/3 | 长尾 |

分布: `balabala-agent-gui` bin 测试目标 64 (**大头在测试码**) ·
solution-service 18+10 · service-manager 8+7 · lua 4+4 · cpp 4+3 ·
agent-service 3 · logging 1+1 · asset 2 · service-plugin 3+2。

**未来需要重新评估的信号**:
- lint job 想升级成 `-- -D warnings` (那一刻本条变硬前置)
- 某类告警开始掩盖真问题 —— 尤其 **non-binding `let` on a future (3 条)**:
  `let _ = async { … }` 不 await 是潜在行为 bug 而非风格问题, 建议不论是否
  立项都**优先单看**

**要做的事**:
- 先 `cargo clippy --fix --workspace --all-targets` 吃机械的 (--fix 自报
  可修: bin 测试 53 / bin 7 / solution-service 9+7 / cpp 3 / manager 3 /
  lua 2 / asset 2 / logging 1+1 …), 余下手改
- 每类一个 commit, 不与行为改动混; **改完必须全量跑** —— 大头落在刚归档
  change 留下的守卫测试里

**备选方案**:
- A: 一次性清全 109 (diff 95% 是鸡毛蒜皮, 会淹没真修复 —— 不推荐合进 print
  change)
- B: 只清非测试目标 (lib/bin 侧 ~40 条), 测试侧留着随各 change 顺手清
- C: 逐类清, `-D` 按类分批加 (最稳, 但需要 CI 先在)

## 日志管线的两处规格偏差 (JSONL 空行 / 依赖记录空 tag)

**状态**: 待立项 (2026-12-02 探索发现; 与 print 清理不同议题, 故单独挂账)。

两处都是**翻真实落盘文件**时撞见的, 数据源
`~/Library/Application Support/com.balabala.balabala-agent-gui/logs/`。

### 偏差一: 每条记录后跟一个空行

- **证据**: 文件尾字节 `... 227d 0a0a` (`}\n\n`); 单文件 4 条记录 / 8 行
  (其中 4 行是空行)
- **根因 (已定位)**: `flexi_logger/src/util.rs:169` 的 `write_buffered()` 在
  调完我们的 `format` 回调后**总是**再 `write_all(b"\n")`; 而
  `crates/logging/src/funnel.rs` 的 `json_format()` 自己已 `line.push('\n')`
  → 双换行 (递归日志那条分支 :191 同样如此)
- **↔ spec**: "Every record is a structured JSON object" —
  "SHALL be **exactly one line** containing a JSON object"
- **影响面**: ring 不受波及 (存 `LogEntry` 对象, 不经换行); 查看器无感;
  `jq` 容忍空行, 但严格 JSONL 逐行 `json.loads` 的外部工具会踩
- **修法**: 一行 —— `json_format()` 不 `push('\n')`, 交回 flexi 追加;
  验收加一条守卫: 文件行数 == 记录数
- **为什么不顺手修**: 与 print 清理不同议题; 且它需要的是**新守卫测试**
  (行数 == 记录数), 那属于 logging capability 的 testable 行为, 应随
  本项自己的 spec 补强一起走

### 偏差二: 依赖记录 `tag:""` / `target:""`

- **证据**: 全目录 15 条, 每个会话文件恰好 1 条, 全为 gpui 的
  "handling active status change for window WindowId(Nv1): window not
  found" (`file` 指向 `gpui-pre-0.3.11/src/window.rs:2202`)
- **根因 (在上游, 已读到源码)**: `gpui-pre-util-0.3.11/src/lib.rs:306`
  `log_error_with_caller()` 用**调用点文件路径**推 target ——
  `file.split_once("crates/")` 再 `split_once("/src/")`; 其注释自述
  "In this codebase all crates reside in a `crates` directory"。而注册表
  构建路径 (`.../index.crates.io-*/gpui-pre-0.3.11/src/window.rs`) **没有
  `crates/` 段** → None → target = ""。即: 上游的路径推定假设只对其自己的
  workspace 布局成立, 发布给 crates.io 后静默失效。
- **我们只是顺从**: `tag_for("")` = "" (`crates/logging/src/entry.rs`);
  漏斗无需错 —— 但 spec 要求在我们这侧失守
- **↔ spec**: "DisplayTag identifies the emitting crate" —
  "Each record's `tag` SHALL identify the crate that emitted it"
- **备选方案**:
  - A: `entry_from` 加**回退链** —— target 空且 file 有 → 从路径提 crate 段
    (注册表形态 `<name>-<semver>/src/`, workspace 形态 `crates/<name>/src/`)
    → tag = `gpui-pre`; 再退 → `unknown`。十行内, 且让**所有**空 target
    依赖受益 (不只 gpui)
  - B: 只退常量 `unknown` / `dependency` (诚实但丢信息)
  - C: 改 spec 措辞, 承认 tag 是 "best effort from target" (把限制写进去)
  - D: 向上游提 issue: 路径推定应加注册表形态回退 (治本, 但在别人仓里)
  - **倾向 A + D**: A 是我们的义务 (规格由我们守), D 是源头。注: 上游 pin
    会跟进, A 的回退链在上游修后仍无害 (target 非空即不走)
- **未来需要重新评估的信号**:
  - 日志查看器想做"按 tag 分组/过滤" (空 tag 会成为最大的一组噪声)
  - 上报类 ERROR 变多, 需要按来源自动开书信 (missive) —— 那要 tag 可靠

### 附带发现 (与本项同数据源, 但属另一议题)

那 15 条 `window not found` 的时间戳 **不在启动瞬间**: 六个会话文件里
分别在 `init` 之后 14s / 31s / 70s / 2m05s / 3m38s / 20m12s, 每文件恰好
1 条。即它**不是**
change `launcher-startup` "交棒延迟一拍摘窗" 修的那一类 (11-30 记 4.2 冒烟
通过)。

**根因查明 (2026-12-14 复盘, 两次复现均为关主窗/退出时刻)**: 关窗时
AppKit 派发 `windowDidResignKey:` → gpui-pre-macos
`window_did_change_key_status` 把 `activate_callback` 经
`foreground_executor.spawn(...).detach()` **延后一拍**执行; 回调落地前关窗
流程已把主窗从 `App::windows` (slotmap) 摘除 → `update_window_id` 查无 →
`gpui-pre window.rs:2202 .log_err()` 打出本 ERROR, 紧随其后
`LastWindowClosed` 退出 (复现: 开窗后 5.6s / 51s, 均为进程退出前最后一行
日志)。ID 恒为 `2v1` 的原因: slotmap idx0 是哨兵槽 → Launcher=`1v1`、
主窗=`2v1` —— 报错者是**主窗**; Launcher 的同款竞态已由 `handoff()` 的
32ms 延后摘窗修复 (故不再见 1v1)。更正上段旧推测: 窗仍在表内时 update
成功不报错, **只有摘窗才触发**, 单纯失焦不会。

**判决: 接受现状** —— 被跳过的 active/bounds/refresh 更新全部作用于已销毁
的窗, 零功能影响, 代价仅每次退出一行误导性 ERROR。备选 (均未采用):
上游 gpui-pre 回调先查句柄存活 (fork+patch, 受 gpui-kit pin 链约束)、
logging 按 file 过滤 (脆, 可能误伤 gpui 其它 ERROR)。

## 多 agent 的 IO 调度

**当前选择 (2026-11-30 更新, 随 `embed-gpui-agent-terminal` 换代)**: 宿主
零帧管线、零输入转发 —— 会话内容由上游 pi-shell-rs 的 `GPUIAgentTerminal`
GPUI 组件直接渲染:
- 每会话一个常驻组件 (绑定经服务控制面建立; 切换不 detach/不重订阅/不重载),
  缓冲与绘制全部组件自持, 宿主不 drain 任何帧;
- 输入不经宿主转发: 键盘/IME/滚轮/点击由组件自有 key/mouse 语义处理
  (spec: Keyboard input forwarding、原生控制台渲染);
- 尺寸由组件自有 text metrics 推导, 宿主无网格概念, 无双端 resize 同步;
- 线程: 每会话 ~5 线程 (embed 事件循环 + RPC 泵/读写) 归上游 embed 实现,
  宿主侧只余服务侧 RPC 线程。

**上一版 (2026-11-19, `agent-service` 换底)**: embed 线程模型不变
(每 session 一条 embed 事件循环线程 + RPC 泵/读写线程, 约 5 线程/session;
`AnsiBuffer` 共享无界注入不变), 但**所有权与帧 drain 归 AgentService**:
- 会话本体 (`EmbeddedApp`) 由服务持有; 服务 50ms 自 tick drain (take_ansi
  所有权取走 → `FrameBytes` 全推 GUI mailbox), 输入后另有 8/16/24ms 三拍
  补采 6 拍 (8..48ms) + GUI 快泵窗 80ms (手动验收长尾回改, 见 change
  design D5);终版实测: 打字回显 9-18ms, 喂帧 process ≤0.5ms;
- GUI `start_update_loop` 不再 drain 会话, 只消费 ServiceLayer mailbox
  (kick_input_drain 语义 = 消费侧快泵); 自发输出为 50ms+50ms 双相位
  (结构上 ≤100ms, 连续输出有帧合并红利);
- 输入 (键/滚轮/点击/文本) 改经 Router tell → 服务转发 embed `UiEvent`
  (embed 侧通道与注入语义不变); vt100 渲染 parser 迁 AgentTerminal 本地
  (每会话一个, 全推喂养, 切换零成本)。
选型理由: 与 embed 架构一致, 实现最简; 50ms 轮询对 TUI 帧粒度够用,
burst 消除了输入后的相位抖动。

**上上版 (2026-11-15, embed-pi-shell)**: PTY 路径已删除; 宿主 50ms 轮询
统一 drain + 输入后 8ms×4 burst。

**为什么这样选**: 组件直渲把渲染/输入/尺寸的全部复杂度封进上游组件,
宿主只管绑定与切换; 零管线意味着无帧轮询相位、无帧中转、无输入转发链,
旧版的相位/补采调参与延迟指标一并失去测量对象。

**未来需要重新评估的信号**:
- session 数到 30+ 时 ~5 线程/session (≈150 线程) 是否成为问题 —— 归属
  上游 pi-shell-rs embed 线程模型, 宿主侧只剩服务 RPC 线程, 立项在上游
- 狂喷输出 (例如粘贴巨量文本) 的洪峰压力 —— 缓冲与重绘在上游组件内,
  宿主不经手 (旧版"采样间隙无界堆积"命题随帧管线删除作废)
- (已销号) 空闲帧显示延迟与输入回显指标 —— 测量对象 (帧轮询管线、输入
  转发链) 已随换代删除, 实测工具一并移除
- (已消解) 长文滚动 vs 原生控制台的差距 —— 原生控制台渲染落地后宿主
  零管线, TUI 架构性差距的根源不复存在 (2026-11-20 终判与其 2026-11-21
  H5 前提修正随上述实测段一并移除)
- mio / epoll 选项已作废 — 不再有 pty master fd

**备选方案**:
- A: 帧就绪时事件驱动通知宿主 (condvar / 回调 → `cx.notify`) — **销号**:
  上游组件自渲染, 宿主不消费帧, 无轮询对象 (旧版定时帧轮询已删)
- B: 帧缓冲改有界 + 背压 / 帧合并 — **销号**: 宿主持有的帧缓冲已随旧
  渲染层删除, 无对象
- C: 线程池化 — 多 session 共享 I/O 线程, 降低每 session 线程数 —
  **改述保留**: ~5 线程/session 的问题移交上游 pi-shell-rs (embed 线程
  模型), 宿主侧只剩服务 RPC 线程; 若立项在上游提

## 键盘输入范围 (Ctrl 组合键)

**当前选择 (2026-11-30 更新, 随 `embed-gpui-agent-terminal` 换代)**:
agent-shell 的 Keyboard input forwarding 逐键列出可交付集合 — 可打印
字符 (含 IME commit)、Enter、Backspace、Tab、四个方向键、PageUp、
PageDown、IME 上屏串 (UTF-8 字符); preedit 由 input editor 本地渲染、
上屏前不达会话 ("SHALL be rendered by the input editor locally and
SHALL NOT reach the session until committed"); 并明确 **"SHALL be
handled by its own key semantics and SHALL NOT be delivered as raw
terminal bytes"** —— console surface 自有快捷键 (清空输入、展开内容等)
走其自有 key 语义, 不作 raw bytes 下发。滚轮 / 点击坐标是另外的独立
requirement。旧版"面板 `handle_key_down` 对 control/platform/function
修饰键早退"已随 GUI 转发层删除 —— 键盘/IME 现由上游组件直处理, 宿主
不再逐键转发。

**为什么仍是这个选择**: 可交付集合仍是 spec 边界 (Ctrl+C 中断、Ctrl+R
翻历史不在集合内); 但 Ctrl 组合的去向已变 — 旧版 GUI 早退使 pi 侧
ctrl 快捷键在 embed 路径下全部不可达, 现由组件自有 key 语义按 pi 的
`key_intent` 路由 (ctrl+c 清空/双击退出、ctrl+d 空闲退出、ctrl+g 外部
编辑器、ctrl+x 复制消息、ctrl+↑/↓ 消息边界跳转、ctrl+home/end 顶/底 —
上游 `gpui_agent::terminal` 路由注释 "ctrl 组合 → 滚动键 → 编辑器"),
均非 raw bytes 下发。Cmd+C 由选区复制占用 (spec: Copy selection with
Cmd+C; 菜单 Edit > Copy 与平台门控绑定走同一框架 Copy action)。

**未来需要重新评估的信号 (立项时须开 spec delta)**:
- pi 生成长回复时, 用户想 Ctrl+C 中断
- 用户想 Ctrl+R 翻历史 / Ctrl+D 退出当前 session

**要做的事 (若立项)**:
- spec: Keyboard input forwarding 的可交付集合开明确例外 (列出允许的
  Ctrl 组合)
- 落点在上游组件 key 路由 (GUI 侧早退已删, 无可改对象): 按白名单把
  Ctrl+字母 映射成对应 ASCII 控制字符 (Ctrl+A=0x01 ... Ctrl+Z=0x1a)
  并交会让
- 注意区分 Cmd+C (复制, 已占用) 和 Ctrl+C (中断), 取决于平台

## 会话与折叠态不持久化

**状态**: 维持不持久化 — change `single-workspace-project-model` 落地时
对齐确认: agent 会话仍**不持久化** (重启即丢是既定语义；项目化后
稳定键 (project root) 虽已具备，恢复仍是独立后置项)；折叠态从
workspace 级改为 **per-project** (`collapsed_projects` 集合)，仍易失
不写盘。

**当前选择**: `.workspaces.json` (legacy, 只读) 只存 workspace 路径
列表 — 其中历史遗留的 `file_tree` 区段不再被读取 (规则源 = 项目根
`.gitignore`); agent 会话与展开/折叠态重启即丢 — spec: "Collapse state and
agent sessions SHALL NOT be persisted"。

**为什么这样选**: 会话恢复要么重开 `pi --mode rpc` 进程要么重放 RPC 状态,
成本高; 折叠态是纯 UI 细节。

**未来需要重新评估的信号**:
- 用户重启后抱怨 "我的 agent 全没了"
- 长任务会话被重启打断, 需要跨启动续接

**要做的事 (若立项)**:
- spec delta: persistence requirement 扩展存储内容 (每会话 = workspace +
  pi-N 名 + 状态; 至少恢复时重新 spawn)
- pi-shell-rs 侧: 新 spawn 即 `pi --mode rpc`, 历史能否接上取决于 pi 的
  会话恢复能力 (`/resume`)
- 写失败红条 / 保留非本区段条款 (workspace-management 已有) 对新字段同样
  适用

## solution 重命名 (改 `name` 字段)

**状态**: 挂账 (2026-12-14, change `solution-config-panel` 落地时记下;
**2026 收窄** —— change `solution-multi-project` 解掉了 path-as-identity
的根因, 本条只剩 `name` 字段的改名; 原 path 只读要求随该 change 的
spec delta 一并 REMOVED)。

**当前选择**: solution 的 `name` **不改** —— 它是身份键
(`SolutionItem.name` / `solution://<name>` 节点 id / `SolutionRow.id` /
edit 签 dedup key / 折叠集键, 五处同源), 改名牵动这些键。**path 不再是
身份**: 它是成员资格, 可在配置签增删 (change `solution-multi-project`
D2/D7), 本条不再管 path。

**为什么仍是这个选择**: 改一个 name 牵动的不只是一行配置 ——
1. **服务侧要新 action**: 现有 `create`/`configure` 都不改 name, 需要一个
   rename 动作 (且要定语义: 目标已存在/大小写各支);
2. **tab key 迁移**: edit 签的 dedup key = 节点 id 逐字
   (solution-config-panel D2), name 一改旧签的 key 就成了陈旧身份 —
   要么迁移 key, 要么关签重开 (design.md Risks "Stale key after external
   file edit" 同源问题);
3. **折叠集跟丢**: `Workspace.collapsed_solutions` 的键也是
   `solution://<name>` (vm/mod.rs), 改 name 后旧行折叠态丢失。

三件都没做, 与其半吊子不如明确不改 —— 所以 name 在 v1 是声明即定的身份。

**根因已解 (change `solution-multi-project`)**: 原条目写 "path 是身份
(`SolutionItem.path` / `solution://<path>` 同源), 所以 path 只读" ——
该 change 把身份移到 `name` (design D2), path 变成可编辑成员, 会话门把
摘除拦在 invoke 边界 (design D6)。**path 不再是任何键的源**, 本条因此
收窄到 name 字段。

**未来需要重新评估的信号**:
- 用户抱怨 "solution 建完就改不了名"
- 需要把 solution 的分组名改成团队/客户名

**要做的事 (若立项)**:
- spec delta: project-model 的 rename 需求 (path 非身份已由 `solution-multi-project` 落地)
- 服务: 新 action + 目标校验 (与 create 的 unique 预检同源)
- 视图: edit 签 key 迁移 (或关签重开) + 折叠集键迁移

## IME preedit 在终端里的预览

**当前选择 (2026-11-30 更新, 随 `embed-gpui-agent-terminal` 换代)**:
preedit 由上游组件的 input editor 本地渲染, 上屏前不达会话 —— 已是 spec
条款 (Keyboard input forwarding: "IME composition in progress (preedit)
SHALL be rendered by the input editor locally and SHALL NOT reach the
session until committed"; 场景 "IME preedit not forwarded")。宿主侧
`ImeEvent::Commit/Preedit/DeleteSurrounding` 转发层已随换代删除 —— IME
全链由组件自理, 无宿主转发可开关; 改语义须开 spec delta。

**为什么仍是这个选择**: 中文输入可用, 预览在 input editor 内即见 (体验
落点从"网格底部补画"移到编辑器自带预览), 无需宿主参与。

**未来需要重新评估的信号**:
- 用户抱怨候选词预览体验与原生终端有差距 (现归上游 input editor)
- 想做光标位置感知 (DeleteSurrounding 要知道光标在哪) —— 现由组件
  自持光标, 宿主无从介入

**要做的事 (2026-11-30 重述)**: 旧版"在 vt100 网格底部画预览行 / 调
parser 删字符"的前提随网格与 parser 删除 —— 预览与 DeleteSurrounding
的落点均在上游 input editor:
- 若预览体验不足: 向上游组件的 input editor 预览路径提改进 (上游立项)
- DeleteSurrounding 的光标感知由组件自理, 宿主侧无对象

## Streaming 活动指示 (badge 视觉反馈)

**当前选择**: 不做 — 维持 spec 三态 (starting / running / exited)。

**背景 (2026-11-09, change `split-ui-modules-dockarea` 6.1 验收)**:
用户报告 "badge 在 streaming 期间没有实时变动"。诊断结论: **badge 无缺陷** —
- 创建后即绿: pi 首帧输出极快 (<100ms), 黄点 starting 一闪而过, 肉眼即"直接变绿";
- streaming 期间不变: running → running **本来就没有状态变化**, spec 无此态;
- quit 变红 (exited): 实时 ✓ (守卫测试 `liveness_no_subscription.rs`
  钉死全链: `SessionIo::liveness()` 三原子位推三态 → `status.tick` 状态
  轮询 → notify → 面板重渲; 旧帧链守卫随渲染层换代删除)。

**未来需要重新评估的信号**:
- 用户明确想要 streaming 时的视觉反馈 (如"让绿点知道它在干活")
- 多 agent 并行时需要区分"哪个在流式输出"

**要做的事** (若立项):
- spec delta: agent-shell 的 status badge requirement 扩展一个活动态
  (或独立 capability), 定义视觉语义 (脉冲/闪烁/透明度呼吸)
- 实现点: 活动态信号须取自上游 (组件流式态 / pi 状态快照) 或 RPC 事件 —
  宿主已无帧消费可联动 (旧帧链联动随帧管线删除)
- 注意: 活动态是**纯视觉**, 不改变三态语义与 quit 行为

**备选方案**:
- A: 绿点脉冲动画 (透明度呼吸, 活动信号有效时启动, idle 停)
- B: 状态点旁小 spinner 字符 (网格内不可行, 只能 sidebar 侧)
- C: badge 数字/计数 (如本次会话 token 流量) — 依赖 pi 状态快照

## 文件树的自动刷新 (焦点重扫 / FS 监听)

**状态**: 当前选择已入 spec (file-tree "Refresh triggers and behavior":
首次加载 / 根路径变化 / 点击 ⟳, 后台扫描不阻塞交互、重读规则、保留展开态;
同 workspace 切 agent 不重扫是独立条款); 焦点重扫 / FS 监听仍待立项
(2026-11-09, change `right-dock-file-tree` 5.x)。

**当前选择**: 三个低频触发 — 首次加载 (根路径出现) / 切换活动 workspace
(根路径变化) / 手动 ⟳ 按钮; 同 workspace 切 agent 不重扫。

**未来需要重新评估的信号**:
- 用户频繁外部建文件后抱怨"要点刷新才能看到"
- 编辑器内改文件, 右树长期陈旧

**要做的事** (按成本排序):
- b: 窗口重获焦点时自动重扫 (零依赖, `did_become_key` 订阅 + 防抖)
- c: notify crate 实时监听 — 需防抖、目录移动事件归并、大树 diff
- 注意: 重扫 = 全量重建权威树, 展开态由面板集合贴回 (design D4) 不丢

## 文件树的惰性扫描 (大仓)

**状态**: 后台扫描已入 spec (file-tree "Refresh triggers and behavior");
默认排除已随 change `file-filter-prune` 改为 dot-only (asset-manager
"Module file enumeration with default dot exclusions"); 惰性扫描本身仍
待立项 (2026-11-09, change `right-dock-file-tree` design D6)。

**当前选择**: 全量递归 + dot-only 默认排除 (只藏 `.` 开头) + 项目根
`.gitignore` 规则 + 后台线程; node_modules/target/build/dist **默认可见**
(想藏就写 .gitignore)。

**未来需要重新评估的信号**:
- 无 `.gitignore` 的超大仓 (依赖/构建目录全量入树) 刷新明显卡顿
- ~~用户要求浏览被排除目录 (如按需展开 node_modules)~~ → **已消费**
  (2026-11-18, change `file-filter-prune`: 六项名单撤销, 依赖目录默认在树)

**要做的事**:
- 首展才扫该目录 (惰性) — 需解决两件事: `is_folder()` 对未扫目录为 false
  (空 children = 假文件, 面板 dir_ids 集合已兜图标, 但语义要补)、展开事件
  驱动的异步插入 + 树重建 (展开态靠面板集合保留)
- 或: 扫描深度上限 + 超限目录显示"展开以加载"

## 右键 "在 Finder 显示" 的跨平台

**状态**: 待立项 (2026-11-09, change `right-dock-file-tree` 4.2)。

**当前选择**: macOS only — `open -R <path>` 子进程; `cfg(not(target_os =
"macos"))` 分支为空操作。file-tree spec 场景措辞即 macOS ("Reveal opens
Finder with that file selected"), 跨平台化需同步改 spec。

**未来需要重新评估的信号**:
- app 要发到 Windows / Linux 用户手里

**要做的事**:
- Windows: `explorer /select,"<path>"`
- Linux: 桌面环境差异大 (nautilus -select 等), 需定义降级 (如打开父目录)
- 落地点: `reveal_in_finder` 的 cfg 分支 (src/tree/mod.rs)

## 中槽 viewer 的覆盖范围 (仅 rs / md)

**状态**: 待立项 (center-slot-multi-tab / md-viewer-toggle 定的 v1 边界)。

**当前选择**: 静态 handler 注册表只挂两个 — `.rs` → 只读代码查看器
(语法高亮, 不可改不可存), `.md` → 双模式查看器 (渲染态默认, 顶栏 toggle
切源码态; 模式不持久化, 重开回渲染态)。其他扩展名 (`.toml` / `.txt` /
图片…) 左键只有选中高亮, 无可见效果 (file-tree: no handler → no-op)。

**未来需要重新评估的信号**:
- 用户点 `.toml` / `.json` / `.txt` 期待预览
- 想看图片 / PDF / diff

**要做的事 (若立项)**:
- 在 `property_detail_manager::HANDLERS` 追加 handler (claims 按扩展名,
  按注册顺序第一个认领者胜出)
- 图片 / PDF 需要新面板类型 + dedup 表登记 (绝对路径为键, center-tabs
  dedup 条款)
- 同步 file-tree spec 的左键场景 (其 "v1: rs" 措辞与 "README.md 无 handler"
  例已落后于 md handler — md 查看器上线后 `.md` 即被认领, 2026-11-15 发现)

## 提问到达的提注意 (书信面板自动展开)

**状态**: 挂账 (2026-12-10, change `add-agent-ask-tool` 探索拆出; 接线前提 =
notice-system 落地 —— 已立项为 change `add-notice-module`, 待实现)。

**当前选择**: v1 **不做**任何提注意 —— 右 dock 关着 (或开着停在资产签) 时
新提问不可见; 兜底只有会话控制台里的工具卡 "已提问 missive #N" (且仅当正看
着该会话)。红条 notice 不掺: 其 spec 锚全是 failure ("Action failures surface
as a named notice"), 信息型消息会把 "红条=出错了" 的读法冲淡。

**未来需要重新评估的信号**:
- notice-system 立项 / 落地 (本条接线前提; 立项 = change `add-notice-module`,
  落地 = 该 change 实现归档)
- 用户反馈 "agent 提问了但没注意到"

**要做的事 (notice-system 之后)**:
- 新提问到达时调 `ShowMissivesPanel` —— 现成单点 `show_right_slot_panel`
  一次做完开坞 → 选书信签 → 焦点交回 active center tab (不抢键盘)
- 只在**到达**时触发一次, 不持续驻留 (用户看过又关掉, 尊重到下一个提问
  到来)
- 同步 dock-layout spec 补一条需求

**备选方案**:
- 红条 notice: 语义污染 (见上), 且显示位 `notice` 清于 `on_open_landed`,
  错过就没了; 连"把面板摆出来"都做不到, 用户还要二次操作
- 徽章 (会话行 / View 菜单): 持久但被动, 要跨域投影 (missive → sessions),
  多会话时才有价值 — 留作 notice-system 之后的增强

## 前台 GUI 进程占用 agent 控制台 (`!` 命令发不进去)

**状态**: 挂账 (2026-12-15, change `add-global-settings` 4.3 冒烟时发现并
确认; **非该 change 引入** —— 三次复现的退出本身全部正常)。

**现象**: 在 agent 控制台里以前台方式启动 `balabala-agent-gui`
(`!cargo run` / 直接跑二进制) 后, 进程按 `QuitMode::LastWindowClosed`
(main.rs)**常驻到所有窗口关闭为止**; 期间该终端被前台进程占住, 新的 `!`
命令发不进去。用户侧观感是 "cargo run 未正常终止", 实为两件事叠加:
1. GUI 应用按设计不退 —— 只有关掉所有窗口才退, 前台进程一直活着;
2. 退出前紧贴一行已判决接受的 `window not found` ERROR (见上文
   "附带发现"), 加剧了"是不是崩了"的误判。

**当时的排查证据** (2026-12-15 09:57 / 09:59 / 10:09 本 worktree 三次
运行): 每次日志均为"启动 → globset 构建(开工作区) → 关窗时刻一行
window not found → 无后续"; 无 panic、无 DiagnosticReports 崩溃报告、
无残留进程, 且下一次运行在上一次 ERROR 后 36s 即可开始 —— **退出本身
正常, 占住的是退出前的等待窗口期**。当时另见主工作树一个 release 进程
跨夜常驻、另一 worktree 有 clippy 在跑 —— 均为并行迭代, 与本项无关。

**要做的事 (择一或并行, 待立项)**:
- A: 约定层 —— 文档写明"GUI 冒烟在独立终端跑, 不占 agent 控制台";
  成本最低, 靠人记 (本次 4.3 即按此法完成)
- B: 启动侧解耦 —— 控制台内启动 GUI 改为后台 + 立即归还控制台
  (`&` / nohup), 但输出去向与 tty 归属要重新理 (前台进程的 stderr
  直通控制台, 后台化后日志只落 JSONL 文件)
- C: 应用侧 —— 加 headless/`--smoke` 自检模式, 让验证类运行不需要人
  守着窗口 (与 CI 三平台测试矩阵那节合流)

**未来需要重新评估的信号**:
- 需要频繁在 agent 控制台里跑 GUI 冒烟, 每次都要手动腾终端
- 第二次出现"未正常终止"误判并去排查不存在的挂起 (本次已花一次排查)
## 会话信任态在本仓界面层的露出

**状态**: 挂账 (2026-12-15, change `agent-launch-trust-menu` 探索定案 D7)。

**当前选择**: 只吃引擎自绘的状态格 —— 上游 `pi-shell-rs` 的 App 在收到信任
报告扩展的 `setStatus` 后，**仅未信任**时占格显示 `project untrusted (/trust)`，
已信任与未知都不占格。该格随 vt100 帧进本仓 console，宿主零代码、零第二真相。

**为什么先这样做**: 上游 `GPUIAgentTerminal` 没有 `trust_state()` / `host` 透传
（实测 `src/gpui_agent/` 零命中，信任槽的写点 `App::set_trust_state` 是私有），
本仓又在 `crates/agent-subsystem/src/rpc_io.rs` 自行 spawn，不经上游三条注入路径。
两条路都不通时，界面层若要显示三态只能去**匹配状态格文案** —— 那文案是上游常量
`App::TRUST_UNTRUSTED_LABEL`，改字即断，等于把上游 UI 抄成自己的解析器。

**上游需要的一件**: `GPUIAgentTerminal` 透传其内部 `HostApi::trust_state()`
（一行 passthrough 即可，槽已由 `with_trust_slot` 接好）。

**未来需要重新评估的信号**:
- 上游加上透传（则本条从"做不到"变"要不要做"）
- 用户反馈"没注意到会话跑在未信任目录"（状态格在 console 里，不在视野中心）
- `+ agent` / `+ agent (trust)` 两入口的实际使用分布（若 trust 被滥用，
  值得在会话行徽章区给一个持久提示）

**要做的事 (有透传之后)**:
- 决定显示位：会话行徽章区（与既有活动三态同排）、console 状态条、还是
  仅 `+ agent` 入口的副标题
- 三态口径照抄上游（未知/已信任不显示，只有未信任显示）—— 本仓不得自行
  推断"未信任"，`None` 与 `Some(false)` 是两件事
- 同步 `agent-shell` spec 补一条需求（现册只写了"界面层不作信任声明"）

**备选方案**:
- 解析状态格文案: 见上，脆且越界
- 本仓自己再注一份信任报告: 要复刻 pi 的判定链（资源探测 / trust.json 最近
  祖先 / defaultProjectTrust / 进程缓存），上游 trust.ts 的注释已明说这条
  弯路不值得走

## 上游探活报错应带子进程 stderr 尾部 (pi-shell-rs)

**状态**: 挂账 (2026-12-15, change `fix-agent-spawn-path` 4.1 另册; 不阻塞
该 change —— 环境缺损本体已修, 本条只关"下次类似故障好不好查")。

**当前选择**: 不修。探活失败的错误面由上游 `pi-shell-rs` (pin rev
a39907a) 构造 —— `pi 探活失败 (get_state): transport: stdout closed`,
真实死因 (`env: node: No such file or directory`) 在子进程 stderr 里被吞。
本次打包 app 无法启动的排障因此绕了远路 (靠 `env -i` 手工复现才定位)。

**为什么只能上游修**: stderr 读取通道 (`Transport::stderr`) 与探活错误
路径都在上游 `rpc/process.rs` / `gpui_agent/actor.rs`；本仓拿到的 `Err`
已是成型字符串, 无从补尾。改动面 = 上游把探活失败时 drain 的 stderr
尾部 (末 2-3 行) 拼进 `ClientError`, 一行 map_err 的事。

**未来需要重新评估的信号**:
- 上游换 pin (换 pin 时顺手提 PR/issue 即可, 成本一次性)
- 再出现一次"报错信息与真因无关"的排障 (两次即值得催上游)

**要做的事 (上游修后)**:
- 换 pin 到带 stderr 尾部的 rev, 全量回归
- 视情况在建会话失败的 dialog 通知框里透出尾部 (今日转发只点名 bin 路径;
  红条 notice 已随 change `retire-notice-merge-dialog` 退役)

**备选方案**:
- 本仓自行 spawn 替代上游 Transport: 改动面大, 且与"会话所有权在上游"的
  结构相悖
- 本仓自行 drain stderr 旁路取证: 会与上游读取端抢通道, 双读者丢数据

## 打包形态 panic 完全不可见 (无提示闪退)

**状态**: 待立项 (2026-12-17, change `fix-packaged-bundle-identifier` 排障时
发现; **非该 change 引入**, 自首次打包起即如此)。

**现象**: 打包 release 形态下任何 panic 都无迹可循 —— 无控制台, 而
`InitOptions.production()` 的 `console` 只在 `cfg!(debug_assertions)` 开,
JSONL 漏斗也只收 log 宏、不收 panic 文本。用户侧观感就是"应用无任何提示
消失"。本次"打包后 Launcher / solution config 原生弹框一弹出即崩"的真死因
(`+[NSOpenPanel openPanel]` 返 NULL → objc2 `none_fail` 主线程 panic → abort)
是靠翻 `~/Library/Logs/DiagnosticReports/*.ips` 的符号栈才捞到的; 若系统没写
崩溃报告 (或 panic 走 unwind 不产生 `.ips`), 这类排障无从下手。

**当前选择**: 不修, 取证靠系统崩溃报告 (`.ips` 符号栈 + `asi`)。

**未来需要重新评估的信号**:
- 再出现一次"无提示退出"要靠翻 `.ips` 才能定位 (两次即值得立项)
- 对外分发后用户报"闪退"而本机无 `.ips` 可查

**要做的事 (择一, 待立项)**:
- A: `std::panic::set_hook` 在进程首行 (与 `logging::init` 同处) 把 panic
  文本经既有漏斗落 JSONL —— 与"日志初始化先于一切子系统"的 spec 同向, 打包
  形态 panic 有档可查
- B: 固定文件直写 (绕开漏斗, 但成第二真相, 且要自己管轮转)
- C: 维持现状, 依赖系统崩溃报告 (当前选择)

**备选方案 (未采用的理由)**:
- `catch_unwind` 兜住再展示: 主线程 panic 多发生在 FFI/回调里, 兜不住也
  改不了 abort 语义
- 只在 release 开 console: 无控制台进程没有 stderr 去处, 等于没开

## Agent 模板的按会话 MCP 注入（future spike）

**状态**: 待评估（2026-12-18，change `add-agent-templates` D7 探索结论；
本轮无行为变化：模板模型不设 MCP 字段，MCP 工具留在 `--tools` 允许列表
之外）。

**当前事实**:
- pi 从 `~/.pi/agent/mcp.json`（用户）与 `<cwd>/.pi/mcp.json`（项目，且
  **仅当项目被信任**）读取 MCP server 定义；没有命令行旗标可内联 server
  配置，`pi mcp add` 只编辑文件。
- `--tools` 的普通名称允许列表保留 MCP 工具（仅以 `mcp__` 开头的条目才会
  剔除）；`--no-builtin-tools` 同样不改 MCP 行为。
- `trusted = false` 会传 `--no-approve`，pi 因此忽略项目 `.pi/mcp.json`；
  信任与项目级 MCP 的耦合是 pi 自身规则。

**候选路线（均未实施）**:
1. 生成临时 `mcp.json` + `--agent-dir <temp>`：`--agent-dir` 同时控制
   settings/auth/resources，指到空目录会丢用户凭据与设置，除非复制/软链
   —— 成本高。
2. 写项目 `.pi/mcp.json`：污染工作区、受信任门控，且无法在多个模板间
   隔离。
3. 由工具桥扩展连接 MCP 并把工具注册为 custom tools：可按会话控制，但
   绕过 pi 内置的 MCP 暴露 / codemode / tool_search / resource 工具，且需
   先评估上游接口 —— **future spike 候选**。

**未来立项信号**:
- 出现"一个模板带 MCP server、另一个不带"的实际操作需求
- pi 上游提供按会话传入 MCP 定义或按工具过滤 MCP 的官方接口
- 需要把模板的 trust 开关显式联动到项目级 MCP 权限

**要做的事（若立项）**:
- 先做上游接口 spike（路线 3 或 pi 新旗标），再决定模板是否加 MCP 字段
- 明确 `trusted=false` 与项目级 MCP 的交互口径并补 spec / 测试（含
  `--exclude-tools 'mcp__*'` / `--no-mcp` 是否需要暴露）
