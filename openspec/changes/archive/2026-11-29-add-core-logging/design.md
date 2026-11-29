# Design

## Context

动机见 proposal.md Why。此处只列约束现状：

- **单进程四种日志源**：宿主自身代码（零日志调用，散落 ~10 处生产
  `println!/eprintln!`）、宿主依赖（mio 已开 `log` feature；gpui/kameo
  走 `tracing`）、插件 cdylib（`log` 全局是 per-image 静态，镜像内永远
  `NopLogger`；tracing dispatcher 同样 per-image）、子进程（**已排除**）。
- **跨 dylib 前科**：D12 已踩 tokio TLS/TypeId 分叉，`service-plugin/src/actor.rs`
  有先例模式——宿主把裸指针/fn ptr 作为**数据**经 `ServiceCtx` 传入镜像，
  布局契约靠"同 workspace、同 rustc、同 target"保证。
- **Windows release 是 GUI 子系统**（main.rs 顶部注释）：无控制台，
  stdout/stderr 输出直接丢失 → 文件是 release 下唯一日志通道。
- **debug-console 整模块 `#![cfg(debug_assertions)]` 门控**，spec 承诺
  release 编译为空 → 查看器（B 方案）不能住进该模块。
- 依赖现状：lock 里已有 `log 0.4.35`（传递）、`tracing 0.1.44`
  （gpui/kameo 拉入）；无 flexi_logger；`directories` 已用于 history/theme。

## Goals / Non-Goals

**Goals:**
- 一个 workspace 级核心日志组件，接管全系统运行时日志（宿主 + 插件 +
  依赖树），结构化、分级可靠、release 有文件可查。
- 崩溃前的日志不丢（阻塞直写）；磁盘占用有界。
- 查看器 release 可用（View 菜单入口）。
- 存量生产输出一次迁完 + lint 守门防回流。

**Non-Goals:**
- 子进程（pi、clangd、pty）输出采集——独立机制，本 change 不碰。
- 结构化 kv 字段透传（v1 拍平为 msg 字符串，已知取舍）。
- span/因果链追踪（log facade 无 span；未来若需再评估 tracing 中心迁移）。
- 日志的网络/远程收集、日志查看器的编辑操作（查看器只读）。
- debug-console 门控承诺不变（查看器不住进 debug 注册表）。

## Decisions

### D1 骨干选型：`log` facade + flexi_logger（而非 tracing-subscriber）

桌面 GUI 的刚需是滚动文件、运行时改 filter、控制台着色——全是
flexi_logger 主场；`tracing-subscriber` 的核心优势 span 在 v1 用不上。
自家代码 0 处日志调用，facade 完全自由，此刻选型成本最低。bridge 双向
都成熟，不构成决定因素：依赖侧用 tracing 的 `log` feature（tracing→log，
全图 feature 统一，开一次收编 kameo/gpui 全部事件）。
**备选（放弃）**：tracing-first——span 生态优势真实，但迁移面 = 换宏 +
init，可逆性尚可；若未来要因果链再迁（`log::info!` ↔ `tracing::info!`
基本一一对应）。

### D2 插件桥：镜像内 Forwarder + 注入 sink（方案 A）

```
插件 cdylib 镜像 (每镜像 Once 一次)            宿主 exe
+-----------------------------+          +----------------------+
| 插件 log::info! ──────────┐ |          |                      |
| 依赖 tracing -(log feat)-┤ |          |   flexi_logger        |
| 依赖 mio 的 log 记录 ─────┤ |          |   + 单一格式器         |
|        v                  | |          |   + ring buffer       |
| [闸1] [闸2 set_max=Trace] | |   fn ptr |                      |
|        v                  | --(拍平元组)--> sink: 构 Record    |
| FORWARDER (Record 拍平)   | |          |   [闸3 enabled() 过滤]|
+-----------------------------+          +----------------------+
```

- 插件镜像**首次 create** 时由 `service-plugin` 脚手架 `Once` 装
  Forwarder 并 `set_max_level(Trace)`（插件作者无感，`example-plugin`
  零改动）。
- 跨边界只传**拍平的基本类型** `(level, target, file, line, msg, src_id)`
  ——不传 `log::Record` 本体、不走 TypeId（D12 同款谨慎）。sink 签名落
  `service-core`（D11：宿主与插件共享的唯一契约 crate）。
- `src` 标签（`plugin:<id>`）由 loader 装载时随 sink 一起注入镜像静态。
- **备选（放弃）**：B 符号导出共享全局（-rdynamic/export_dynamic：macOS
  two-level namespace、rustc 不支持 exe 导出、静态量复制重定位——平台
  脆弱）；C 消息总线转发（依赖日志仍丢、总线语义污染）；D 每插件独立
  日志文件（不满足"统一接管"与单查看器）；E 接受丢失（插件黑洞，否决
  理由见 proposal Why）。

### D3 单漏斗：宿主与插件记录经同一格式器

宿主记录走 flexi 正常通路；插件记录经 sink 构造 `Record` 后**注入同一
格式器**。时间戳、字段集、序列化只有一份实现 → 形状一致性是结构性保证
而非约定。查看器 tap 也挂在这个漏斗上（文件与 ring 同源）。

### D4 记录 schema 与 DisplayTag

```
{"ts":"RFC3339 微秒","level":"INFO","tag":"agent-service",
 "target":"agent_service::shell","src":"host|plugin:<id>",
 "msg":"...","file":"src/shell.rs","line":313}
```

- `tag`（DisplayTag）= target 第一段，`_`→`-` 对齐包名风格（workspace
  现无包名含下划线，规则安全）；**单点派生**在格式器/sink，后续细化
  （显式注册表、子模块细分）只改一处，调用点零迁移。
- `target` 保留全路径：tag 分组后下钻细节，成本为零。
- `src` 独立存在：共享依赖（kameo/mio）在宿主与插件镜像里 target 同名，
  只有 src 能消歧。
- msg 拍平、kv 丢弃——v1 已知取舍（Non-Goal）。

### D5 分级三道闸门与 release 上限

| 闸 | 机制 | 决定 |
|---|---|---|
| 1 编译期 `STATIC_MAX_LEVEL` | 默认 debug=Trace / release=Info | **保持默认**（用户拍板 release=Info 足够），不开 `release_max_level_*` |
| 2 运行期 `max_level` | 未设 = Off（静默） | 宿主 flexi 启动即设；插件镜像 init 显式设 Trace，过滤下沉宿主 |
| 3 logger filter | flexi LogSpecification | **唯一权威过滤点**（宿主 sink 的 `enabled()`）→ 运行时拧级别对插件同样生效 |

- 默认 spec：debug=Debug / release=Info；`RUST_LOG` 环境变量可覆盖
  （flexi 原生 `try_from_env`，现场免重编译抓 debug）。
- 红线：`log/release_max_level_*` feature 会经 unification 全图压顶
  （今天全图没有）→ tasks 加 CI 守门（`cargo tree -e features` 断言）。

### D6 滚动与写模式

```
rotate(Criterion::Size(10MB).and(Criterion::Age(Day)),  // 双条件先到先转
       Naming::Timestamps, keep = 14)
写模式: 阻塞直写 (非 async 缓冲)
目录:   ProjectDirs data_dir (com.balabala / balabala-agent-gui)
```

- Age::Day 主导："一文件一天"是现场排障心智模型；Size 是日志风暴保险丝。
- 阻塞直写：崩溃前最后几行最值钱，async 缓冲硬崩丢尾巴；桌面日志量小，
  阻塞无可感知成本。
- 备选（放弃）：纯 size 轮转（文件边界与时间脱钩，找"昨天的日志"靠猜）。

### D7 查看器 B 方案：release 可用、View 菜单入口、避开 debug 门控

- 数据：漏斗 tap → 有界 ring（约 5000 条，容量为 design 细节不进 spec）
  → 查看器订阅（watch/notify）+ 打开时初始 drain。全量历史在 JSONL 文件。
- UI：中心页签（与 Settings…/SolutionConfig 同款模式），固定 id 去重；
  View 菜单项 release 常驻。
- **连带后果**：查看器面板与开签路径**不得**放在 `src/debug`（整模块
  cfg 门控）；`DebugSectionPanel`/开签 helper 若复用需先移出该模块或
  抽共享件——tasks 单列。
- 备选（放弃）：A 挂 debug-console（零新机制，但 release 现场无 UI 可看，
  且破坏 debug-console 编译期清空承诺——用户已拍板 B）。

### D8 存量迁移与守门

- 迁移面：生产 ~10 处（app.rs 4、launcher 2、agent-service shell 1、
  terminal 2 处：grid 诊断与周期报告）→ 分级宏。
- **term-rate 周期 stderr 报告**被 debug-console spec 锚定 → 迁到日志
  系统并同步 delta 该 spec（本 change specs/debug-console 已含）。
- 不迁：测试代码（cargo test 捕获 stdout 是正确工具）、build.rs（构建期
  输出，另一通道）。
- 守门：clippy restriction `print_stdout`/`print_stderr`，tests/build.rs
  豁免（`allow` 局部化），防回流。

### D9 依赖与构建一致性

- 新增依赖：`flexi_logger`（+ 已有 `serde_json`）；workspace 根与各
  crate 统一开 `tracing = { features = ["log"] }`（feature unification
  收编全部 tracing 事件为 log 记录）。
- **workspace vs `-p` 构建分叉**是 D12 已踩前科（tokio features 分叉 →
  TypeId 失败）：tracing/log 若只在部分构建启用，插件日志会静默消失。
  缓解：两侧 Cargo.toml 注释互指 + 构建指纹/CI 断言两侧 feature 一致
  （tasks 落地）。

## Risks / Trade-offs

- **[release_max_level_* 污染]** 某未来依赖开该 feature → 全图 debug/trace
  编译成空气 → CI 用 `cargo tree -e features` 断言不存在（D5 红线）。
- **[tracing/log feature 分叉]** workspace 与 `-p` 构建 features 不一致 →
  插件/宿主 tracing 事件单侧消失 → Cargo.toml 互指注释 + CI 断言（D9）。
- **[flexi 单 format 限制]** 控制台想人类可读、文件 JSONL 双格式可能需
  自定义包装（flexi format 为 logger 级全局）→ **spike**：若包装成本高，
  退化为控制台也 JSONL（不影响 spec：spec 只约束文件格式）。
- **[插件 create 前的窗口]** dlopen 到首次 create 之间插件日志无 sink
  可用 → 接受（窗口极短、且 loader 阶段错误本身经 LoadError 上报），
  design 记录，不进 spec。
- **[插件自带 logger 冲突]** 插件若自行 `set_logger`（如自带 env_logger）
  → 与脚手架 Once 竞争 → 脚手架文档声明 Forwarder 拥有镜像 logger 所有权，
  冲突按 set 顺序失败显式暴露（log 的 set 语义本身防双设）。
- **[阻塞写在热路径]** term-rate 等高频路径打点会引入 I/O 抖动 → 纪律：
  热路径禁 trace 级打点（D8 守门 + code review）；量级桌面可承受。
- **[kv 丢失]** 结构化字段拍平进 msg → v1 接受（Non-Goal），schema 预留
  msg 之外字段位。
- **[ring 与文件短暂不一致]** 查看器读 ring、文件读盘，二者异步 → 可接受
  （查看器定位"当前会话实时"，历史查文件）。

## Migration Plan

1. **地基**：`crates/logging`（init/格式器/ring/sink）+ `main` 首行接线
   + workspace tracing/log feature——此时只有宿主日志，可独立验证 JSONL。
2. **插件桥**：`service-core` sink 签名 → `service-plugin` Forwarder →
   装载注入——`example-plugin` 加一条测试日志验证端到端。
3. **迁移 + 守门**：~10 处生产输出改分级宏（含 term-rate 报告，同步
   debug-console delta 语义）→ 开 clippy 守门。
4. **查看器**：ring tap → 面板 → 开签路径（移出 debug 门控的共享件）
   → View 菜单 → center-tabs/app-menu-bar delta 对应实现。
5. **验收**：三平台构建 + release 验证文件产出与查看器、插件日志入档、
   CI 守门（release_max_level、feature 一致性、clippy）。

回滚：无数据迁移、无格式消费方，按 commit 单元逆序即可；日志文件为
append-only 新增目录，不影响现有功能。

## Open Questions

- **控制台（debug 构建）格式**：人类可读彩色 vs 统一 JSONL——spike
  flexi 双 target 格式能力后定，不改 spec（spec 只约束文件）。
- **查看器 UX 细节**：新记录增长方向（追加自动滚底 vs 顶部插入）、暂停
  按钮、列宽——实现期定，不改 spec 行为需求。
- **ring 容量**：5000 起步，实现期按内存与体验调，spec 只约束"有界"。
