# Proposal

## Why

整个应用没有任何日志设施：生产代码用散落的 `println!`/`eprintln!` 承担
"失败仅日志"惯例（约 10 处），而 Windows release 是 GUI 子系统，这些输出
直接丢失——release 下"日志"等于什么都没发生。插件侧更糟：`log` 的全局
logger 是 per-image 静态，cdylib 镜像里永远是 `NopLogger`，插件自己的日志
与 kameo 的 tracing 事件构成**静默黑洞**（与 D12 踩过的跨 dylib 分叉同源）。
依赖树（mio 已开 `log` feature、gpui/kameo 走 tracing）产生的日志也无人
接收。现场排障无文件可查，插件问题无法观察。

## What Changes

- **核心日志组件**（新 workspace crate `logging`）：`main` 第一行 init，
  flexi_logger 骨干，JSONL 结构化记录**双输出**——落盘文件 + 内存 ring
  buffer（供查看器）。
- **结构化记录**：每条记录必含 `ts` / `level` / `tag`（DisplayTag，当前 =
  crate 名，从 target 单点派生、后续可细化）/ `target`（全路径）/
  `src`（`host` | `plugin:<id>`，消歧共享依赖的同名 target）/ `msg` /
  `file`/`line`（有则带）。宿主记录与插件转发记录经**同一格式器**，形状
  保证一致。
- **分级保证（三道闸门）**：编译期 `STATIC_MAX_LEVEL`（默认 debug=Trace /
  release=Info，保持默认，不放开 release）、运行期 `set_max_level`（插件
  镜像 init 显式设 Trace、过滤下沉宿主）、宿主权威 filter（唯一过滤点，
  运行时可调）。默认 spec debug=Debug / release=Info，`RUST_LOG` 环境变量
  可覆盖。
- **插件桥（方案 A）**：插件镜像首次 create 时 `Once` 装 Forwarder +
  `set_max_level(Trace)`；`Record` 拍平为基本类型元组经注入 fn ptr（D12
  同款，签名落 `service-core`）送宿主 sink；workspace 统一开启 tracing 的
  `log` feature，把 kameo/gpui 等 tracing 事件收编进同一条 `log` 管道。
  不做子进程日志（已排除）。
- **滚动与落盘**：双条件 `Age(Day) ∩ Size(10MB)` 先到先转、时间戳命名、
  保留 14 份、阻塞直写（崩溃前最后几行不丢）；目录 ProjectDirs data_dir
  （与 history/theme 同居）。
- **存量迁移（现在做）**：约 10 处生产 `println!`/`eprintln!` → 分级宏，
  含 debug-console spec 锚定的 term-rate 周期 stderr 报告（同步 delta 该
  spec）；测试代码与 build.rs 不动；clippy `print_stdout`/`print_stderr`
  restriction 守门防回流。
- **日志查看器**：View 菜单入口（**release 可用**，不走 debug 门控），
  中心页签 live tail，按 level/tag/src 过滤 + 文本搜索，数据来自 ring
  buffer；打开时初始 drain、重复打开去重聚焦。

## Capabilities

### New Capabilities

- `logging`: 应用日志的产生、结构、分级过滤、落盘滚动、插件跨 dylib
  汇入，以及日志查看器（ring 数据源、live tail、过滤交互）。

### Modified Capabilities

- `app-menu-bar`: View 菜单新增 Logs 入口项——release 构建同样存在，
  选中打开（或聚焦）日志查看器中心页签。
- `center-tabs`: 日志查看器经独立于文件后端与 debug section 的专用入口
  开签，固定 id 去重、console 之后追加、可关可重开。
- `debug-console`: term-rate 的周期报告源从 stderr 改为日志系统（记录
  结构与持续输出语义不变，读快照不消费的语义不变）。

## Impact

- **新 crate**：`crates/logging`（host 侧 init、格式器、ring、sink 实现）。
- **跨 dylib 契约**：`service-core` 增加 sink 函数签名；`service-plugin`
  增加 Forwarder（Once init + 拍平转发）；`example-plugin` 无需改动即可
  被覆盖（脚手架统一处理）。
- **依赖**：新增 `flexi_logger`（+ `serde_json` 已有）；workspace 统一开
  `tracing` 的 `log` feature。
- **主程序**：`src/main.rs` 首行 init；`src/menu.rs` View 菜单；查看器
  面板与开签路径**不受 `#![cfg(debug_assertions)]` 门控**（B 方案连带
  后果，design 展开）；约 10 处生产输出迁移。
- **守门**：clippy restriction `print_stdout`/`print_stderr`（测试与
  build.rs 豁免）。
- **规格**：`logging` 新建；`app-menu-bar` / `center-tabs` /
  `debug-console` 各加/改需求；`debug-console` 的 debug 门控承诺**不变**
  （查看器不住进 debug 注册表）。
