# Proposal

## Why

T1 spike 已通过（`Docs/t1-dylib-spike-report.md`，commit `5130c4a`）：在
`core` / `core-ui` 作为唯一第三方 facade dylib（静态折叠 gpui-kit / tokio /
kameo / log / serde，经 `pub use` re-export）的形态下，宿主与插件共享同一份
动态库可通过 Rust ABI 安全传递 `Arc<dyn Port>`、`PortKey<T>` downcast、
`&mut App` + gpui Entity，且 TypeId / 全局单例 / logger 唯一、panic 可被
宿主 `catch_unwind` 接住、bundle + rpath + codesign 可启动。

本 change 把 spike 形态落成生产实现：子系统以 cdylib 插件出货、宿主经统一
C 入口加载并注册进 Skeleton、打包产物携带共享 dylib 与 `libstd`、工具链
整批固定与升级重建。实施前置：**阶段 A（`core-contracts-extraction`，含
facade 折叠）、B（`skeleton-registration-assembly`）、C
（`panel-factory-view-registration`）已合入**——三者提供端口契约、Skeleton
装配与 PanelFactory；本 change 只换「工件怎么编、怎么装、怎么加载」。

## What Changes

- **工件形态**：`core` / `core-ui` 以 `crate-type = ["dylib", "rlib"]` 出货；
  子系统 crate 以 `crate-type = ["cdylib"]` 出货（含 view 的经 `core-ui`
  使用共享 gpui）；宿主可执行文件链接同一份 `core`/`core-ui`。宿主与插件
  **不直接依赖** `gpui-kit`/`kameo`/`tokio`/`log`/`serde`/`serde_json`
  （阶段 A 已建门禁；本 change 落地构建形态校验）。
- **构建配方**：`RUSTFLAGS="-C prefer-dynamic -C rpath -C link-arg=-Wl,-rpath,@loader_path"`
  + `--target <host-triple>` + `--locked`；构建后把 `libstd-*.dylib` 拷入
  输出目录与 `deps/`（spike §S1 可复现配方，脚本化进 `scripts/`）。
- **插件入口与宿主加载**：每个插件导出
  `extern "C" fn <plugin>_register(*const HostApi) -> *const PluginApi`
  （`#[repr(C)]` 最小函数表：ABI 版本 + 共享 Skeleton 指针 + 可选 `host_log`
  回调；入口 `catch_unwind`，不跨 C ABI 放 unwind）；宿主用 `libloading`
  `dlopen` 并保持库句柄存活（插件端口对象与插件创建的 gpui Entity 全部销毁
  前不得 `dlclose`；默认进程生命周期常驻）；gpui 全局只由宿主初始化。
- **注册贯通**：插件在 `register` 内把端口与 `PanelFactory` 注册进共享
  `Skeleton`（A/B/C 的 `declare`/`wire`/`panel` 协议不变）；宿主从封表取口，
  与内置子系统同一形态。
- **打包/签名**：macOS bundle 布局 `Contents/MacOS/<host>` +
  `Contents/Frameworks/{libcore*.dylib, libcore_ui*.dylib, 各插件 cdylib,
  libstd-*.dylib}`；install_name / rpath 用 `@executable_path/../Frameworks`
  与 `@loader_path`；ad-hoc（或本机可用）codesign 后启动验证插件注册。
- **工具链与依赖固定**：pin `rustc`/`cargo` 版本（spike 基准 1.99.1，已验证
  1.100.1 整批重建）；依赖精确 pin + `Cargo.lock --locked`；混用不同工具链
  构建的宿主/共享 dylib/插件不受支持（打包校验拒绝或加载即失败）；升级 =
  整批重建 + 复跑 spike 验证清单（§S1–S8）。
- **回退开关（可选，实施期定）**：保留「静态内嵌构建」（crate-type 回退
  rlib、宿主不 dlopen）作为应急形态，与插件形态共用同一注册协议。

## Capabilities

### New Capabilities

（无。）

### Modified Capabilities

- `app-packaging`: 打包产物新增共享 `core`/`core-ui` dylib、插件 cdylib 与
  `libstd-*.dylib` 的携带与 rpath/codesign 契约；新增「插件共享同一份
  core/core-ui 实例（无第三方静态副本）」与「工具链升级整批重建」要求。

## Impact

- `Cargo.toml`（根/各子系统 crate-type 与依赖门禁）、`rust-toolchain.toml`
  或工具链记录、构建与打包脚本（`scripts/`，参照 `spikes/t1-dylib/`
  `build.sh`/`verify.sh`/`package.sh`）。
- `src/`：宿主插件加载器（dlopen + `register` 调用 + 句柄生命周期）、装配
  入口从「Rust 直接调用各子系统 declare」切到「内置子系统 + dlopen 插件
  同一注册协议」。
- 子系统 crate：lib 边界导出 `register`（`#[unsafe(no_mangle)] extern "C"`），
  cdylib 目标；内部逻辑零改（A/B/C 的端口/Skeleton/PanelFactory 已就绪）。
- 打包/发布：macOS bundle 内容物、codesign、rpath、`libstd` 复制；CI 产物
  布局与工具链版本记录。
- 验收门禁：`otool -L` 指向同一 dylib、`nm`/`DYLD_PRINT_LIBRARIES` 证明无
  第三方静态副本；`cargo test --workspace` 绿；打包产物启动并注册插件成功；
  `openspec validate t1-dylib-packaging --strict` 通过。
