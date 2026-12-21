# T1 共享动态库落地配方与证据（`t1-dylib-packaging`）

- 日期：2026-12-21
- 前置：`core-contracts-extraction`（A）、`skeleton-registration-assembly`（B）、
  `panel-factory-view-registration`（C）均已合入并归档。
- spike 报告：`Docs/t1-dylib-spike-report.md`（go）；本文件记录**生产实现**
  的最终配方、脚本入口与实测证据。
- 平台范围：macOS arm64（与 spike 一致；Windows/Linux 不在本 change 范围）。

## 1. 最终工件形态

| 工件 | crate-type | 产物 | 说明 |
|---|---|---|---|
| `crates/core`（lib 目标 `app_core`） | `["dylib", "rlib"]` | `libapp_core.dylib` | 折叠 serde/serde_json/tokio/kameo/log/schemars 并 re-export；**注意**：lib 目标名沿用阶段 A 的 `app_core`（避免遮蔽 sysroot `core`），因此文件名是 `libapp_core.dylib`（`core` 动态库概念名） |
| `crates/core-ui` | `["dylib", "rlib"]` | `libcore_ui.dylib` | 折叠 gpui-kit 全栈并 re-export |
| 10 个子系统 crate | `["cdylib", "rlib"]` | `lib<domain>_subsystem.dylib` | 插件导出 `<domain>_register`；`rlib` 保留给 `cargo test -p` 与宿主的类型/契约/视图引用 |
| 宿主 bin | bin | `balabala-agent-gui` | 只链接共享 `app_core`/`core_ui` dylib + `libstd-*.dylib` + 系统框架 |

折叠第三方清单（只由 core/core-ui 直接依赖并 re-export）：
`gpui-kit`、`kameo`、`tokio`、`log`、`serde`、`serde_json`、`schemars`。
`logging` crate 已迁到 `app_core::{log, serde, serde_json}`，不再直接依赖这
三者；宿主与插件的第三方依赖门禁（`crates/core/src/gates.rs` +
`scripts/dep-gate.sh`）覆盖 manifest 与 production `test-support` feature。

插件清单（`scripts/plugins.list` = `src/host/plugins.rs` 的 `PLUGINS`，
测试比对防漂移；顺序 = 既有装配顺序）：

| domain | lib 文件 | 导出符号 |
|---|---|---|
| dialog | `libdialog_subsystem.dylib` | `dialog_register` |
| notice | `libnotice_subsystem.dylib` | `notice_register` |
| file | `libfile_subsystem.dylib` | `file_register` |
| asset | `libasset_subsystem.dylib` | `asset_register` |
| lua | `liblua_language_subsystem.dylib` | `lua_register` |
| cpp | `libcpp_language_subsystem.dylib` | `cpp_register` |
| workspace | `libworkspace_subsystem.dylib` | `workspace_register` |
| agent | `libagent_subsystem.dylib` | `agent_register` |
| missive | `libmissive_subsystem.dylib` | `missive_register` |
| detail | `libdetail_content_subsystem.dylib` | `detail_register` |

## 2. 插件 ABI 与宿主加载器

- **ABI 类型**（`crates/core/src/plugin.rs`）：
  - `HostApi { abi_version, skeleton: *const Skeleton, host_log }`（`#[repr(C)]`）
  - `PluginApi { abi_version, name: *const c_char }`（`#[repr(C)]`）
  - `ABI_VERSION = 1`；`PluginRegisterFn = unsafe extern "C" fn(*const HostApi) -> *const PluginApi`
- **统一注册入口**：各子系统 lib.rs 调用
  `app_core::export_plugin!(<domain>_register, "<domain>")`，宏展开为
  `#[unsafe(no_mangle)] pub unsafe extern "C" fn ...`，内部走
  `assembly::subsystems()` + `Skeleton::declare_subsystem`（端口 + 面板工厂
  注册进宿主共享 `Skeleton`）。入口经 `run_plugin_register`：
  校验宿主/自身 ABI 版本与 skeleton 指针 → `catch_unwind` 执行声明 →
  失败经 `host_log` 点名返回 null，**不跨 C ABI 放 unwind**；成功写一条
  `plugin register ok` 日志（经共享 core logger 到宿主统一漏斗）。
- **宿主加载器**（`src/host/plugins.rs`）：
  - 发现目录：`BALABALA_PLUGIN_DIR` 优先；否则 `current_exe` 位于
    `Contents/MacOS` 时取 `Contents/Frameworks`（macOS bundle）。
  - 动态模式：按清单 `libloading::Library::new` → 校验目录/工件工具链指纹
    → 取 `<domain>_register` 符号 → 宿主侧 `catch_unwind` 包裹调用 → 校验
    返回 `PluginApi`（空指针/ABI 版本/名称）→ 记录句柄 **`ManuallyDrop<Library>`**
    （进程常驻不 `dlclose`：插件端口对象/面板 Entity 的析构代码在 cdylib 里）。
  - 内置模式（开发/测试无插件目录）：用同一清单的同一 `register` 函数
    指针直接调用（同一 `HostApi`/ABI 校验/顺序/对账）。`cargo test --workspace`
    默认走内置模式；bundle 启动走动态模式。
  - `host_log` 回调接入 `app_core::log` 统一日志漏斗。
  - 三条失败诊断路径各有单测：dlopen/文件缺失失败、ABI 版本不匹配、
    入口 panic（均点名插件/路径/版本）；另有工具链指纹不匹配、非法 dylib、
    清单一致性测试。
- **装配接线**：`src/vm/assembly.rs::wire` 在声明宿主参与者后调用
  `host::plugins::register_plugins(&sk)`，随后 `sk.wire()`；注册顺序与
  A/B/C 逐项一致（对账行为不变）。
- **gpui 纪律**：gpui 全局只由宿主 `main` 初始化；插件只消费宿主传入的
  `&mut Window`/`&mut App`；`PanelFactory`/`BuiltPanel` 经共享 `core_ui`
  传递。
- **smoke 验收钩子**：`BALABALA_T1_SMOKE_REPORT=<path>` 时 `main` 短路进入
  `src/host/smoke.rs`，打开真实窗口构建 `TerminalApp`（触发完整 bootstrap +
  插件注册 + shell 工厂预建），首帧后写报告退出；仅验收脚本使用，正常
  启动路径（Launcher 先行）不变。

## 3. 构建/打包/验证脚本与命令

```bash
scripts/dep-gate.sh          # 子系统 normal 边 + production test-support 门禁
scripts/build-shared.sh      # 共享 dylib / 插件 cdylib / libstd 复制 + 指纹侧车
scripts/package-shared.sh    # 组装并 ad-hoc codesign .app（缺工件/指纹不符显式失败）
scripts/verify-shared.sh     # otool/nm/DYLD + bundle 真实窗口 smoke 全套验收
```

- **构建配方**（`scripts/build-shared.sh`，复刻 spike）：
  - `RUSTFLAGS="-C prefer-dynamic -C rpath -C link-arg=-Wl,-rpath,@loader_path"`
    （`BALABALA_RUSTFLAGS` 可覆盖）
  - `cargo build --workspace --target <host-triple> --locked`
  - 复制 `$(rustc --print target-libdir --target <triple>)/libstd-*.dylib`
    到 `target/<triple>/debug/` 与 `deps/`；复制共享 dylib/插件到 `deps/`
  - 输出 `OUT/.toolchain` + 每个产物侧车 `<file>.toolchain`；缺任一必需
    产物点名失败。
- **bundle 布局**（默认 `dist/BalabalaAgentGui.app`，`BALABALA_BUNDLE_DIR`
  可覆盖）：
  ```
  Contents/
    Info.plist                 # CFBundleIdentifier=com.balabala.balabala-agent-gui
    MacOS/balabala-agent-gui
    Frameworks/
      libapp_core.dylib
      libcore_ui.dylib
      libstd-<hash>.dylib
      lib<domain>_subsystem.dylib ×10
    Resources/toolchain/       # .toolchain + 各工件 .toolchain 侧车
  ```
  指纹放 `Resources/toolchain/`（放 Frameworks 会被 codesign 视为未签名
  子组件）。打包脚本清理所有 toolchain 相对 rpath，仅保留
  `@loader_path`/`@loader_path/`；宿主补 `@executable_path/../Frameworks`。
  这样 `libstd` 也解析自 bundle 的 `Frameworks` 而不是 `~/.rustup`。
  ad-hoc `codesign` 顺序：Frameworks dylibs → 宿主 → `.app`，逐个 `--verify`。
- **验证**（`scripts/verify-shared.sh`）：
  1. `otool -L`：宿主与 10 插件只引用 `@rpath/libapp_core.dylib`（带 view
     的再加 `@rpath/libcore_ui.dylib`）与 `@rpath/libstd-*` + 系统库；无
     第三方独立 dylib 项。
  2. `nm -gU`：每个插件对 `gpui_kit|tokio|kameo|_3log|serde_json` 的**定义
     符号数为 0**（全是未定义，由共享 dylib 解析）；宿主 `log::set_logger`
     为 U 且 `libapp_core` 为 T。
  3. bundle 真实窗口 smoke：报告
     `PLUGINS_REGISTERED mode=dynamic:.../Contents/Frameworks count=10 ...`
     + `MAIN_WINDOW_OK window_render_ready=true`；stderr 中 10 条
     `plugin register ok` 证明插件日志经共享 core 漏斗进入宿主 logger。
  4. `DYLD_PRINT_LIBRARIES`：`libapp_core`/`libcore_ui`/`libstd-*`/10 插件
     均从 `Contents/Frameworks` **各加载一次**。
  5. `Contents/Resources/toolchain` 总指纹 + 每个工件侧车与当前工具链一致。
  6. 构建产物/bundle 缺失时自动 build/package，可重复运行。

## 4. 工具链固定与升级回归

- **pin 机制**：`scripts/toolchain.lock` 记录 `rustc 1.99.1` / `cargo 1.99.1`；
  `build.rs` 在每次构建断言 `rustc --version` / `cargo --version` 前缀匹配
  （不匹配直接编译失败），并把完整指纹写进
  `BALABALA_TOOLCHAIN_FINGERPRINT`；`build-shared.sh` 同口径断言并写侧车。
  依赖用 `Cargo.lock` + `--locked`，新增宿主依赖 `libloading = "=0.8.9"` 精确 pin。
- **升级流程**：
  1. 安装新工具链；
  2. 修改 `scripts/toolchain.lock` 两行版本（`rustc`/`cargo`）；
  3. 清空/切换独立 `CARGO_TARGET_DIR`，用新工具链整批重建：
     `RUSTUP_TOOLCHAIN=<new> CARGO_TARGET_DIR=<fresh> scripts/build-shared.sh`；
  4. 同环境 `scripts/package-shared.sh && scripts/verify-shared.sh`；
  5. 确认混用旧产物被拒绝（见下），记录证据后提交 pin 变更。
- **依赖/工具链指纹的混用拒绝**：
  - 加载器校验 `BALABALA_PLUGIN_DIR` / `bundle/Contents/Frameworks` 的
    `.toolchain` 与每个 `<lib>.toolchain` 侧车；不匹配点名 host/产物指纹
    并拒绝启动（`src/host/plugins.rs` 单测 + 混跑实测）。
  - 打包脚本校验输出目录总指纹/每个工件侧车与当前工具链一致；不匹配
    点名拒绝且不产出 bundle（实测）。

### 4.1 基准证据（rustc 1.99.1 / cargo 1.99.1，macOS 27.2.1 arm64）

```
$ scripts/dep-gate.sh
...
✓ 生产构建（normal 边）未点亮 core/core-ui test-support
依赖门禁通过

$ scripts/build-shared.sh
[build-shared] ok:
-rwxr-xr-x@ 180M target/aarch64-apple-darwin/debug/balabala-agent-gui
-rwxr-xr-x@  11M target/aarch64-apple-darwin/debug/libapp_core.dylib
-rwxr-xr-x@ 224M target/aarch64-apple-darwin/debug/libcore_ui.dylib
-rwxr-xr-x@ 1.4M target/aarch64-apple-darwin/debug/libstd-c8df3f17af30326b.dylib
[build-shared] plugins: libdialog_subsystem.dylib ... libdetail_content_subsystem.dylib
[build-shared] toolchain fingerprint:
  rustc 1.99.1 (58cf8f9c3 2026-10-13) | cargo 1.99.1 (5f94df478 2026-08-27)

$ scripts/package-shared.sh
BUNDLE_OK .../dist/BalabalaAgentGui.app

$ scripts/verify-shared.sh
=== S1: 插件无折叠第三方静态副本（nm -gU 定义符号 = 0）===
  ✓ 10/10 插件 第三方定义符号 0
=== S2/S4: host 非泛型锚点为 U、共享 dylib 定义 ===
  ✓ host log::set_logger=U / libapp_core= T
-- smoke report:
PLUGINS_REGISTERED mode=dynamic:.../Contents/Frameworks count=10 names=dialog,notice,file,asset,lua,cpp,workspace,agent,missive,detail
MAIN_WINDOW_OK window_render_ready=true
  ✓ plugin logs reached host logger sink (10 records)
  ✓ 10/10 插件 loaded from Frameworks once
  ✓ shared dylibs + libstd loaded from Frameworks once
=== S7: 工具链指纹 ===
  ✓ bundle toolchain fingerprint matches
=== all shared-dylib checks passed ===
```

### 4.2 升级证据（rustc/cargo 1.100.1，整批重建）

按升级流程临时把 `scripts/toolchain.lock` 改为 1.100.1，独立
`CARGO_TARGET_DIR=/tmp/t1-target-1100`、`BALABALA_BUNDLE_DIR=/tmp/t1-bundle-1100/BalabalaAgentGui.app`：

```
$ RUSTUP_TOOLCHAIN=1.100.1 CARGO_TARGET_DIR=/tmp/t1-target-1100 ... scripts/build-shared.sh
[build-shared] ok:
libstd-3bb7ccccee13ac74.dylib（libstd 文件名随工具链变化，重新复制）
[build-shared] toolchain fingerprint:
  rustc 1.100.1 (20ddd0171 2026-11-25) | cargo 1.100.1 (3acc79c0c 2026-11-05)

$ ... scripts/package-shared.sh  -> BUNDLE_OK /tmp/t1-bundle-1100/BalabalaAgentGui.app
$ ... scripts/verify-shared.sh  -> all shared-dylib checks passed
  ✓ 10/10 插件 第三方定义符号 0
  ✓ host log::set_logger=U / libapp_core= T
  ✓ PLUGINS_REGISTERED mode=dynamic ... count=10
  ✓ MAIN_WINDOW_OK window_render_ready=true
  ✓ plugin logs reached host logger sink (10 records)
  ✓ shared dylibs + libstd loaded from Frameworks once
  ✓ bundle toolchain fingerprint matches
```

### 4.3 混用工具链 / 缺工件拒绝证据

- **加载器拒绝混用**（1.99.1 bundle 宿主 + 1.100.1 插件目录）：
  ```
  SMOKE_FAILED terminal app bootstrap failed: 插件注册失败: 工具链指纹不匹配:
    host="rustc 1.99.1 ... | cargo 1.99.1 ..."，
    artifact(.toolchain)="rustc 1.100.1 ... | cargo 1.100.1 ..."
    （拒绝混用不同工具链的产物，请整批重建）
  ```
  进程非零退出，未继续加载混用插件。
- **打包脚本拒绝混用**（1.100.1 工具链 + 1.99.1 产物目录）：
  ```
  package-shared: 工具链指纹不匹配（产物目录 vs 当前工具链）
    当前: rustc 1.100.1 ... | cargo 1.100.1 ...
    产物: rustc 1.99.1 ... | cargo 1.99.1 ...
  ```
  退出码 1，未生成 `/tmp/mix-bundle.app`。
- **缺必需工件**（空 `CARGO_TARGET_DIR`）：
  ```
  package-shared: 缺少必需工件，拒绝打包：
    .../balabala-agent-gui
    .../libapp_core.dylib
    .../libcore_ui.dylib
    .../lib<domain>_subsystem.dylib ×10
    .../libstd-*.dylib
  ```
  退出码 1，未生成 `.app`。
- **改指纹拒绝**（把 `libcore_ui.dylib.toolchain` 改成 `rustc 0.0.0` 后打包）：
  ```
  package-shared: 工件工具链指纹不匹配: libcore_ui.dylib
    当前: rustc 1.99.1 ...
    产物: rustc 0.0.0 ...
  ```
  退出码 1，既有 bundle 未被破坏；恢复侧车后重新打包/验证通过。
- **单测**：`cargo test -p core plugin`（5 项，ABI 拒绝/panic 拦截/host_log）
  与 `cargo test -p balabala-agent-gui --bin balabala-agent-gui host::plugins`
  （9 项，含缺失文件、非法 dylib、ABI 不匹配、入口 panic、指纹不匹配、
  清单一致性）。

## 5. 验证与回归

```bash
cargo build --workspace
cargo test --workspace
cargo clippy --workspace --all-targets --locked
./scripts/dep-gate.sh
./scripts/build-shared.sh && ./scripts/package-shared.sh && ./scripts/verify-shared.sh
openspec validate t1-dylib-packaging --strict
```

- 阶段 A/B/C 行为门禁（wake 节拍 16/50ms、版本门快照、on_crash 只上报、
  开签唯一实现、overlay 常驻、collapse 单写者、quit/close 单槽、
  `copy_enabled` 选区读、槽位/pinned）在 `cargo test --workspace` 全量保持。
- 已知现象：debug 产物 `libcore_ui.dylib` 约 224MB（含 gpui 全栈 debuginfo，
  linker `__eh_frame section too large` 警告与 spike 一致）；release/strip
  优化不在本 change。
- `src/host/plugins.rs` 与 `scripts/plugins.list` 的一致性有单测；
  `crates/core/src/gates.rs::third_party_only_via_facade` 已把 `log` 纳入并
  取消 `logging` 例外（logging 已改走 `app_core` facade）。
