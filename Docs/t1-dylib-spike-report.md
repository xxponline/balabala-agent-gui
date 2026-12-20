# T1 Spike 报告：Rust ABI 共享动态库方案（探针工作区 + go/no-go）

- 日期：2026-12-20
- 设计依据：`Docs/core-skeleton-design.md` v2 §7.2–§7.5（Q7 定案）
- 探针工作区：`spikes/t1-dylib/`
- 结论：**通过（go）** —— T1 可按 §7.3 方案 1 实施（含视图 dll 化）。
- 关键实现修正（不改变方案 1 的实质）：**不逐个把第三方依赖做成 `.dylib`**，而是让 `core` / `core-ui` 两个 dylib 折叠静态链接 gpui-kit / tokio / kameo / log / serde 等依赖，并通过 re-export 暴露；宿主与插件**只**链接这两个 dylib。这样“同一份动态库文件被共享”仍然成立，且规避了 cargo 逐个覆盖第三方 crate-type 的一连串硬问题（见 §S1 失败尝试）。

---

## 0. 环境与版本

| 项 | 值 |
|---|---|
| 工具链（基准） | `rustc 1.99.1 (58cf8f9c3 2026-10-13)` / `cargo 1.99.1 (5f94df478 2026-08-27)` |
| 升级测试工具链 | `rustc 1.100.1 (20ddd0171 2026-11-25)` / `cargo 1.100.1 (3acc79c0c 2026-11-05)` |
| 系统 | macOS 27.2.1 (26B131)，Darwin 27.2.0 arm64，token `arm64` |
| 依赖固定（`spikes/t1-dylib/Cargo.toml`，与主工程 `Cargo.lock` 同版本） | `gpui-kit = "=0.9.0"`（features `syntect`, `test-support`；传递 `gpui-pre 0.3.11` / `gpui-base 0.9.0` / `gpui-component 0.9.0`）、`kameo = "=0.22.2"`、`tokio = "=1.54.1"`（`rt-multi-thread,time,sync,macros`）、`serde = "=1.0.230"`、`serde_json = "=1.0.157"`、`log = "=0.4.35"`（`std`）、`libloading = "=0.8.9"` |
| 锁文件 | `spikes/t1-dylib/Cargo.lock`，构建使用 `--locked` |

> 说明：探针工作区自带独立 `[workspace]`，不被根 workspace `members = [".", "crates/*"]` 包含；`target/`、`bundle/` 已加入根 `.gitignore`（`/spikes/t1-dylib/target`、`/spikes/t1-dylib/bundle`）。
> 生产依赖不应默认开 `test-support`；探针为了无头测试把 `syntect, test-support` 同时开在 `probe-core-ui`（宿主与插件共用同一份 dylib，必须同一 feature 集；生产 T1 应只用 `syntect` 并通过同一 workspace 构建保证统一）。

### 0.1 探针骨架（三 crate + 一个 core-ui 拆分）

按设计 §0.1/Q2，`core` 不带 gpui，因此把 `PanelFactory`（签名含 `&mut Window` / `&mut App`）放在 `probe-core-ui`：

| crate | crate-type | 作用 |
|---|---|---|
| `probe-core` | `["dylib", "rlib"]` | `PortKey<T>` / `Erased<T>` / `Skeleton`；`ProbeVm` / `ProbeService` / `ProbeEvents` / `HostUi`；`Snapshot` / `Effect` / `IdentityReport`；`SettingsProbe` / `OutboxProbe` / `DropProbe`；全局计数/锚点；`HostApi` / `PluginApi` 与 C 入口类型；`pub use` log/tokio/kameo/serde/serde_json |
| `probe-core-ui` | `["dylib", "rlib"]` | `PanelKey` / `BuiltPanel` / `PanelFactory`（`build(&self, key, window, cx) -> BuiltPanel` + `gpui_identity()`）；`gpui_anchor_addr()` / `gpui_type_fingerprint()`；`pub use gpui_kit` / `probe_core` |
| `probe-plugin` | `["cdylib"]` | 实现 `ProbeVm`（tell/snapshot/version/take_effects/roundtrip_json/Arc 句柄/panic/…）、`ProbeService`（`PortFuture` + tokio）、`PanelFactory`（真 `Entity<ProbePanel>` 实现 base dock `Panel`）；导出 `probe_plugin_register` |
| `probe-host` | bin + lib | `dlopen` + 调 C 入口；注册宿主端口；驱动 S2–S5；S6 无头/真实窗口测试；S7 打包运行 |

> 任务原文的“最小三 crate”在实现上需要 `probe-core-ui`：`probe-core` 按设计不带 gpui，`PanelFactory` 的 `&mut Window/&mut App` 必须住在含 gpui-kit 的共享 dylib 里。多一个很小的 `probe-core-ui` 是设计 §0.1/Q2 的直接落地。

### 0.2 C 入口 ABI（最小函数表）

`probe-core` 定义，插件导出、宿主 `dlsym`：

```rust
#[repr(C)]
pub struct HostApi {
    pub abi_version: u32,
    pub skeleton: *const Skeleton, // host-owned probe_core::Skeleton（内部 Mutex）
    pub host_log: Option<unsafe extern "C" fn(ptr: *const u8, len: usize)>,
}

#[repr(C)]
pub struct PluginApi {
    pub abi_version: u32,
    pub name: *const c_char,
    pub vm_key: *const c_char,
    pub service_key: *const c_char,
    pub panel_factory_key: *const c_char,
    pub plugin_anchor: usize,
}

pub type ProbePluginRegisterFn =
    unsafe extern "C" fn(host: *const HostApi) -> *const PluginApi;
```

插件导出：

```rust
#[unsafe(no_mangle)]
pub unsafe extern "C" fn probe_plugin_register(host: *const HostApi) -> *const PluginApi
```

- `HostApi` 是极简函数表：ABI 版本 + 共享 `Skeleton` 指针 + 可选 `host_log` 回调。
- 端口读写走共享 `probe-core` dylib 里的泛型 `Skeleton::provide/get`（这正是要验证的 Rust ABI 能力，而不是把端口压成 C 字节流）。
- 插件注册时写入 `PortKey<dyn ProbeVm>` / `PortKey<dyn ProbeService>` / `PortKey<dyn PanelFactory>`，并读取宿主写入的 `PortKey<dyn ProbeEvents>` / `PortKey<dyn HostUi>` / `PortKey<SettingsProbe>` / `PortKey<OutboxProbe>`。
- 入口内不 panic：`build_ports` 返回 `Result`，失败返回 null 并调用 `host_log`；C ABI 边界永不放 unwind。

---

## S1 构建配方（最大不确定项）

### S1 最终可行配方：折叠 facade dylib

**核心事实**：cargo 对第三方依赖默认只产 `rlib`，且 `-C prefer-dynamic` 不会改变“只有 rlib 的依赖被静态编进每个工件”的事实。逐个把第三方 crate 改成 `dylib` 的路子在本次探针里**不可复现地失败**（详见下文失败尝试）。但 Rust `dylib` 的 re-export 行为提供了更简单的等价方案：

1. 只让 `probe-core` 和 `probe-core-ui` 声明 `crate-type = ["dylib", "rlib"]`；
2. `probe-core` 把 serde/serde_json/tokio/kameo/log 作为普通 rlib 依赖**静态编进自己**，并 `pub use` 它们；
3. `probe-core-ui` 把 `gpui-kit`（及其整个 gpui 依赖树）作为普通 rlib 依赖**静态编进自己**，并 `pub use gpui_kit; pub use probe_core;`；
4. `probe-plugin` / `probe-host` **只**依赖 `probe-core`、`probe-core-ui`（宿主额外有仅宿主使用的 `libloading`）；所有第三方 API 通过 `probe_core_ui::gpui_kit::…` / `probe_core::{log, tokio, serde_json, kameo}` 使用；
5. RUSTFLAGS：`-C prefer-dynamic -C rpath -C link-arg=-Wl,-rpath,@loader_path`；
6. 用 `--target <host triple>`（`aarch64-apple-darwin`），并把 `libstd-*.dylib` 复制到输出目录。

这个方案下：
- 进程内只有**一份** `libprobe_core.dylib` 和**一份** `libprobe_core_ui.dylib`；gpui/tokio/kameo/log/serde 的所有代码和全局静态都在这两份 dylib 里；
- 宿主和插件对它们的依赖只产生 `@rpath/libprobe_core(_ui).dylib` 链接项，插件 cdylib 里没有任何第三方 crate 的静态副本（`nm` 证据见下）；
- 两种工件看到同一份 `TypeId`、同一个 `OnceLock` 地址、同一个 `log` logger、同一个 gpui 全局上下文。

### 可复现命令

```bash
cd spikes/t1-dylib
./build.sh --clean       # 约 1m18s（含 4 个 probe crate 与 gpui 栈）
./verify.sh              # S1–S6 全量验证
./package.sh             # S7 bundle + install_name_tool + codesign + 启动
```

`build.sh` 实现要点：

```bash
TARGET="${PROBE_TARGET:-$(rustc -vV | awk '/^host:/{print $2}')}"
export RUSTFLAGS="${PROBE_RUSTFLAGS:--C prefer-dynamic -C rpath -C link-arg=-Wl,-rpath,@loader_path}"
cargo build --workspace --target "$TARGET" --locked
SYSROOT_LIB="$(rustc --print target-libdir --target "$TARGET")"
cp "$SYSROOT_LIB"/libstd-*.dylib "$OUT/"
cp "$SYSROOT_LIB"/libstd-*.dylib "$OUT/deps/"
```

`--target` 的作用：host 侧（build script / proc macro）与 target 侧的同名 rlib 落到不同目录；否则 `rustc` 在同一 `-L dependency` 搜索路径看到两份同名不同 metadata 的 rlib，dylib 链接时报 `cannot satisfy dependencies so '…' only shows up once`。同时 `-C link-arg=-Wl,-rpath,@loader_path` 不依赖 cargo 版本生成的 rpath（cargo 1.100 的 `-C rpath` 行为变化见 S8）。

### S1 验收证据（基准 1.99.1 干净重建）

```
$ otool -L target/aarch64-apple-darwin/debug/probe-host
  @rpath/libprobe_core_ui.dylib
  @rpath/libprobe_core.dylib
  @rpath/libstd-c8df3f17af30326b.dylib
  /System/Library/Frameworks/... (系统框架)
$ otool -L target/aarch64-apple-darwin/debug/libprobe_plugin.dylib
  @rpath/libprobe_plugin.dylib
  @rpath/libprobe_core_ui.dylib
  @rpath/libprobe_core.dylib
  @rpath/libstd-c8df3f17af30326b.dylib
$ ls target/aarch64-apple-darwin/debug/*.dylib
  libprobe_core.dylib
  libprobe_core_ui.dylib
  libprobe_plugin.dylib
  libstd-c8df3f17af30326b.dylib
```

宿主与插件的非 probe 系统 dylib 链接项完全一致（同一组 `@rpath` 名字）；输出目录没有 `libgpui_kit.dylib`/`libtokio.dylib`/`liblog.dylib` 等独立文件，因为它们折叠在 core/core-ui dylib 里。

`nm` 证据（`-gU` 定义符号 / `-u` 未定义符号，按符号名关键字计数）：

| 工件 | gpui T/U | tokio T/U | kameo T/U | log(`3log`) T/U | serde_json T/U |
|---|---|---|---|---|---|
| `probe-host` | 231 / 241 | 57 / 74 | 0 / 3 | 4 / 3 | 127 / 82 |
| `libprobe_plugin.dylib` | **0 / 126** | **0 / 8** | **0 / 2** | **0 / 4** | **0 / 62** |
| `libprobe_core.dylib` | 0 / 0 | 2400 / 0 | 747 / 0 | 58 / 0 | 1170 / 0 |
| `libprobe_core_ui.dylib` | 104091 / 0 | 0 / 0 | 0 / 0 | 44 / 14 | 3777 / 311 |

- 插件侧对所有第三方 crate 都是 **0 个定义符号**，全是未定义符号，由共享 dylib 解析 → 无静态副本。
- 宿主侧的 T 计数来自**泛型单态化**（例如 `tokio::runtime::Runtime::block_on::<Pin<Box<dyn Future…>>>` 的实例化、host 自己的 `CountingLogger` 等），不是整 crate 静态副本；关键非泛型锚点/静态符号仍是 `U`：
  - `nm -u probe-host | grep set_logger` → `__RNvCsbotkHXB2SuZ_3log10set_logger`（U）
  - `nm -gU libprobe_core.dylib | grep set_logger` → `T __RNvCsbotkHXB2SuZ_3log10set_logger` / `set_logger_racy`
  - `nm -u probe-host | grep core_anchor` → U；`nm -gU libprobe_core.dylib | grep core_anchor` → `T ...core_anchor`；`GLOBAL_COUNTER`/`ONCE_COUNTER` 在 core dylib 中为 `D/S` 定义。
- 运行时 `DYLD_PRINT_LIBRARIES=1 probe-host run` 中每个共享 dylib 只出现一次：
  ```
  .../libstd-c8df3f17af30326b.dylib
  .../libprobe_core.dylib
  .../libprobe_plugin.dylib
  .../libprobe_core_ui.dylib
  ```
- `otool -l` 检查：`probe-host` 有 `LC_RPATH @loader_path/`、`@loader_path` 和 `@executable_path/../Frameworks`（bundle 时补）；`libprobe_core.dylib` 有 `@loader_path` 与 `@loader_path/` 中的正确项（见 S7）。`libstd-c8df...` 由 `build.sh` 复制到输出目录，避免 rustc `-C rpath` 在 `--target` 下生成少一级 `../` 的 sysroot 相对路径。

### S1 失败尝试（避免后续重踩）

1. **逐个覆盖第三方 `crate-type`（vendor 整套依赖树）**：
   - 用 `cargo vendor --locked --versioned-dirs vendor`（863 个包，1.3 GiB），脚本给每个正常 lib 的 `Cargo.toml` 加 `crate-type = ["dylib", "rlib"]`，并更新 `.cargo-checksum.json`，配合 `RUSTFLAGS="-C prefer-dynamic -C rpath"`。
   - 失败 A：`no_std` crate 变 dylib 需要 panic handler/global allocator/std。首个报错 `cfg-if` / `unicode-ident`：
     `error: #[panic_handler] function required, but not found` / `unwinding panics are not supported without std`。即使排除**无条件 `#![no_std]`** 的 218 个 crate（保留 `smallvec` 等 rlib），仍有 `libc`、`stable_deref_trait`、`smallvec`、`log`（host 无 `std` feature 的副本）等 `cfg_attr` 条件实际落到 `no_std` 的 crate 失败。
   - 失败 B：host 侧（build script/proc macro）与 target 侧同名 crate 会编出不同 metadata 的 rlib（如 `libcfg_if-<hash1>.rlib` 与 `<hash2>.rlib`、`liblibc-<hash>.rlib` 两份）；dylib 链接器搜索传递依赖时报：
     `error: cannot satisfy dependencies so 'cfg_if' only shows up once` / `so 'libc' only shows up once`（note: `having upstream crates all available in one format will likely make this go away`）。即便加 `--target aarch64-apple-darwin`，cargo 仍同时传两个 `-L dependency=`（target 的 `target/<triple>/debug/deps` 与 host 的 `target/debug/deps`），同名不同 hash 的 rlib 仍冲突。
   - 失败 C：同 crate 多版本 / host-target 两份同名 dylib 的**输出文件名与 install_name 冲突**：`libtoml_datetime.dylib`、`libtoml_edit.dylib`、`libobjc2.dylib`、`libsyn.dylib`、`liblog.dylib`、`libonce_cell.dylib`、`libglobset.dylib` 等出现 `output filename collision`；`-C prefer-dynamic -C rpath` 下 install_name 都是 `@rpath/libfoo.dylib`（无 hash），多版本/多份不能共存。绕开需要逐 crate 覆盖 `-C link-arg=-Wl,-install_name,…` 或按版本改 `[lib] name`，代价高且侵入依赖。
   - 失败 D：host 图需要 `log/std` 才能在 dylib 化后编译；曾用给 `probe-core` 加空 `build.rs` + `[build-dependencies] log = { features = ["std"] }` 做 host feature 统一，说明 feature 侧也要额外 hack。
   - 结论：vendor 逐 crate dylib 化不是可复现的最小配方；折叠 facade 方案避免全部上述问题，且不修改任何第三方源码/校验和。
2. **只用 `-C prefer-dynamic` 不设置 `--target`**：host/target rlib 落在同一 deps 目录，出现同名不同 hash 候选（在逐 crate dylib 实验里触发 `cannot satisfy dependencies`）；`--target` 是稳定配方的一部分。
3. **`-C rpath` 的 sysroot 路径**：带 `--target` 时 rustc 生成的 `@loader_path/../…/.rustup/...` 相对路径多一级（实测找不到 `libstd-c8df...dylib`，dyld abort）；cargo 1.100.1 又改为生成指向每单元 out 目录的 `@loader_path/../../../probe-core-ui/<hash>/out`（同样找不到）。解决：`build.sh` 复制 `libstd-*.dylib` 到输出目录，并显式加 `-C link-arg=-Wl,-rpath,@loader_path`（两个工具链都通过）。
4. **插件代码卸载顺序**：`LoadedHost` 曾把 `libloading::Library` 字段声明在 `Skeleton` 前，函数返回时先 dlclose 插件再 drop `Skeleton`；`Skeleton` 里 `Box<dyn PortEntry>` 的 drop glue / vtable 指向插件 cdylib → 进程在 `run_all` 末尾 SIGSEGV（崩溃栈为 `drop_glue<Box<dyn PortEntry>>`）。修复：探针内 `std::mem::forget(library)`（进程生命周期不卸载）。**生产约束：必须先 drop 所有插件拥有的端口 trait object 与插件创建的 gpui Entity，再 dlclose 插件**。
5. **`#[gpui_kit::test]` 宏的路径**：宏展开使用 `gpui::…` 绝对路径；在没有直接依赖 gpui-kit/gpui（直接依赖会静态链接第二份 gpui）的测试 crate 里报 `cannot find module or crate gpui`。修复：测试 crate 根写 `use probe_core_ui::gpui_kit as gpui;` 别名即可让宏展开解析到 re-export 的 facade（不需要直接依赖）。
6. **macOS `cx.quit()` 行为**：`gpui` 的 macOS `quit` 调 `NSApplication terminate:`，进程直接结束，`application().run(...)` 之后的 Rust 代码不执行；真实窗口证据必须在 quit 前写入报告文件并 flush stdout。
7. **调试 dylib 体积**：`probe-core-ui` debug 产物 224 MB（含 gpui 全栈，链接器警告 `ld: __eh_frame section too large (max 16MB) to encode dwarf unwind offsets in compact unwind table, performance of exception handling might be affected`），非致命；发布构建/去 debuginfo 可显著减小（见建议）。

---

## S2 TypeId / downcast 双向

做法：插件注册 `PortKey<dyn ProbeVm>` / `PortKey<dyn ProbeService>` / `PortKey<dyn PanelFactory>` 到共享 `Skeleton`（`Erased<T>` 载体内部为 `Arc<T>`，绕开 `Arc<dyn Trait>` 不能转 `Arc<dyn Any>` 的问题）；宿主注册 `PortKey<dyn ProbeEvents>` / `PortKey<dyn HostUi>` / `PortKey<SettingsProbe>` / `PortKey<OutboxProbe>`，插件在 `probe_plugin_register` 内取回。错误口径：缺失 / 错 key-id / 错类型（TypeId 键控下表现为 missing，并打印 `expected_type` 与 `registered_type_name_for` 诊断；`PortError::TypeMismatch` 保留给内部不变量）。

证据（`probe-host run`）：

```
S2 get: VM=0 Service=dyn probe_core::ProbeService PanelFactory=dyn probe_core_ui::PanelFactory (downcast via PortKey/Erased ok)
S2 error(missing): missing port: key='probe.missing' expected_type='alloc::string::String' not registered
S2 error(wrong-id): key id mismatch: requested_key='probe.vm.wrong' registered_key='probe.vm' type='dyn probe_core::ProbeVm'
S2 error(wrong-type): missing port: key='probe.vm' expected_type='alloc::string::String' not registered
S2 registered_type_name_for::<dyn ProbeVm>() = Some("dyn probe_core::ProbeVm")
S2/S4 TypeId: snapshot=TypeId(0x99ac8ce0186e518cd58ce97473159997) core_anchor=0x1057671bc once=0x1052ecf80 tokio_anchor=0x105769204
S2/S4 identities: host_global=1 plugin_global=1 host_once=1 plugin_once=1 once_addr_match=true kameo=kameo::actor::actor_ref::ActorRef<probe_core::ProbeAnchorActor>
```

- 宿主与插件 `Snapshot` 的 `type_name` + `TypeId` 完全相同；`core_anchor()`（probe-core 非泛型函数地址）相同；`OnceLock` 地址相同；tokio 函数锚点相同；kameo 类型名相同。
- 为什么一致：双方链接的是同一份 `@rpath/libprobe_core.dylib` / `libprobe_core_ui.dylib`（dyld 单映射；`otool -L` 同路径；运行时 `DYLD_PRINT_LIBRARIES` 每份只加载一次），TypeId 的 crate disambiguator 来自同一份 dylib metadata；不是“同源码编两遍”。
- 若不一致的修法：确认两工件都只链接共享 dylib（不允许直接依赖 gpui-kit/tokio/log/… 等第三方 crate），且同一 cargo 构建、同一 feature 集、同一工具链；清掉 target 后全量重编；不要把同一 crate 以 rlib 静态塞进任一侧。

---

## S3 trait object vtable 双向调用 + PortFuture + serde

- 宿主 → 插件：`vm.tell("alpha")`、`snapshot()`、`version()`、`take_effects()` 全部进插件实现；`take_effects` 得到 `[Completed("cmd=alpha@v1")]`。
- 插件 → 宿主推口：`ProbeEvents::on_vm_changed/on_effects/on_message` 与 `HostUi::theme_name/notify/client_scale` 进宿主 `HostProbes`；宿主统计 `ProbeEvents calls=3 vm_changed=1 HostUi notifies=1`。
- `PortFuture`：`ProbeService::compute(n) -> PortFuture<u64>` 在插件内 `Box::pin(async { tokio::time::sleep(5ms).await; tokio::task::yield_now().await; events.on_message(…); n*2+1 })`，宿主用自己建的 tokio runtime `block_on(service.compute(20))` 得 `41`。插件 future 内部用 tokio 定时器/调度在当前线程 runtime 上下文成功 → 证明 tokio 也只有一份（若插件静态带第二份 tokio，会找不到 reactor）。
- serde JSON：宿主 `serde_json::to_string(&snapshot)` 344 字节 → 插件反序列化为 `Snapshot` 再序列化 → 宿主反序列化比较 `decoded == snap0` 成功。

证据：

```
S3 serde JSON roundtrip ok: 344 bytes -> 344 bytes
S3 host->plugin vm.tell ok: version=1 effects=[Completed("cmd=alpha@v1")] snapshot.values=["alpha"]
S3 plugin->host push traits ok: ProbeEvents calls=3 vm_changed=1 HostUi notifies=1
S3 PortFuture ok: service.compute(20)=41 (plugin future: tokio sleep+yield on host runtime)
```

无符号缺失/崩溃（除 S5 故意触发的 panic 被捕获外，进程正常退出）。

---

## S4 全局单例唯一

三条全中：

1. **log logger 唯一**：宿主 `init_logger()` 安装 `CountingLogger`；插件未安装第二套 logger（只调 `log::info!`）；宿主 logger 记录到插件注册与插件 `tell` 日志：
   ```
   S4 log ok: host logger records=2 sample=[
     "INFO:probe_plugin: plugin log: tell cmd=alpha version=1 settings_hits=1",
     "INFO:probe_plugin: probe_plugin_register: ok name=probe-plugin core_anchor=..."
   ]
   ```
   `nm`：`log::set_logger` 在 `probe-host`/`probe-plugin` 为 `U`，在 `libprobe_core.dylib` 为 `T`。
2. **`Arc::ptr_eq` 同一对象**：插件从 `Skeleton` 取下宿主注册的 `Arc<SettingsProbe>` / `Arc<OutboxProbe>` 后，`clone_settings_handle()` / `clone_outbox_handle()` 返回给宿主，宿主 `Arc::ptr_eq` 均为 `true`；计数共享（`settings hits=1 outbox len=1` 与插件 snapshot 一致）。
3. **`OnceLock` / 静态计数器同值同址**：插件注册时 `global_bump()`/`once_bump()` 各 1；宿主再 bump 后两侧读 `global=2 once=2`，`once_addr` 相同；`OnceLock` 首次初始化在同一地址。`std::any::type_name`/`TypeId` 记录在 S2；gpui `App` 的 TypeId 与 `gpui_anchor_addr` 两侧相同：
   ```
   S4 Arc::ptr_eq ok: settings hits=1 outbox len=1
   S4 OnceLock/global ok: global=2 once=2 once_addr=0x1052ecf80
   S4/S6 gpui identity ok: anchor=0x115503034 type=gpui::app::App type_id=TypeId(0x5b2dc802d066c3bb9b4520fde5f2aba7)
   ```

---

## S5 panic / allocator 跨边界

策略与验证：

- **panic 策略**：`panic = "unwind"`（根 `Cargo.toml` 的 `[profile.dev]/[profile.release]` 显式声明；rustc 默认也是 unwind）。宿主在 `probe-host` 中安装**唯一** panic hook（包装默认 hook，先 `PANIC_HOOK_CALLS.fetch_add(1)` 再调用默认 hook），插件不装 hook。
- 插件 `ProbeVm::trigger_panic()`（Rust ABI trait 方法）内 `panic!`，宿主 `std::panic::catch_unwind(AssertUnwindSafe(…))` 捕获返回 `Err`，进程继续运行；hook 计数 `0 -> 1`，证明 hook 全局唯一且跨 dylib 生效：
  ```
  thread 'main' panicked at probe-plugin/src/lib.rs:162:9: probe-plugin deliberate panic (S5)
  S5 panic ok: host catch_unwind caught plugin panic, hook calls=1 (host-installed hook)
  ```
- **C ABI 纪律**：`extern "C" fn probe_plugin_register` 内部用 `Result` 处理错误、绝不 panic（防止 unwind 越过 C ABI 导致 abort/UB）；跨边界的 panic 测试只走 Rust ABI trait 调用。
- **allocator**：探针没有 `#[global_allocator]`，host/plugin/shared dylibs 都使用系统 allocator（同一 `libSystem`/malloc 实例）；`Arc` 的分配与释放跨 dylib 由同一 allocator 完成。
- **跨边界 Arc drop**：宿主 `Arc::new(DropProbe)` → 弱引用 `Weak`；`adopt_drop_probe(Arc::clone)` 让插件持有；drop 宿主强引用后 `weak.upgrade().is_some()`；upgrade 临时强引用计数 `2`（插件 1 + 临时 1）；插件 `release_drop_probe()` 在插件侧 drop 最后一个强引用后 `weak.upgrade().is_none()`，`DROP_EVENTS` 由 0 → 1：
  ```
  S5 Arc drop ok: host alloc -> plugin holds -> plugin drop -> weak None, drop_events=1 (was 0)
  ```
  无泄漏、无 abort、无 UB。

---

## S6 gpui 面

使用真 `gpui-kit = 0.9.0`（`syntect` + `test-support`），`probe-core-ui` dylib 内含整个 gpui/gpui-base/gpui-component/gpui-pre-macos 依赖树；插件创建 `Entity<ProbePanel>`（实现 `gpui_kit::base::dock::Panel` + `Render` + `Focusable` + `EventEmitter<PanelEvent>`），通过 `PanelFactory::build(&mut Window, &mut App) -> BuiltPanel` 返回 `Arc<dyn PanelView>`；宿主用 `DockArea::new` + `DockLayout::tabs().panel_view(...)` 插入最少布局。

### 无头（`TestAppContext`）验证

```bash
cd spikes/t1-dylib
P=$(pwd)/target/aarch64-apple-darwin/debug/libprobe_plugin.dylib
RUSTFLAGS="-C prefer-dynamic -C rpath -C link-arg=-Wl,-rpath,@loader_path" \
  PROBE_PLUGIN_PATH=$P cargo test -p probe-host --test gpui_headless \
  --target aarch64-apple-darwin -- --nocapture
```

输出：

```
HEADLESS OK: texts=["PROBE_PANEL_BODY title=Probe: headless version=0 settings_hits=1"] renders=4 focused=true events=1
test result: ok. 1 passed; 0 failed
```

验证点：插件 `Render::render` 实际执行（`PANEL_RENDER_COUNT` 推进、`texts(window)` 读出插件面板文字）；插件创建的 `FocusHandle` 经宿主 `window.focus(&handle, cx)` 获得焦点 `is_focused == true`；`HostUi::notify` / `ProbeEvents::on_message` 收到 build 事件；共享 `SettingsProbe` 命中增加。

### 真实窗口验证

```bash
PROBE_UI_REPORT=$(pwd)/target/aarch64-apple-darwin/debug/ui-report.txt \
PROBE_PLUGIN_PATH=$P ./target/aarch64-apple-darwin/debug/probe-host ui
cat target/aarch64-apple-darwin/debug/ui-report.txt
```

输出：

```
REAL_WINDOW_OK plugin=probe-plugin panel_title="Probe: real-window" panel_renders=3 focus_ok=true events=4 ui_notifies=2 settings_hits=2
```

验证点：真实 macOS 窗口启动、`gpui_kit::init` 在宿主导入、插件 `PanelFactory::build` 收到真实 `&mut Window`/`&mut App` 并 `cx.new` 出 Entity、渲染帧推进（`panel_renders=3`）、面板 `FocusHandle` 获得焦点、宿主 `ProbeEvents`/`HostUi` 与共享 `SettingsProbe` 均收到跨边界调用。`cx.quit()`（`NSApplication terminate:`）会直接结束进程，因此证据由 closure 内在 quit 前写入 `PROBE_UI_REPORT` 并 flush stdout。

### gpui 全局状态与跨边界建 Entity 约束（记录）

- 全局状态只有一份的证据：`gpui_anchor_addr()`（`gpui_kit::App::quit` 非泛型函数地址）与 `App` 的 `type_name/TypeId` 在宿主与插件相同；插件直接以宿主传入的 `&mut App`/`&mut Window` 调用 `cx.new`、`window.focus` 而无需任何桥接；若 gpui 有两份拷贝，`App` 的 thread-local 当前上下文/全局 `Theme` 不共享，插件内建 Entity 会立刻 panic 或不可渲染。
- 约束/必须由宿主代做或注意的 API：
  1. **只能由宿主初始化 gpui 全局**：`gpui_kit::application()` / `gpui_kit::init(cx)` / `set_quit_mode` / `gpui_kit::assets::Assets` 都由宿主做；插件禁止自建 Application/Window 或调用 `init`。
  2. `PanelFactory::build` 必须由宿主在已有窗口的 `&mut Window + &mut App` 上下文中调用；插件只是使用这两个借用创建 `Entity<ProbePanel>`，不可缓存 `&mut Window/&mut App` 或跨线程传递。
  3. 主题/全局 `Theme` 由宿主 `init` 后设置；插件只读 `HostUi` 提供的主题名/缩放等数据，不自行设置全局。
  4. 插件测试/宏：没有直接 gpui-kit 依赖时，测试 crate 需要 `use probe_core_ui::gpui_kit as gpui;` 让 `#[gpui_kit::test]` 宏展开的 `gpui::…` 路径解析到共享 facade。
  5. 插件创建的 Entity/PanelView 生命周期跨越宿主 `DockArea`；必须保证宿主 drop 这些实体后才 dlclose 插件（否则 vtable/析构指向已卸载代码，S1 失败尝试 4 已复现）。
- **探针环境限制 vs ABI 结论**：本机有可用的 WindowServer/真实显示会话，无头与真实窗口都跑通，无“探针环境限制”需要单列。`linker warning: __eh_frame section too large` 仅与 debug 产物体积有关，不影响运行（真实窗口与无头均通过）。

---

## S7 打包 / 签名

脚本：`spikes/t1-dylib/package.sh`（可复现；已在前述最终基线跑通）。

产物布局：

```
spikes/t1-dylib/bundle/ProbeHost.app/
  Contents/
    Info.plist                 # CFBundleExecutable=probe-host, CFBundleIdentifier=com.balabala.probe-host
    MacOS/probe-host
    Frameworks/
      libprobe_core.dylib
      libprobe_core_ui.dylib
      libprobe_plugin.dylib
      libstd-c8df3f17af30326b.dylib
```

步骤与踩坑：

1. 复制 dylibs 到 `Contents/Frameworks`；复制 `libstd-*.dylib`（`-C prefer-dynamic` 让 std 也动态；不能假设系统有同 hash libstd）。
2. rpath：`-C rpath` 给 exe/plugin/core-ui 生成了 `@loader_path/`，但：
   - exe 在 `Contents/MacOS`，需要 `install_name_tool -add_rpath "@executable_path/../Frameworks" probe-host`；
   - `libprobe_core.dylib` 只依赖 libstd，`-C rpath` 下只有错误的 sysroot 相对 rpath，没有 `@loader_path/`；bundle 首次运行靠 exe 已加载 libstd 巧合成功，已改为对每个 `Contents/Frameworks/*.dylib` 补 `install_name_tool -add_rpath "@loader_path/"`（幂等检查后再加）。
3. 签名：先签所有 Frameworks dylib，再签 exe，再签 `.app`，均为 ad-hoc：
   `codesign --force --sign - --timestamp=none <file>`；
   `codesign --verify --verbose=2` 对 exe 与每个 dylib 均 `valid on disk` / `satisfies its Designated Requirement`。
4. 从 bundle 启动（不设 `PROBE_PLUGIN_PATH`，`probe-host` 通过 `current_exe` 找 `../Frameworks/libprobe_plugin.dylib`）：
   - `ProbeHost.app/Contents/MacOS/probe-host run` → 输出 `plugin loaded: name=probe-plugin ...` 并通过全部 `S2-S5`（`ALL S2-S5 CHECKS PASSED`）；
   - `ProbeHost.app/Contents/MacOS/probe-host ui` → 报告 `REAL_WINDOW_OK plugin=probe-plugin panel_title="Probe: real-window" panel_renders=3 focus_ok=true events=4 ui_notifies=2 settings_hits=2`。
5. 体积注意：debug 下 `libprobe_core_ui.dylib` 约 224 MB（含 gpui 全栈 debuginfo）；bundle 总体约 230 MB。生产应发布构建并按需 strip/debuginfo 分离。

---

## S8 工具链回归面

### 依赖固定方式

- `spikes/t1-dylib/Cargo.toml` 对直接依赖全部 `=` 精确版本（见 §0），与主工程 `Cargo.lock` 当前版本对齐；`Cargo.lock` 提交并随 `cargo build --locked` 使用。
- gpui-kit 上游本身对 gpui-pre 用 `=0.3.11`；kameo/tokio 等按主工程同源同版本。
- 建议 T1 实施时额外：
  - 主工程增加 `rust-toolchain.toml` 固定 `1.99.1`（或 CI 明确 toolchain）；
  - 所有 workspace 成员依赖统一走 `[workspace.dependencies]` 精确版本/rev；
  - release/packaging 与 dev 同工具链构建，共享 dylib 与宿主/插件必须同一次构建产物。

### 升级尝试（rustc 1.99.1 → 1.100.1）

在独立 `CARGO_TARGET_DIR=target-1.100.1` 下：

```bash
CARGO_TARGET_DIR=$PWD/target-1.100.1 RUSTUP_TOOLCHAIN=1.100.1 ./build.sh --clean   # 1m24s，成功
CARGO_TARGET_DIR=$PWD/target-1.100.1 RUSTUP_TOOLCHAIN=1.100.1 ./verify.sh           # 全过
# 输出：ALL S2-S5 CHECKS PASSED / HEADLESS OK / REAL_WINDOW_OK / all checks passed
```

升级影响清单：

| 影响面 | 1.99.1 → 1.100.1 实测 |
|---|---|
| `libstd` 动态库文件名 | 变化：`libstd-c8df3f17af30326b.dylib` → `libstd-3bb7ccccee13ac74.dylib`（必须随构建重新复制/打包，不能复用旧 std） |
| `TypeId` 数值 | 变化：`Snapshot` / `gpui::App` 的 TypeId 在 1.100.1 下与 1.99.1 不同（例如 `App` 0x5b2dc8… → 0xf4f0b7…）；但同一次构建内宿主/插件/共享 dylib 仍完全一致（S2/S4/S6 全过） |
| cargo `-C rpath` 行为 | 1.100.1 不再给 dylib 生成 `@loader_path`，改为给每个依赖 out 目录生成相对 rpath（实测 dyld 找不到 `libprobe_core_ui.dylib`）。已在 `build.sh` 用显式 `-C link-arg=-Wl,-rpath,@loader_path` 消除版本差异；补上后 1.100.1 全过 |
| 混用工具链产物 | **失败（必须整体重建）**：用 1.99.1 的 `probe-host` + 1.100.1 的 `libprobe_core_ui.dylib`/`libprobe_core.dylib`/`libprobe_plugin.dylib` 启动（两个 libstd 都在目录）→ dyld 直接 abort：`Symbol not found: __RINvNt…drop_glue…svgtypes`，`Referenced from probe-host`，`Expected in libprobe_core_ui.dylib`（rustc 版本变化使符号 metadata hash 不兼容） |
| 恢复方式 | 回退 toolchain 到 1.99.1 + 回退 `Cargo.lock`（如有依赖变动）+ `rm -rf target*`/`cargo clean` 后 `./build.sh --clean && ./verify.sh`；若升级，整批 host + plugin + core/core-ui dylib + 打包 Frameworks 一起重建，禁止只替换单个 dylib |

结论：升级是“**可知可控但必须整批重建**”；建议 pin toolchain 并在 CI 把 `./build.sh --clean && ./verify.sh` 作为工具链升级门禁。依赖版本升级同理会改变 TypeId/符号/ABI，需同样整批重建与回归。

---

## 判定与 go/no-go

按 `Docs/core-skeleton-design.md` §7.4 门槛：

| 门槛 | 结果 |
|---|---|
| S1 可复现 | ✅ `./build.sh --clean`（1.99.1 约 1m18s）成功；`otool -L` 证明 host/plugin 同指向 `@rpath/libprobe_core.dylib` + `libprobe_core_ui.dylib` + `libstd-…`；`nm`/`DYLD_PRINT_LIBRARIES` 证明无第三方静态副本、单映射 |
| S2–S5 全过 | ✅ TypeId/downcast 双向、vtable 双向、PortFuture+serde、logger/Arc/OnceLock、panic catch_unwind/Arc 跨边界 drop 全部通过（`ALL S2-S5 CHECKS PASSED`） |
| S6 通过 | ✅ 无头 `HEADLESS OK`（渲染/焦点/事件）+ 真实窗口 `REAL_WINDOW_OK`（渲染/焦点/事件/共享设置探针） |
| S7 打包/签名 | ✅ bundle + `@loader_path`/`@executable_path` + ad-hoc codesign 校验 + 启动注册成功（run 与 ui 均过） |
| S8 工具链回归 | ✅ 1.100.1 整批重建全过；混用失败与恢复方式已记录 |

### 判定：**通过（go）——T1 按 §7.3 方案 1 实施（含视图 dll 化）**

不需要降级，也不属于“部分过”。§7.3 方案 1 的“Rust ABI 共享动态库”目标成立；但实施形态采用本报告验证的**聚合 facade dylib**细化：

1. **dylib 产物只有两件**：`core`（无 gpui）与 `core-ui`（含 gpui-kit），均 `crate-type = ["dylib", "rlib"]`，均为 `@rpath` install name；宿主与插件只链接它们（+ `libstd-*.dylib`）。
2. **第三方依赖全部折叠进 core/core-ui dylib**（不逐个 dylib 化、不 vendor patch）：`gpui-kit`/gpui 栈进 `core-ui`；`tokio`/`kameo`/`log`/`serde`/`serde_json` 进 `core`。子系统/插件 crate 的 Cargo.toml **不得**直接依赖这些第三方 crate，必须通过 `core`/`core-ui` 的 `pub use` re-export 使用（CI 可加 cargo tree/依赖白名单守门）。这是防止“同源编两遍”的关键纪律。
3. **注册式装配与端口契约不变**：`PortKey<T>` + `Erased<T>`（`Arc<T>` 载体）+ `Skeleton`；`ProbeVm`/`ProbeService`/`ProbeEvents`/`HostUi` + serde owned 数据 + `Effect`；`PanelFactory` 半擦除接口；插件导出 `extern "C" fn probe_plugin_register(*const HostApi) -> *const PluginApi`。
4. **生命周期纪律**：宿主保存插件 `Library` 直到所有插件拥有的端口对象与 gpui Entity 销毁（探针泄漏只是为了观测；生产必须显式顺序/引用计数或进程级常驻）。
5. **运行时/panic 策略**：`prefer-dynamic` 使 std 也动态（必须随包分发 libstd dylib）；`panic = "unwind"`；panic hook 由宿主唯一安装；跨 `extern "C"` 边界绝不 unwind（入口返回空指针/错误）。
6. **gpui 纪律**：只由宿主 `application()`/`init(cx)` 初始化 gpui 全局；插件只消费宿主传入的 `&mut Window`/`&mut App`；主题/全局状态由宿主统一设置；插件测试宏用 `use core_ui::gpui_kit as gpui;` 别名。
7. **构建/发布纪律**：`RUSTFLAGS="-C prefer-dynamic -C rpath -C link-arg=-Wl,-rpath,@loader_path"`，固定 `--target <host-triple>`，`build.sh` 复制 libstd；macOS bundle 的 `Contents/Frameworks` + `install_name_tool` 补 rpath + `codesign`（见 `package.sh`）；pin toolchain/Cargo.lock，工具链升级必须整批重建 host+plugin+两 dylib+打包产物并跑回归门禁。

### 需主工程 T1 实施前决定/注意的点

- 公开给子系统的 re-export 面尽量窄（例如 `core::reexport::{tokio, log, serde, serde_json, kameo}` 与 `core_ui::gpui_kit`），避免子系统把任意第三方 crate 直接拉进依赖图；若要新增跨边界第三方类型，优先加进 core/core-ui re-export，而不是新建第三个 dylib（多 dylib 会重新引入顺序/升级/rpath 复杂度）。
- `probe-core-ui` 目前把整个 gpui-kit 栈编入一个 debug 224MB dylib；生产应评估 release/strip/debuginfo 分离、符号导出裁剪（`-C link-dead-code` 等）与启动加载时间。
- 真实窗口依赖本机 WindowServer；CI 无头环境用 `TestAppContext` 测试即可，真实窗口作为本地/打包门禁；探针显示两者在本机均通过。
- 若未来要求真正独立于主工程编译/升级插件（T1 的“独立编译”目标已经满足本探针；但注意工具链升级/依赖变更仍需重建共享 core/core-ui dylib，插件单独换版本只在共享 dylib ABI 兼容时成立）。

---

## 附：交付文件清单

- `spikes/t1-dylib/`：`Cargo.toml`、`Cargo.lock`、`build.sh`、`verify.sh`、`package.sh`
  - `probe-core/`（`dylib+rlib`，含 `PortKey`/`Erased`/`Skeleton`/端口/全局探针/ABI 类型）
  - `probe-core-ui/`（`dylib+rlib`，`PanelFactory`/gpui 身份探针）
  - `probe-plugin/`（`cdylib`，C 入口 `probe_plugin_register`）
  - `probe-host/`（bin+lib，`tests/e2e.rs`、`tests/gpui_headless.rs`）
- `Docs/t1-dylib-spike-report.md`（本文件）
- `Docs/core-skeleton-design.md` §7.4/§7.5：已回写“spike 结论（2026-12-20）：通过”及实施细化/承诺强度更新
