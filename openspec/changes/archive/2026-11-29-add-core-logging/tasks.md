# Tasks

## 1. 地基：logging 核心组件与 init

- [x] 1.1 新建 `crates/logging` crate 骨架并加入 workspace 成员，添加
      `flexi_logger` 依赖（`serde_json` 已有）；验证：`cargo build -p logging`
      通过，模块文档说明组件职责（init/格式器/ring/sink）。
- [x] 1.2 实现 init：JSONL 落 `ProjectDirs` data_dir、双条件滚动
      （Age(Day) ∩ Size(10MB)、时间戳命名、keep 14、阻塞直写）、默认
      spec（debug=Debug / release=Info）+ `RUST_LOG` 覆盖；验证：单测断言
      ①记录写出后立即可读 ②滚动/保留配置生效（临时目录）③目录不可写时
      init 不 panic、应用路径继续（对应 spec "Unwritable log directory
      does not block startup"）。
- [x] 1.3 实现单点格式器与 DisplayTag 派生（target 第一段、`_`→`-`），
     产出 schema 字段 ts/level/tag/target/src/msg/file/line；验证：单测
      断言字段齐全、`agent_service::shell`→`agent-service`、宿主与构造
      Record 两条路径 JSON 形状逐字段一致。
- [x] 1.4 实现有界 ring buffer（容量 5000 起步）+ 订阅 API（打开时初始
      drain、新记录通知）；验证：单测断言容量封顶丢最旧、订阅者收到
      通知、drain 返回既有记录。
- [x] 1.5 `logging::init()` 接为 `src/main.rs` 第一行（Windows TERM
      设置之前无依赖关系，取最前）；验证：启动应用（到 Launcher 即可）
      后 data_dir 出现含启动期记录的 JSONL 文件（对应 spec "Launcher-phase
      records are captured"）。

## 2. 插件桥：镜像内 Forwarder + 宿主 sink

- [x] 2.1 `service-core` 增加 sink 跨边界签名（拍平元组
      level/target/file/line/msg + src_id，不传 `log::Record`、不走
      TypeId）；验证：两侧 `cargo build` 通过，签名单元测试（宿主实现桩
      sink 接收拍平参数）。
- [x] 2.2 `service-plugin` 实现 Forwarder：镜像首次 create 时 `Once`
      装本镜像 logger + `set_max_level(Trace)`，Record 拍平后经注入
      fn ptr 送宿主；验证：单测用 mock sink 断言拍平字段无损（level
      枚举、target、file/line、msg）。
- [x] 2.3 loader 装载时注入宿主 sink 与插件 id（`plugin:<id>` 标签进
      镜像静态），`example-plugin` 加一条自检日志；验证：集成测试装载
      example-plugin，宿主捕获记录 `src=plugin:example-plugin` 且出现在
      同一 JSONL（对应 spec "Plugin's own record appears in the shared
      log"）。
- [x] 2.4 workspace 统一开启 `tracing` 的 `log` feature（宿主与插件两侧
      Cargo.toml 注释互指，防 `-p` 构建分叉）；验证：集成测试触发插件内
      kameo tracing 事件与宿主侧 tracing 事件，均以 log 记录形式被捕获
      （对应 spec "Dependency events inside a plugin are captured" 与
      "Framework tracing event becomes a record"）。

## 3. 存量迁移与守门

- [x] 3.1 迁移 8 处生产输出为分级宏（app.rs 4——含两处 `[notice]`
      println、launcher 2、agent-service shell 1、terminal grid 诊断 1；
      term-rate 周期报告另见 3.2），按语义定级（失败=warn/error、
      诊断=debug/info）；验证：`grep` 断言
      生产路径无 `println!/eprintln!`，`cargo test` 全绿（测试代码与
      build.rs 不动）。
- [x] 3.2 迁移 term-rate 周期报告到日志系统（对应 debug-console delta：
      报告源改 logging、"reads without consuming" 语义不变）；验证：
      既有 term-rate 面板测试通过，报告在 section 开着时窗口不中断
      （spec scenario "Opening the section does not disturb counting"）。
- [x] 3.3 启用 clippy `print_stdout`/`print_stderr` restriction（tests/
      build.rs 局部豁免）；验证：`cargo clippy --all-targets` 干净，
      在生产路径临时加一行 `println!` 能被 lint 抓住（对应 spec "Lint
      gate rejects raw output"）。
- [x] 3.4 CI 红线守卫：①`cargo tree -e features` 断言全图无
      `log/release_max_level_*` ②断言两侧 `tracing/log` feature 一致
      启用；验证：守卫脚本对当前仓库通过，且人为加该 feature 时失败
      （脚本自测一次）。

## 4. 日志查看器（release 可用）

- [x] 4.1 把开签/摘表共享路径从 `#![cfg(debug_assertions)]` 门控中解出
      （移入非门控模块或抽共享 helper，debug 门控承诺不变）；验证：
      `cargo build --release` 通过且 debug 构建 section 开帧行为回归
      （既有 debug 面板测试）。
- [x] 4.2 查看器面板 Entity：订阅 ring live tail（打开初始 drain +
      增量追加）、level/tag/src 过滤 + msg 文本搜索；验证：过滤器单测
      （含 spec "Level filter narrows the display"、"Source filter
      isolates plugin records" 场景）与面板组件测试。
- [x] 4.3 查看器专属开签入口（固定 id、独立于文件后端与 debug section
      注册表、可关可重开去重）；验证：测试覆盖 spec center-tabs 四个
      scenario（开在 console 后、重复选中聚焦单签、关闭后重开 fresh、
      不经 debug 注册表）。
- [x] 4.4 View 菜单加 Logs 项（release 常驻、开签/聚焦去重、Launcher
      阶段不出现）；验证：菜单测试断言 item 存在与分发行为（对应 spec
      app-menu-bar 三个 scenario），release 构建肉眼可见。
- [x] 4.5 查看器内"记录级别"控制（调用 flexi 运行时 spec，宿主权威
      过滤对插件同样生效）；验证：测试断言运行时调低级别后宿主与插件
      的 debug 记录均进入输出（spec "Runtime filter change affects plugin
      records"）。若该控制被否决，删除本任务并把该 scenario 从 spec
      delta 中撤除。
- [x] 4.6 release 验收：release 构建运行 → View > Logs 打开 →
      实时看到宿主与插件记录、过滤生效；验证：手工/截图记录一次，
      JSONL 文件与查看器内容同源一致。

## 5. 集成验收

- [x] 5.1 全量回归：`cargo test` + `cargo clippy --all-targets` +
      `cargo build --release` 全绿；验证：命令输出。
- [x] 5.2 spec 场景抽查：RUST_LOG 覆盖（release=debug 可见 debug 记录）、
      滚动保留 ≤14 份、崩溃前记录落盘（kill -9 后读文件）、插件记录
      src 标签；验证：逐条对应 logging spec scenario 的测试或脚本断言。
- [x] 5.3 `openspec validate add-core-logging` 保持通过；验证：命令输出
      valid。

## Workflow follow-up

- 评审通过后 `openspec archive add-core-logging`（含 spec delta 同步到
  主 specs：logging 新建、app-menu-bar/center-tabs/debug-console 合入）。
- 归档后复验 `openspec list --specs` 含 `logging`。
