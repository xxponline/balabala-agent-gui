# Design

## Context

崩溃链（三份 macOS `.ips` 逐帧一致，`asi = "abort() called"`，触发线程恒为
`com.apple.main-thread`）：

```
Cargo.toml 无 [package.metadata.bundle] identifier
  -> cargo-bundle 0.12.0 settings.rs:560  BuildArtifact::Main 兜底返回 ""
  -> Info.plist: CFBundleIdentifier = ""        (非法: 空串)
  -> 打包形态 +[NSOpenPanel openPanel] 返回 NULL
  -> objc2 0.6.5 retain_semantics::none_fail panic (主线程)
  -> rust_panic -> abort -> SIGABRT; release 无控制台 -> "无任何提示地退出"
```

dev 是裸二进制、根本没有 Info.plist（`bundleIdentifier` = nil），走 AppKit 的
"无 bundle" 路径，所以同一个 rfd 调用在 dev 恒正常 —— 这是"打包才复现"的全部
由来。`git log -S "metadata.bundle" -- Cargo.toml` 零命中：identifier **从未**
配置过，即缺陷自首次打包起就在；12-15 `fix-agent-spawn-path` 真机验收没点过
picker，故未暴露。

约束：本 change 不改运行时代码（rfd/objc2/gpui 一律不动）；仓库只有
`.github/workflows/lint.yml`，没有测试 workflow（见 `Docs/pending-decisions.md`
"CI 三平台测试矩阵"挂账），防回归只能落在本机脚本/验收上。

## Goals / Non-Goals

**Goals:**
- 打包产物携带合法非空 `CFBundleIdentifier`，打包形态的原生弹框恢复可用。
- 给"空 identifier 静默产出"上闸：坏产物要么打不出来、要么被检查挡下。
- 修法可回滚、可真机验收（Finder 启动 + 两处 picker 各点一次）。

**Non-Goals:**
- 不修"打包形态 panic 不可见"（另册挂账 `Docs/pending-decisions.md`）。
- 不修 adhoc 签名未封 Info.plist 的分发面（`spctl` 报 `code has no resources …`）；
  本地无 quarantine，不影响本 change 验收。
- 不改 rfd/objc2 的 nil 容忍度，不做跨平台（Windows 打包）面。

## Decisions

### D1 · 修在打包配置，不修在运行时

选 `Cargo.toml` 加 `[package.metadata.bundle] identifier`（一行配置），备选：

- **A. 运行时兜底**（rfd/objc2 侧把 NULL 当"取消"）：治标 —— identifier 仍非法，
  TCC/通知/URL scheme 等一切依赖 bundle id 的系统面照坏，且要 fork 上游或加补丁。
- **B. 打包后脚本改 plist**：能修，但 cargo-bundle 每次重打包都会覆盖回去，
  靠"记得再跑一次"维护，属静默复发。
- **C. 换打包器**（cargo-packager 等）：解决面远大于本缺陷，引入新工具链成本。

### D2 · identifier 取值 `com.balabala.balabala-agent-gui`

与 `crates/logging` 的 `ProjectDirs::from("com.balabala", …)` 同一 org 前缀，
两处身份同源。备选：cargo-bundle 对 Bin target 的默认 `{name}.{package}` 含连字符、
不符合反向域名惯例；自造域名为后续 TCC 授权/通知权限留下"换 id 即重新授权"的坑，
**现在是发布前、改 id 零成本的唯一窗口**，故一次性定死。

### D3 · 防回归闸放在本机脚本，不放 CI

选：新增/扩展打包自检（`plutil -extract CFBundleIdentifier raw` 断言非空 + 反向
域名正则），作为打包流程的收尾步骤并被 `tasks` 的验收引用。备选：

- **CI 测试**：仓里没有测试 workflow（另有挂账），为一行 plist 断言新开矩阵不划算。
- **Rust 单测**：断言对象是打包产物而非库行为，单测够不着（且测试构建不打包）。

### D4 · 验证顺序：先证假设，再改配置

崩溃栈只实锤了"`openPanel` 返回 NULL"，"空 identifier 是触发器"是推断。故验收
第一步是**不重新编译**的证伪实验：拷贝 `.app` → `plutil -replace CFBundleIdentifier
-string com.balabala.balabala-agent-gui` → Finder 打开点 browse。弹框正常 = 假设
成立，随后再走正式配置修复；若仍崩，则触发器在 plist 其它键（`LSRequiresCarbon`
等）或 bundle 形态本身，回到 design 重开（此时 D1/D2 不变，只是修复点位移）。

## Risks / Trade-offs

- **[触发器假设未证]** → D4 先做拷贝实验，红绿都给出下一层排查方向，最坏情况
  不浪费一次完整重打包。
- **[identifier 事后变更 = TCC/通知重新授权]** → D2 一次定死；当前无已发布的
  授权态，风险窗口为零。
- **[自检脚本没人跑]** → tasks 里与 `cargo bundle -r` 收尾绑定 + 真机验收两处
  picker 各一次（本 change 的验收口径本身就会暴露回归）。
- **[Info.plist 未封进 adhoc 签名]** → 本机改 plist 不破坏签名（`Info.plist=not
  bound`），D4 实验可直接改拷贝；对外分发的重签另册。

## Migration Plan

1. D4 拷贝实验确认触发器（不改仓内任何文件）。
2. `Cargo.toml` 加 `[package.metadata.bundle]`，`cargo bundle -r` 重打。
3. `plutil -p` 核对 identifier 非空 → 真机 Finder 启动回归两处 picker。
4. 回滚 = revert 该配置行并重打包（无数据/协议面）。

## Open Questions

无 —— 触发器实验（D4）若证伪，修复点位移但 specs/任务结构不变，不阻塞规划。
