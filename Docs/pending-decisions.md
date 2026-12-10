# Pending Decisions

记录当前 demo 阶段先简化、但未来需要重新评估的设计权衡。

最近一次对齐: 2026-12-02 (change `restore-print-lint-gate` 落地): print 门
**已转绿** —— `cargo clippy --workspace --all-targets --locked` exit 0, 加
`.github/workflows/lint.yml` (只跑 print 门, 不带 `-D warnings`),
pi-shell-rs pin 改 https + 显式 rev。下面「已定路线」节保留作设计参考。
最近一次对齐: 2026-12-02 (探索: print 挂账定路线 C-1/C-2/C-3; C-4/C-5 转入
本节) —— 原节三处措辞按 clippy 实测规则修正, 并新增两节 (CI 三平台测试
矩阵、clippy 既有告警 109 条)。
最近一次对齐: 2026-12-02 (change `rename-tickets-to-missive` 7.1 挂帐): 生产
运行时散落 println!/print! 清理 —— workspace `print_stdout/print_stderr =
"deny"` 的两处基线违规 (service-plugin), 当时使 `cargo clippy --workspace
--all-targets` 在 HEAD 即 exit 101 (该基线已由 `restore-print-lint-gate` 消除)。
最近一次对齐: 2026-11-30 (change `embed-gpui-agent-terminal` 落地后) ——
渲染层换代波及节逐节重写/改述, 受影响条款对照 `openspec/specs/agent-shell`。
上一次: 2026-11-19 (change `agent-service` 落地后), 对照 `openspec/specs/`
七份主 spec (原五份 + service-lifecycle / service-routing)。
再上一次: 2026-11-15 (embed-pi-shell 换代)。

## 生产运行时散落的 println!/print! 清理

**状态**: **已落地** (2026-12-02, change `restore-print-lint-gate`)。
原挂账 (2026-12-02, change `rename-tickets-to-missive` 7.1) 的两处违规事实
成立, 但其中三处措辞被本轮实测推翻, 已就地修正 (依据见「clippy 豁免的真实
规则」)。下面的路线/规则/真值表**作为参考保留**; 「落地结果」记录实际做法与
规划期的两处偏差。

**落地结果 (2026-12-02, 用于回溯)**
- `cargo clippy --workspace --all-targets --locked` **exit 0**, 全仓
  `#[allow(clippy::print_*)]` 数量未增 (新增的那一处就是
  `service_core::bootstrap_warn`, 另外删掉了 `log_forward.rs:62` 的失效
  allow)。
- 实测复现确认 HEAD 原有的 exit 101 **只**由那 2 条 deny error 决定 ——
  已在 `git stash` 的纯 HEAD 状态复现 (exit 101, service-plugin 2 errors)。
  该基线现已消除, 本节后续提到的 "门恒红" 均为**历史描述**。
- **规划期偏差 1**: C-2 原以为 pi-shell-rs 只有一处声明。实际
  `crates/agent-service/Cargo.toml:19` 也声明了同一个 git 依赖 (仍是
  `ssh://`), 只改根 `Cargo.toml` 会让 `Cargo.lock` 出现**两个** pi-shell-rs
  条目、ssh 那条继续生效 → CI 仍需部署密钥。两处必须同改 (https + 同一个
  显式 `rev`)。改完 `Cargo.lock` 差异恰为**一行** `source =`。
- **规划期偏差 2**: 上游 pin 原本**没有 `rev`**。只换 URL scheme 会让
  cargo 重新解析到 master 最新提交 (规划期 master 动过三次), 故 https 与
  `rev = "7dc431ea…"` 必须在同一次改动里落下。
- 验收口径用 **exit code + 差异**, 不用 grep "没有 println": 正确说法是
  "原始写入只存在于那一个被豁免的函数里", 这一点由
  `tests/log_guards.rs` 的 `bootstrap_outlet_is_the_only_raw_stderr_exemption`
  作为可执行断言守住 (含负控: 临时加一处 allow/println 会红)。
- **CI 实操两点 (2026-12-02 实测, 加 job 前请知道)**:
  - 首次 push 的 run **没上 runner 就被 cancel** (排队 15 分钟超时,
    "cancelled" 而非 "failure")。同一个 commit 之后再触发就跑上了。所以
    "门红" 要分清是 **clippy 红** 还是 **macOS runner 排队超时** ——
    后者会误报成失败。
  - GitHub 的 annotation **只有** "Process completed with exit code 101":
    纯 `cargo clippy` 不发 `::error` workflow command, 文件/行号只在 step
    日志里。想要真正的行内 annotation, 需要 `--message-format=json` 或
    rust problem matcher —— 目前 spec 只要求"报出文件与行号", 日志已满足。

**已定路线 (2026-12-02, 前提: 无第三方插件开发者, 插件侧 API 可自由改)**:
- **C-1** print 合规修复: 自举出口下沉 `service_core::bootstrap_warn`
  (全仓唯一 sanctioned stderr 旁路, 宿主/插件共用) +
  `service-plugin/src/build.rs` 拆 API, 把 `cargo:` 打印搬回真 build script
  单元 → **零新增 `#[allow]`**;
- **C-2** `Cargo.toml` 的 pi-shell-rs pin 由 `ssh://` 改 `https://`
  (C-3 的前置, 见下「pin」条);
- **C-3** 加一个 clippy lint job (`cargo clippy --workspace --all-targets`,
  **不带 `-D warnings`**) —— 让 spec "A lint gate SHALL prevent
  reintroduction" 有执行机关 (今天这道门只存在于"本地有人手跑")。
- **C-4** 三平台测试矩阵 / **C-5** 存量 109 告警 → 显式拆出, 见本节末两条
  新挂账。
- 配套 `logging` **spec delta** 两条: ① 自举失败走 stderr 的 scenario
  (代码里早已如此, 规格没写); ② "build scripts are exempt" 的措辞按门
  实际语义精确化 (见下「第二道口径差」)。

**当时的基线 (已被 change `restore-print-lint-gate` 修掉, 保留作历史)**:
workspace `[workspace.lints.clippy] print_stdout/print_stderr = "deny"`
(Cargo.toml, 来自 change `add-core-logging` 3.3: 原始 stdout/stderr 禁入生产
路径, 生产输出走 logging 系统)。16 个成员**全部** `[lints] workspace = true`
—— 门是真生效的。但当时的 HEAD 基线本身有两处违规, `cargo clippy
--workspace --all-targets` exit 101 (已用 `git stash` 在纯 HEAD 复现):

- `crates/service-plugin/src/log_forward.rs:63` — `eprintln!` 镜像 logger
  自举诊断 (插件自带 logger 时 Forwarder 未接管的告警)。已有
  `#[allow(clippy::print_stderr)]` 但**不生效**: 该属性直接贴在
  `eprintln!` 宏调用语句上, rustc `unused_attributes` 明确报 "the
  built-in attribute `allow` will be ignored, since it's applied to the
  macro invocation `eprintln`" — 宏调用上的语句级 allow 被忽略 (最小
  复现于 rustc 1.99/clippy 1.99 确认: 语句级贴宏 → 忽略+报错;
  fn 级 / crate 级 / 块级包 `{ }` → 均生效)。
- `crates/service-plugin/src/build.rs:40` — `println!("cargo:rerun-if-changed=…")`。
  这是**构建期**输出 (插件 `build.rs` 调 `service_plugin::build::emit_*`),
  语义与 service-manager/build.rs 同类, 但代码住在 lib 的 `src/build.rs`
  模块里 —— clippy 的豁免看**编译单元**不看文件名/内容, 故与 lib 一起被
  lint 到、不获豁免 (规则见「clippy 豁免的真实规则」)。

**为什么暂时容忍**: 两处都是脚手架自举/构建期语义, 不是业务路径的散落
打印; 修它们超出改名 change 范围, 先挂帐。

**clippy 豁免的真实规则** (2026-12-02 于 /tmp 独立 crate 实测, 五组对照):

豁免条件是**双**的: 「编译单元是包的 build script」 **AND** 「格式字面量以
`cargo:` 开头」——缺一不可。

| 单元 | 内容 | 判违规? |
|---|---|---|
| 真 build script | `println!("cargo:rerun-if-changed=build.rs")` | 否 |
| 真 build script | `println!("cargo:rustc-env=V={}", x)` | 否 (带参数也豁免) |
| 真 build script | `eprintln!("构建噪声")` | **是** |
| lib.rs | `println!("cargo:rerun-if-changed=x")` | **是** |
| `src/build.rs` (lib 模块) | `println!("cargo:rerun-if-changed=x")` | **是** ← 本处 |

仓内三个现场全部吻合: `crates/service-manager/build.rs` 的 3 处 println
(11/16/17 行) **全带 `cargo:` 前缀**所以零报错 —— 不是"根脚本不在 lint 面";
`crates/example-plugin/build.rs` 自己不打印所以零报错。

**第二道口径差 (spec 比门宽, 尚未触发)**: `logging` spec 写 "Test code and
**build scripts are exempt** and retain their direct output", 但门只豁免
`cargo:` 前缀 —— 谁在真 build.rs 里写一句人读的构建诊断 (非 `cargo:`), 门
就红, 而 spec 说他不该红。今天没炸只因两个根 build script 恰好只有协议
输出。故 C-1 带 spec delta ②。

**pin (C-2 依据)**: `Cargo.toml` 注记 "Cargo 需要 ssh:// 形式 (scp 风格
git@host:path 不被 URL 解析器接受)" 成立, 但与 https 无关 —— 实测
`git ls-remote https://github.com/xxponline/pi-shell-rs.git` 匿名可读,
且其 Cargo.toml 依赖全在 crates.io (无私有传递 git 依赖)。改 https 后 CI
**无需 deploy key**; `Cargo.lock` 的 `source = "git+ssh://…"` 行随之变, rev
不动。

**gotcha 1 — `#[allow(clippy::print_*)]` 落点真值表** (2026-12-02 实测,
含本处"闭包内"真实形状):

| 形态 | print 违规 | unused_attributes |
|---|---|---|
| 贴宏调用语句 (`#[allow] println!(…)`) | **仍有** | 新增 1 条 |
| 贴块 `#[allow] { println!(…) }` | 无 | 无 |
| 贴 fn | 无 | 无 |
| 闭包内贴块 | 无 | 无 |
| 闭包内贴宏 | 仍有 | 新增 1 条 |

即: 现状那处 `log_forward.rs:62` 的 allow 是**两头坏** —— 既没豁免, 又自己
生产了一条 `unused attribute` 告警。仓内既有先例都是生效款式: fn 级
(`crates/logging/src/funnel.rs:139/157`、`src/app.rs:1430`)、文件级
(`crates/cpp-language-service/src/instance_tests.rs:8`)。

**gotcha 2 — 门恒红 = 门不存在**: 101 只由那 2 条 deny error 决定, 109 条
warning **不影响退出码**。基线既已恒红, "clippy 红" 就成了常态, 新增的散落
print 分辨不出来 —— 所以这不是卫生问题, 是 spec 承诺的机制失效。

**未来需要重新评估的信号**:
- ~~`cargo clippy --workspace --all-targets` 想进 CI (exit 101 挡路)~~ →
  **已触发** (2026-12-02: 随 C-3 加 lint job; 见上「门恒红 = 门不存在」)
- ~~service-plugin 接入 logging 系统后, 自举诊断有正规出口~~ →
  **结构性不可达**: 该分支的定义就是 `log::set_logger(&FORWARDER)` 失败
  (logger 归插件自带), 此刻 `log::` 宏不落任何 sink; 且 design D11 只许
  `plugin → contracts + core`, 不依赖 `logging` (其 `bootstrap_warn` 又是
  `pub(crate)`)。**自举期出口只有 stderr**, 原列"优先换日志调用"作废 ——
  它永远不会成立, 因为那条分支的存在前提就是"我们没有 logger"。

**要做的事 (C-1/C-2/C-3 落地清单)**:
- `service-core` 新增 `bootstrap_warn(tag, msg)` (零依赖, 只做
  `writeln!(std::io::stderr().lock(), …)`, **fn 级** `#[allow]` + 一句
  "此处按定义无 logger 可用"): core 是 `logging` 与 `service-plugin` 的共同
  下界 (两者都已依赖它、都已进门), 一处 allow 替掉多处各自辩解。代价:
  `service-core` 自述需从"服务框架词汇表"扩一句"含日志自举旁路出口"
- `logging::funnel::bootstrap_warn` (`pub(crate)`, 硬编码 `[logging] ` 前缀)
  改为转调 core (前缀即 tag 参数), 或删掉直接用 core 的
- `log_forward.rs:63` 换成 `service_core::bootstrap_warn("service-plugin",
  …)`; 顺带消掉 :62 失效 allow 生产的 `unused attribute`
- `service-plugin/src/build.rs`: `emit_*` 只写文件 + 返回数据、**不打印**;
  打印搬回调用方 `crates/example-plugin/build.rs`。**陷阱**: 必须写
  `println!("cargo:rerun-if-changed={}", …)` 这种**字面量带 `cargo:` 前缀**
  的形式; `println!("{d}")` 转发返回的指令串**仍会判违规** (字面量不是
  `cargo:` 开头)。同步改 `build.rs:7-8` 的样板文档注释 (那是插件作者抄的
  模板)
- C-2: pin 改 https (Cargo.toml 1 行 + Cargo.lock source 行 + 注记改写)
- C-3: 加 lint job, **不带 `-D warnings`** —— 带了就变成 C-5 的硬前置,
  本次范围会涨一个数量级
- 验收: `cargo clippy --workspace --all-targets` exit 0, 且**不新增**任何
  `#[allow(clippy::print_*)]`
- 保持不动: `src/app.rs:1430`、`crates/logging/src/funnel.rs:139/157`、
  `instance_tests.rs:8` 的既有豁免是有意款式; 两个根 build script 的
  `cargo:` 输出由 clippy 自身豁免, 无需处理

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
通过), 而是运行中窗口失焦/关闭时再来一发。若立项排查, 先看这条时间线;
本项只记录不归类。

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

## 终端尺寸 (resize) 同步

**状态: 已随渲染层删除** (2026-11-30, change `embed-gpui-agent-terminal`)。
原结论 (2026-11-08, change `add-adaptive-terminal-grid` 的"已解决") 的
落点随旧渲染层一并删除:

- spec 两条 requirement **Adaptive terminal grid sizing** 与 **Grid resize
  propagation** 已从 `agent-shell` 移除;
- 宿主侧机制全删: 每帧 grid bounds 行列推导 (`MIN_GRID_COLS`/
  `MIN_GRID_ROWS`、`COLS`/`ROWS` 常量)、`EmbeddedApp::resize()`、
  `vt100::Parser::set_size()`、`UiEvent::Resize` 传播链。

**当前归属**: resize 归上游 `GPUIAgentTerminal` 组件 —— 以组件自有 text
metrics 从可用面积推导行列, 宿主无网格概念, 无跨端传播、无同尺寸去重
需求; "未变化不传播 / `exited` 保留最后画面"一类语义由上游组件自行处理。

- 仍成立的背景: 无 PTY ⇒ 无 SIGWINCH, 尺寸只能经布局路径送达 —— 现由
  上游组件布局自持。

## Agent 关闭的优雅退出

**状态**: **已落地** (2026-12-10, change `graceful-session-close`)。

- **本仓**: `AgentService::core_close` 由硬杀换底 —— 第 5 环改
  `io.quit(false, QUIT_TIMEOUT)` (内含 abort → 清队 → 关 stdin → 等退出,
  5s 兜底强杀), 且 `publish()` 提前到 quit **之前** (条目立即消失, 无
  "关闭中"可见状态)。新增 `SessionIo::{quit, idle}` (带默认实现, 桩零改动);
  关闭前经 `ask_idle` 查 idle, **非 idle / 不可答弹框征求中断同意**。
  **spec delta**: `agent-shell` `Manual session close` **MODIFIED** ("SHALL
  **immediately** shut down" → 有界优雅 + 超时兜底) + **ADDED** `Interrupt
  confirmation before closing a busy session` (archive 时同步主 spec)。
- **上游**: pin `0381823b` (change `bump-pi-shell-rs-pin`), `quit(force,
  timeout)` 四态回执, `quit(false)` 已内含 abort 与 clear_queue。
  下面"协议能力待上游确认"的疑问已由 **`pi-shell-rs` 的
  `Docs/graceful-quit.md`** 答复: **不需要协议能力 —— `stdin` EOF 就是钩子**
  (pi 侧 `process.stdin.on("end")` → dispose + flush + `exit(0)`)。
- 下面「当前选择 / 为什么这样选 / 要做的事」是**硬杀期的历史口径**, 按
  本仓惯例保留不删; 其中"待上游确认"一条已由上述上游文档结案。

**以下为历史记录 (硬杀期, 2026-11-30)**:

**当前选择 (2026-11-30 更新, 随 `embed-gpui-agent-terminal` 换代)**: 仍是
序列化硬杀, 序列全在 RPC 层 — `RpcSessionIo::shutdown()` → 上游
`RpcSession::shutdown()` → `RpcClient::shutdown()` 回收 pi 子进程;
`RpcSession` 的 `Drop` 与显式 shutdown 幂等叠加 (会话句柄销毁即回收);
GUI 不直接持有 child 句柄。(旧版前置: 先发 `UiEvent::Shutdown` 让 embed
事件循环正常退出并 join —— embed 事件循环与宿主 `UiEvent` 消息族已随
换代删除。)

**为什么这样选**: MVP 阶段简化, 立刻释放资源; 关闭路径全在 RPC 层,
宿主侧无事件循环线程需收尾, 只有 pi 子进程被强杀。

**spec 约束**: agent-shell "Manual session close" 现在写明 "Closing SHALL
**immediately** shut down the embedded session (terminating its pi
process)" — 立项优雅收尾须先开 spec delta。

**未来需要重新评估的信号**:
- pi agent 正在写文件 / 跑长任务时被强杀, 可能丢数据
- 用户期望 Ctrl+D / exit 能让 agent 自己收尾

**要做的事 (2026-11-30 重述)**: 旧版"经 embed 注入通道送 `\x04` (Ctrl+D)
或 `exit\r`"的前提随注入通道删除 —— 剩余输入路径只有 RPC command 通道:
- 关闭前经 RPC command 通道向 pi 发自行退出的请求 (协议能力待上游确认),
  等 N 秒看子进程是否自己退出 (监听 RPC 事件 / 会话 liveness);
- 没退出再 fallback 到现有 shutdown kill 序列。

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

## 统一 sidebar 事件处理器

**当前选择 (2026-11-15 更新, change `split-ui-modules-dockarea`)**: 事件漏斗 —
sidebar 渲染时经 `cx.listener` 构造 `SidebarEvent` 枚举 (6 种:
NewWorkspace / ToggleCollapse / CloseWorkspace / NewAgent / SelectAgent /
CloseAgent), 统一投进 `TerminalApp::on_sidebar_event` 单一入口 match 分发
(sidebar mod 头注释 design D3); 点击闭包本身不直接调业务方法。
不引入事件总线 / 命令模式的取舍不变 (理由同下)。

**未来需要重新评估的信号**:
- 事件种类继续膨胀 (现在已经 6 种), 中央 match 分发可读性下降
- 想给某些 action 加全局快捷键 / 撤销 / 重做
- 想做命令面板 (Ctrl+Shift+P 那种)

**要做的事**:
- 把每个 action 抽象成一个 `Command` trait 对象
- 在 app 层维护一个 `CommandQueue` 或 `EventBus`
- sidebar 只负责发出事件, 不直接触发状态变更

## rfd 文件夹选择 (原: 同步调用阻塞主线程)

**状态: 已解决** (2026-11-06, change `port-ui-to-gpui-kit`)。

- 同步版在 gpui 下会崩溃: 模态循环阻塞期间监听器仍持有 App 可变借用,
  50ms drain 循环的 `weak.update` 重入借用 → RefCell panic (实测)。
- 已切到 `rfd::AsyncFileDialog` + `cx.spawn`, Future 句柄存于 shell 的
  `_dialog_task` (design D8); 对话框打开期间主线程照常跑 drain 循环。
- 通则: gpui 事件监听器内禁止任何阻塞调用 (design D3)。
- 原记录的 "要做的事" (切 AsyncFileDialog + 存 Future 句柄) 已完成;
  gpui 原生 `prompt_for_paths` 仍是可选的后续替换 (D8)。

## 持久化路径选择 (项目本地 vs 用户目录)

**状态: 已解决** (change `single-workspace-project-model`)。

新形态不是“挪个位置的大文件”，而是按职责拆到两处:
- **workspace 配置**在工作区目录内 — `.balabala.workspace.json` (仅
  marker 身份; `file_tree` 规则区段已随过滤源迁到项目根 `.gitignore`
  退役 — file-filter-prune D9) + `balabala.solutions.json`；打开目录 =
  打开工作区，配置跟着数据走 (workspace-management/project-model spec)。
- **MRU 历史**在全局应用数据目录 (`directories` crate →
  `workspace_history.json`)；历史不属于任何工作区，放全局才不与
  “配置都在工作区里”冲突 (design D4)。
- legacy `.workspaces.json` 只读: 一次性播种历史 (`legacy_seeded` 标志);
  **永不改写**。原“按缺区段补拷规则”已随过滤源退役 (file-filter-prune)。

原“要做的事”全部落地; 唯一形态差异: 没有引入单一用户目录配置文件,
而是拆成 workspace 内 + 全局历史两件 (见 change design D3/D4)。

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

## 一步切 pane focus (点 sidebar 直接拿焦点)

**状态: 已解决** (2026-11-06, change `port-ui-to-gpui-kit`)。

- 一步式模型落地: 点 sidebar agent 行 → 同时聚焦 `pane_focus:
  FocusHandle`, 键盘/IME 即刻生效, 无需再点面板。
- 聚焦态可视化: 终端面板框蓝 (聚焦) / 灰 (失焦)。
- specs delta 已同步 ("Sidebar selection grants keyboard and IME focus
  in one step")。
- 原两步方案 (egui `InteractiveFrame` + `memory.focused`) 已随 egui 删除。
- 仍待未来: keyboard-only 导航 — sidebar 尚未进 Tab 序, Tab 送活跃
  中心标签的面板 (spec 场景 "Keystrokes follow the active tab"), 由
  console surface 自有 key 语义承接; 旧 "Terminal context" Tab 绑定随
  渲染层换代删除 (现树 `platform_binding` 仅余 context 能力, 实际绑定
  全为 context=None)。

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

## pi-shell-rs 不处理 Tab 键 (原生 TUI 功能在 embed 路径缺失)

**状态: 已解决** (2026-11-15 复验; 上游修复 2026-11-10)。

- 诊断 (2026-11-09, change `split-ui-modules-dockarea` 6.1 F3) 当时成立:
  菜单关闭态的 Tab 在 pi-shell-rs 无 handler, 注入后零反应; 应用侧全链
  已证实送达 (`TerminalTab` 动作 / CI `tab_forwards` 计数守卫 spec
  "Tab SHALL be delivered"), 责任确在上游。
- 上游修复: pi-shell-rs `add-path-tab-completion` (5ec2fee, 2026-11-10) —
  `key_intent` 把无修饰 Tab 分类为 `KeyIntent::ForcePath` → 打开路径补全
  菜单 (force 态); 菜单开着时 Tab 应用当前候选后关菜单。
- 复验 (2026-11-15, 当时经 embed 注入路径): 空输入 + Tab → 路径补全菜单
  出现 (候选列表 + `(1/16)` 计数), 整屏变化 ✓。该注入路径已随渲染层
  删除 —— 现行等价路径 = console surface 收键 → 组件路由 (同上), 复验
  须走新路径。
- 旧诊断里"零反应"另有一层无害解释: 输入行为 `你好好吗hi` 时路径前缀零
  候选 → 按 spec 静默 (零候选才静默关), 并非键未送达。
- 应用侧交付边界与测试守卫已换代: 边界 = spec Keyboard input forwarding
  可交付集合 (Tab ∈ 集合); 送达 = console surface 自有 key 语义 → 上游
  组件路由 (`"tab" => Route::ToApp`, 菜单关闭即强制路径补全, 上游
  `key_intent` 一族); 旧 `TerminalTab` 动作 / `tab_forwards` 计数守卫 /
  "Tab SHALL be delivered" 字面均随换代删除。

**备选方案**: 原 A (pi-shell-rs 修复 Tab) 已完成; B (文档化已知限制) 作废。

## 文件树过滤的配置界面 (含 agent-shell 键盘条款修订) — 已消解

**状态 (2026-11-18, change `file-filter-prune`)**: **消解** — 过滤源
已从 workspace 配置改为项目级供给, 可输入的配置界面**永不立项**:

- 规则源 = 项目根 `.gitignore` (仅 git 管理的项目读取), 默认排除只藏
  `.` 开头 (六项名单撤销, node_modules/target 等默认可见); workspace
  的 `file_tree` 配置源、`load/set_file_tree_rules`、legacy 规则补拷、
  app 默认规则自举全部退役。
- 自定义过滤的唯一入口 = 编辑项目根 `.gitignore` + ⟳ 刷新重读
  (spec: asset-manager "Filter provisioning from the project root" /
  "Refresh re-enumerates in the background")。
- "即输即筛"信号随之作废; `agent-shell` 键盘例外 (过滤框持焦条款) 的
  立项前提消失 — 现行 "macOS 失焦是唯一不转发条件" 措辞保持不动。
- 右 dock header 的只读规则摘要位一并撤除 (dock-layout delta,
  file-filter-prune)。
- 求值语义 (目录行同等求值 / 枚举减支 / gotcha / 空目录行保留) 已由
  change `file-filter-prune` 的 asset-manager delta 钉住 (File-row
  filtering relative to project roots / Enumeration prunes excluded
  directories / default dot exclusions)。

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

## 右 dock 关闭后本会话无法恢复

**状态**: 待立项 (spec 已把它写成明确禁令, 立项须开 delta)。

**当前选择 (dock-layout spec "Right dock close")**: 关闭按钮把右 dock 收成
零宽, 中槽吸收空间; **本会话不提供任何重开控件**, 只有重启应用才恢复
(默认宽度 + 文件树面板)。

**为什么这样选**: demo 阶段少一个 toggle 状态面 (开关态不持久化)。

**未来需要重新评估的信号**:
- 用户误关后想找回文件树, 只能重启
- 未来做"显示偏好持久化" (dock 开关 / 宽度跨启动记住)

**要做的事 (若立项)**:
- spec delta: "Right dock close" 的 "SHALL NOT provide any control to
  reopen" 与 "Restart restores" 两条都要改
- 面板侧: header 或窗口边缘加 toggle; 开关态进 `.workspaces.json`
  (注意 workspace-management 的写失败 / 保区段条款)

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


## 三条 GUI 测试的不确定性 (gpui 调度器 / 夹具同文) — 已消解

**状态**: **已消解** (2026-12-02)。全量 `cargo test --workspace` 由
540 passed / 3 failed 变为 **550 passed / 0 failed**
(`app::tests` 连跑 5 次均 52/0), print 门仍 exit 0。

三条挂测的表象都是"有时红有时绿", 但实测是**三个独立原因**:

**1) `embed_attach_mounts_component` — 依赖方的 `cfg(test)` 是死代码 (必红)**

上游 pi-shell-rs 用 `#[cfg(not(test))]` 想把**组件归约泵**排除出测试
(`terminal.rs:601` pump / `:713` reduce_task), 注释明写"测试态不装泵, 改由
`pump_ui_events` 手动拉取"。但 `cfg(test)` 只对**被 `cargo test` 直接构建
的那个 crate** 成立; 依赖永远以非测试态编译 —— 我们测试拿到的正是生产态
泵: `std 后台线程 → tokio → cx.spawn` 唤醒 gpui 前台任务。`TestScheduler`
的 `assert_correct_thread` 把跨线程唤醒记为非确定性, 在 `end_test()` **所有
断言都过了之后**才 panic。所以看到的是"测试全过但报 FAILED"。

**修法**: 测试首行 `cx.executor().allow_parking()` —— 官方 I/O 测试语义
(置 `parking_allowed_once` 后放行跨线程唤醒, 且 `block_until` 改真实等待)。
`setup_selection_session` 早就这么做, 另外两条测试漏了。**必须在首个后台
唤醒之前调用** (错误只在 end_test 报, 晚了已经记录)。

**gotcha**: 依赖侧的 `#[cfg(test)]` / `cfg!(test)` 一律**不生效**。上游若
想给依赖方留测试缝, 只能用特征位或运行期开关; 我们这边 `pump_ui_events`
也不可达 (`fn` 非 `pub`), 只能走 `allow_parking`。

**2) `worktree_button_click_creates_session_with_worktree_root` — 同一个
原因 (2/3 概率红)**

同 (1)。本机单跑常绿、全量并发跑才红 —— 与"后台唤醒有没有赶在 end_test
之前"有关, 是典型的**并发负载相关**假阳性, 不是测试自身的时序窗口。

**3) `unrelated_output_keeps_selection` — liveness 口径随上游语义失效 (必红)**

失败不是断言不成立, 而是**等不到 turn2 落地** (`turn2 追加输出未落地`)。
两层原因叠加:

- 选择面夹具 (`tests/fixtures/fake_pi.rs` 的 `selection` 变体) 每轮吐**完全
  相同**的文本 (`流式 in-flight-tail`), 渲染面无法区分"turn2 来了没有"。
- 旧口径用 `session().entries().len() > 基线` 判落地, 但上游 `message_end`
  走 `tail_is_current_turn_dup` / `ensure_assistant_entry` 的**复用**路径
  (迟到收束): 流式内容可以写进**末条已存在的 assistant 条目**而不是新增,
  条目数根本不随轮次增长 —— 实测连 turn1 都没让 `entries` 从 5 变 6。

**修法**: 夹具改为**每轮唯一**标记 (轮次号进 delta/end 文本:
`流式 in-flight-t{n}` / `流式 in-flight-tail-t{n}`), 测试等
`流式 in-flight-tail-t2` 出现。`copy_selected` 旧断言用 `contains(...-tail)`
前缀匹配, 不受影响。

**教训**: 断言"新输出到了"要用**内容唯一标记**, 不要用条数/长度这类内部
计数 —— 上游一旦引入原地复用/去重, 计数口径会静默失效 (测试变成永远超时,
而不是变成失败)。

**顺带清掉的警告**: 2 处 `unused variable: cx` + 1 处 `unused import:
std::io::Write as _` (`src/app.rs`), 现在 `cargo test --no-run` 零 unused。

**上游挂账 (2026-12-02)**: 已在 `xxponline/pi-shell-rs` 记
`Docs/embedder-testing-notes.md` (commit `2f9366c`, 并登记进其 `AGENTS.md`
关键文档表) —— 现象特征、`cfg(test)` 对依赖方失效的根因 (含三处行号)、
`allow_parking` 规避及其代价、建议修法 (运行期 `test_scheduler_created()` /
`pump_ui_events` 去 cfg 并公开)。**只挂账不改码**, 我们的 pin 仍是 `7dc431e`
不动。若上游日后根治, 本仓可把这些 `allow_parking` 换回确定性手动泵。

## 待定:kameo 数据面 INFO 日志淹没日志面

**现象**(2026-12-03 4.6 实跑实测):单次启动 1254 行日志里 ~1200 行是
`INFO [kameo] actor.handle_message; actor.name="RpcActor" … message=
pi_shell_rs::rpc::client::ClientEvent`(逐消息 trace 走 INFO 级)。后果:
① 日志文件快速膨胀;② log viewer / debug 控制台里真正的 ERROR 被埋;
③ 4.6"无新增 error 级日志"的判据要人肉翻 1200 行才能确认。

**为何不在本 change 修**:`introduce-view-model-layer` 承诺用户可见行为
不变,而把日志级别从 INFO 降到 DEBUG 属可见行为变更(日志内容变);
且该日志来自上游 `kameo` 依赖的自身 instrumentation,降级要在
`logging::init` 加 per-target 过滤规则(`RUST_LOG` 已支持,但默认值未设)。

**候选修法**:`logging::InitOptions::production()` 的 `spec` 默认值加
`kameo=debug,pi_shell_rs::rpc=debug`(仅这两条 target,不动全局级别);
或对齐"数据面豁免"(design D7)把数据面 trace 统一降级。
**验收**:启动一次,日志行数从 ~1200 降到 <100,ERROR 级一条不丢。

## 首次挂载的 `set_center` 换底是整槽置换, 会摧毁已开的 viewer 签

**状态**: **挂账不修** (change `introduce-view-model-layer` 归档前记入)。

**现象**: console 容器首次挂进中槽时走 `DockArea::set_center`,而
`set_center` 是**整槽置换** —— 连树端掉旧面板。若用户在首个会话 attach
**之前**就打开了 viewer 签 (日志/配置/编辑器…), 换底会把它们一并清掉。
`mount_attached` 里的 `already_swapped` 守卫只保证**第二次及以后**的
attach 不再换底, 挡不住首次。

**为何本 change 不修**: 提案承诺"用户可见行为不变"; 定点替换 `set_center`
属 dock 层行为改动, 且要处理"旧底摘除闭包不再执行"(task 3.5 注)的
site 双表重绑 —— 是独立一票工作, 与 view-model 层正交。

**候选修法**:
1. **定点替换** —— 只换"同成员键"的面板 (task 3.5 的 D20 换底语义下沉到
   dock 层), 不动其它签;
2. **取消换底这一步** —— console 容器在 boot 时就作为中槽初始面板挂上
   (`shell::build` 已建容器), attach 只补组件不换底;
   `already_swapped` 分支随之可删 (换代残留)。

**验收**: 开两个 viewer 签 → 创建并 attach 会话 → 两签仍在、console
激活; 二次 attach 不再有任何 dock 变动。

**顺带收口 (2026-12-03)**:
- `already_swapped` **不是残留** —— 它是"首次换底已发生"的在途守卫,
  在 dispatch 时点快照 (异步 get_state 期间可能已有别的 attach 换过底),
  `mount_attached` 两处 (`set_center` 前 / `console_panel` 回写前) 都靠它
  拦。候选修法 2 落地后才可删。
- `TabKind::steals_focus` 位 (D22 预留) **决定不加** —— 焦点移交是挂载点的
  **显式一步焦点** (D10: `input_focus().focus(window, cx)`), 是动作不是签的
  固有属性; 加成数据反而要维护"字段 ↔ 实际动作"的一致性, 且当前唯一会抢
  焦点的签 (console 换底) 已在代码里点名。

## 只读 viewer 签的主线程同步读盘 (EditorPanel / MdPanel)

**状态**: **挂账不修** (2026-12-04, 探索: 中槽/总线线程边界分析)。

**现象**: 打开 `.rs`/`.lua`/`.md` 签走 `open_object → open_tab →
TabSurface::align → registry::build_file → EditorPanel::new`
(`src/center/editor_panel.rs:48`) / `MdPanel::new`
(`src/center/md_panel.rs:65`), 构造函数里的 `std::fs::read_to_string`
直接跑在 **gpui 主线程** —— 该链零线程边界, 也就没有 offload 护栏。

**对照**: asset 枚举把 fs 赶进 `spawn_blocking`, 且有
`asset-service/src/offload_tests.rs` 断言看守 (fs 线程 ≠ 单 worker);
viewer 签这条例外没有等价物。demo 阶段项目源码文件小无感, 打开大文件
(数百 MB) = 主线程阻塞一帧以上。

**为何现在不修**: 线程边界分析里两条链分开记账 —— 链 1 (asset 注入→显示)
的相位/线程账由 change `asset-kameo-actor-pilot` 处理; 链 2 (点击→editor 签)
的"主线程阻塞读"是另一笔, 与 actor 化正交, 不混进试点。

**候选路线** (评估时再定):
1. 后台读 + 签内 loading 态 (读完 notify 替换 buffer);
2. `new()` 只建空 state, 首帧前异步灌入;
3. 接受现状 —— 若采此路, 留"文件大小超阈值才异步"的门。

**验收**: 打开 >100MB 的 .rs 文件主线程帧不掉 (或明确记录接受掉帧)。
