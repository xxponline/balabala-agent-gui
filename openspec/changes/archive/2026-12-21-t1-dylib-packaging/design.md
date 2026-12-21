# Design

## Context

见 `proposal.md` - Why。实施前置 = 阶段 A/B/C 已合入，本 change 只换工件
形态与加载/打包方式：

- **spike 结论与可复现配方**：`Docs/t1-dylib-spike-report.md`（go，S1–S8
  全过）；探针工作区 `spikes/t1-dylib/`（`build.sh`/`verify.sh`/`package.sh`、
  `probe-core`/`probe-core-ui`/`probe-plugin`/`probe-host`）。基准工具链
  rustc/cargo 1.99.1（macOS 27.2.1 arm64），1.100.1 整批重建通过。
- **spike 验证的形态**：只让 `core`（无 gpui）与 `core-ui`（含 gpui-kit）
  声明 `crate-type = ["dylib", "rlib"]`；第三方依赖静态折叠进这两份 dylib
  并 `pub use` re-export；宿主与插件只依赖 core/core-ui（A 的 3.4 已落
  facade 与门禁）。
- **A/B/C 已提供的接口**：端口契约（`app_core::contract::*`）、`Skeleton`
  （`PortKey`/declare/wire/seal）、`core_ui::panel::PanelFactory`；本 change
  不改这些协议。
- **spike 的工程注意事项**：`--target <host-triple>`（避免 host/target 两份
  同名 rlib 冲突）、显式 `-C link-arg=-Wl,-rpath,@loader_path`（cargo 1.100
  的 `-C rpath` 行为变化）、复制 `libstd-*.dylib`、生产不开 `test-support`
  feature、入口不 panic、`dlclose` 时机。

## Goals / Non-Goals

**Goals:**

- `core`/`core-ui` = 共享 dylib；子系统 = cdylib 插件；宿主 bin 链接同一份。
- 统一 C 注册入口 + 宿主加载器（`libloading`）；插件经共享 `Skeleton` 注册
  端口与面板工厂（与内置子系统同协议）。
- macOS bundle 携带共享 dylib/插件/`libstd`，rpath + codesign 后可启动。
- 工具链与依赖 pin、整批重建；门禁与验证脚本可复现（复刻 spike
  `verify.sh`/`package.sh` 到 `scripts/`）。

**Non-Goals:**

- 不做 T2（跨进程 RPC；端口 impl 换远程代理）——远期台阶。
- 不改端口契约 / Skeleton / PanelFactory 语义（A/B/C 范围）；不改任何子系统
  行为。
- 不逐个把第三方 crate 做成 `.dylib`（spike 实测不可复现；走聚合 facade）。
- 不做热插拔/运行时卸载插件（进程生命周期常驻）；不做插件崩溃隔离（同进程，
  隔离属 T2）。

## Decisions

### D1 工件形态与依赖门禁

- `crates/core/Cargo.toml`、`crates/core-ui/Cargo.toml`：
  `[lib] crate-type = ["dylib", "rlib"]`（rlib 保留给测试/主机内目标单测）。
- 子系统 crate（`crates/*-subsystem`）：`[lib] crate-type = ["cdylib"]`
  （如测试需要外部链接可加 `"rlib"`；实施期按 `cargo test -p <crate>` 需要
  验证）。`logging`/宿主 bin 保持 bin/rlib。
- 宿主与插件**禁止**直接依赖 `gpui-kit`/`kameo`/`tokio`/`log`/`serde`/
  `serde_json`（A 的 6.1 门禁测试兜底；本 change 增加对构建形态的校验）。
- 生产构建不开 `test-support`（spike §0 注）；feature 统一由同一 workspace
  构建保证。

### D2 构建配方（复刻 spike §S1）

- `RUSTFLAGS="-C prefer-dynamic -C rpath -C link-arg=-Wl,-rpath,@loader_path"`
  （`PROBE_RUSTFLAGS` 可覆盖）；`cargo build --workspace --target <host-triple>
  --locked`。
- 构建后把 `$(rustc --print target-libdir --target <triple>)/libstd-*.dylib`
  拷入输出目录与 `deps/`。
- 脚本落地：`scripts/build-shared.sh`（或 Makefile 任务）；CI 用同一脚本。
- 备选：逐个依赖 `crate-type=dylib`（spike 实测失败：`no_std`/双份 rlib/
  install_name 冲突）；`-C prefer-dynamic` 单独使用（不够：第三方 rlib 仍
  静态编入）。

### D3 C 注册入口与宿主加载器

- `core`（或 `core-ui`，按是否含 gpui 分）导出最小 ABI 类型（`#[repr(C)]`）：

```rust
#[repr(C)]
pub struct HostApi {
    pub abi_version: u32,
    pub skeleton: *const Skeleton,        // 宿主所有（内部同步）
    pub host_log: Option<unsafe extern "C" fn(ptr: *const u8, len: usize)>,
}
#[repr(C)]
pub struct PluginApi {
    pub abi_version: u32,
    pub name: *const c_char,
    // 端点标识（端口/工厂 key 字符串），供宿主校验与诊断
}
```

- 插件导出：`#[unsafe(no_mangle)] pub unsafe extern "C" fn
  <plugin>_register(host: *const HostApi) -> *const PluginApi`；入口内
  `catch_unwind`，失败返回 null 并经 `host_log` 报错——**不跨 C ABI 放
  unwind**。
- 端口读写走共享 `core` dylib 的 Rust ABI（`Skeleton::provide/get`、
  `Arc<dyn Port>`、`PanelFactory`），不走 C 字节流（spike §0.2 已证）。
- 宿主加载器（`src/host/plugins.rs` 或等价）：`libloading::Library` 按插件
  目录扫描/清单加载 → 校验 `abi_version` → 调 `register` → 记录
  `PluginApi`；**库句柄与插件创建的 gpui Entity 同寿命**：进程常驻不
  `dlclose`（或等所有端口对象/Entity 销毁后才 drop）；gpui 全局只由宿主
  `Application::new`/init 初始化（插件不得自建 app/窗口）。
- 内置子系统与插件走同一注册协议：实施期可先保留「内置」编译形态（同一
  `register_*` 函数直接调用），再在同一构建里切为 dlopen——便于分步验收与
  保留回退开关（D6）。

### D4 打包 / 签名

- bundle 布局：`Contents/MacOS/<host>`、`Contents/Frameworks/` 放
  `libcore.dylib`、`libcore_ui.dylib`、各插件 cdylib、`libstd-*.dylib`。
- `install_name_tool` / 链接期设置：宿主 `@executable_path/../Frameworks`，
  插件 `@loader_path`；用 `otool -L` 验证所有依赖项均为 `@rpath`/系统库。
- codesign（ad-hoc 或本机可用身份）+ `codesign --verify`；启动后验证插件
  注册与主窗口。
- 缺任一必需工件 → 打包脚本显式失败点名（对应 spec 场景）。

### D5 工具链固定与升级

- 记录 pin：`rust-toolchain.toml`（或构建脚本/CI 断言 `rustc --version`
  与清单一致）；依赖精确 pin（`=`/rev）+ `Cargo.lock --locked`。
- 构建产物记录工具链指纹（如 dylib 旁 `.toolchain` 或 bundle `Info.plist`
  字段）；宿主加载/打包校验：混用工具链产物 → 明确报错拒绝（对应 spec 场景）。
- 升级流程：改 pin → 整批重建（core/core-ui/插件/宿主）→ 复跑 S1–S8 验证
  脚本 → 打包验证。

### D6 回退开关（可选）

- `--features embedded-plugins`（或等价构建模式）：子系统回退为 rlib 直接
  链入宿主、宿主不 dlopen；注册协议与 Skeleton 不变。用于 T1 上线初期应急
  与 CI 对照；默认走插件形态（实施期定是否首版即提供）。

## Risks / Trade-offs

- Rust dylib 无 ABI 稳定承诺 → pin 工具链 + 整批重建 + 升级门禁与验证脚本；
  混用构建直接拒绝（D5）。
- `dlclose` 与 gpui Entity 生命周期 → 库句柄进程常驻不卸载；不做运行时
  卸载（Non-Goals）。
- 同进程插件崩溃影响宿主 → T1 不提供隔离（属 T2）；插件入口 panic 由
  `catch_unwind` 拦截并上报，不静默。
- 打包/签名踩坑（rpath、`@loader_path`、codesign、`libstd` 复制、cargo
  1.100 `-C rpath` 行为变化）→ 直接复刻 spike `package.sh`/`build.sh` 并
  入 `scripts/` 做门禁。
- 平台覆盖：spike 仅验 macOS arm64；Windows/Linux 的 dylib/dll 与 rpath
  语义不同 → 首版按 macOS 交付，其他平台列为 Open Question/后续任务。
- 调试与体积：dylib 形态下符号裁剪/调试信息组织需验证（可先保留 debug
  符号，release 优化另议）。
- 子系统 crate 改 `cdylib` 后 `cargo test -p <crate>` 需要 `rlib` 目标
  （crate-type 同时含 `rlib`）或测试走宿主集成测试 → 实施期逐 crate 验证。

## Migration Plan

1. 依赖前置确认：A（含 6.1 facade 门禁）、B、C 已合入后再开工。
2. crate-type 与构建脚本（`scripts/build-shared.sh`）；`cargo test --workspace`
   在加 `rlib` 后保持绿。
3. 插件入口与宿主加载器（先内置形态 + 统一 `register` 符号，再切 dlopen）。
4. 子系统插件化（逐 crate 导出 `register`；含 view 的走 `core_ui`）。
5. 打包/签名脚本与启动验证（复刻 `spikes/t1-dylib/package.sh` + `verify.sh`）。
6. 工具链 pin/指纹校验 + 升级回归脚本；复跑 S1–S8 证据入 CI/文档。
7. 回滚：切换 D6 的内嵌构建开关（或 revert crate-type/加载器改动）；注册
   协议与端口契约不受影响。

## Open Questions

- 插件边界粒度：每个子系统一个 cdylib，还是按域聚合（实施期按编译时间/
  依赖图定）。
- Windows/Linux 是否首版覆盖（spike 仅验 macOS；建议首版 macOS，其余平台
  列后续 change）。
- 是否保留「内嵌构建」开关（D6）及默认值。
