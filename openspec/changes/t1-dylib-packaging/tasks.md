# Tasks

> 前置：`core-contracts-extraction`（含 3.4 facade / 6.1 门禁）、
> `skeleton-registration-assembly`、`panel-factory-view-registration` 已合入。

## 1. 工件形态与构建配方

- [ ] 1.1 `crates/core` 与 `crates/core-ui` 设 `[lib] crate-type = ["dylib", "rlib"]`；各子系统 crate 设 `crate-type = ["cdylib", "rlib"]`（保留 rlib 供 `cargo test -p` 单元测试）；验证 `cargo build --workspace` 与 `cargo test --workspace --no-run` 通过。
- [ ] 1.2 落 `scripts/build-shared.sh`（复刻 `spikes/t1-dylib/build.sh`：`RUSTFLAGS="-C prefer-dynamic -C rpath -C link-arg=-Wl,-rpath,@loader_path"` + `--target <host-triple>` + `--locked` + 复制 `libstd-*.dylib` 到输出与 `deps/`）；验证脚本可复现构建并产出 `libcore.dylib`/`libcore_ui.dylib` 与各插件 cdylib。
- [ ] 1.3 依赖门禁扩展：除 `core`/`core-ui` 外任何 crate 的 `Cargo.toml` 不得直接依赖 `gpui-kit`/`kameo`/`tokio`/`log`/`serde`/`serde_json`（测试或脚本）；并验证生产构建不点亮 `test-support` feature。

## 2. 插件入口与宿主加载器

- [ ] 2.1 在 `core`/`core-ui` 落 `#[repr(C)]` `HostApi` / `PluginApi` 最小 ABI 类型与 ABI 版本常量（`probe-core` 形态）；插件共享 `Skeleton` 指针；验证宿主侧单测覆盖 ABI 版本不匹配拒绝。
- [ ] 2.2 宿主加载器（`src/host/plugins.rs` 或等价）：按清单/目录 `libloading::Library::new` 加载插件 → 校验 `abi_version` → 调 `extern "C" fn register` → 记录句柄（进程常驻，不 `dlclose`；`host_log` 回调接入统一日志漏斗）；入口 `catch_unwind` 包裹，失败经日志点名；验证加载失败/ABI 不匹配/入口 panic 三条诊断路径有测试。
- [ ] 2.3 内置子系统与插件统一注册协议：各子系统导出 `#[unsafe(no_mangle)] pub unsafe extern "C" fn <domain>_register(host: *const HostApi) -> *const PluginApi`，内部走 A/B 的 `Subsystem::declare`（端口 + 面板工厂注册进共享 `Skeleton`）；宿主启动流程改为「内置清单 + 加载的插件」同一注册循环；验证 `cargo test --workspace` 全绿、注册顺序/对账行为不变。

## 3. 打包与签名

- [ ] 3.1 打包脚本（`scripts/package-shared.sh`，复刻 `spikes/t1-dylib/package.sh`）：组装 `.app`（`Contents/MacOS/<host>` + `Contents/Frameworks/{libcore.dylib, libcore_ui.dylib, 各插件 cdylib, libstd-*.dylib}`）、设置 `@executable_path/../Frameworks` / `@loader_path` rpath、codesign 与 `--verify`；缺任一必需工件时显式失败点名；验证脚本跑通并产出可启动 bundle。
- [ ] 3.2 打包产物验证脚本（`scripts/verify-shared.sh`，复刻 `spikes/t1-dylib/verify.sh`）：`otool -L` 断言宿主与插件均指向 `@rpath` 共享 dylib、`nm`/`DYLD_PRINT_LIBRARIES` 断言无第三方静态副本、启动产物并断言插件注册与主窗口渲染成功；验证脚本在干净重建后可重复通过。

## 4. 工具链固定与升级回归

- [ ] 4.1 pin 工具链与依赖：落 `rust-toolchain.toml`（或构建断言 `rustc --version`），依赖精确 pin + `--locked`；构建产物写入工具链指纹；宿主加载/打包校验混用工具链产物时显式报错拒绝；验证「改指纹 → 拒绝」测试/脚本通过。
- [ ] 4.2 工具链升级回归：记录升级流程（改 pin → 整批重建 core/core-ui/插件/宿主 → 复跑验证脚本）；在升级到新 rustc（如 1.100.1）上实跑一遍并产出证据；验证混用工具链场景按预期失败（对应 spec 场景）。

## 5. 集成与回归验收

- [ ] 5.1 全量回归：`cargo test --workspace` 绿（含 `libcore`/`libcore_ui` rlib 目标下的单测与宿主集成测试）；A/B/C 的行为门禁（wake 节拍、版本门、槽位/pinned、开槽动词等）全部保持。
- [ ] 5.2 交付验收：`scripts/build-shared.sh && scripts/package-shared.sh && scripts/verify-shared.sh` 一键通过；`openspec validate t1-dylib-packaging --strict` 通过；把最终配方与证据补进 `Docs/t1-dylib-spike-report.md` 或新 `Docs/t1-dylib-rollout.md`。

## Workflow follow-up

- 归档本 change；T2（跨进程 RPC）另开 change。
