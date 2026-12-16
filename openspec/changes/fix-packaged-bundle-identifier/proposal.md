# Proposal

## Why

`cargo bundle -r` 打出的 `.app` 里 `CFBundleIdentifier` 是**空字符串**（`Cargo.toml` 从未配置
`[package.metadata.bundle] identifier`，cargo-bundle 0.12.0 对主 target 的兜底就是返回 `""`）。
打包形态下任何原生弹框（Launcher 的 open workspace 目录选择器、solution config 的 browse）
一弹出，`+[NSOpenPanel openPanel]` 返回 NULL → objc2 `none_fail` 在主线程 panic → 进程 abort，
**release 无控制台故无任何提示，应用直接消失**；dev 裸二进制没有 Info.plist，走的是另一条
"无 bundle" 路径，因此始终复现不了。三份 macOS 崩溃报告（`~/Library/Logs/DiagnosticReports`）
栈逐帧一致，实锤在同一处。

## What Changes

- `Cargo.toml` 增加 `[package.metadata.bundle] identifier`（反向域名，非空），使 cargo-bundle
  写出合法的 `CFBundleIdentifier`。
- 打包产物增加一项自检：`.app` 的 `Info.plist` 中 `CFBundleIdentifier` 非空且为合法反向域名，
  不满足则打包/验收即失败（防回归：cargo-bundle 的空串兜底是**静默**的，缺了配置不会报错）。
- 真机验收覆盖打包形态的原生弹框：Launcher 目录选择器、solution config browse 至少各一次。
- 不改任何运行时代码路径（rfd / objc2 / gpui 侧零改动）。

## Capabilities

### New Capabilities

- `app-packaging`: 打包产物（macOS `.app`）的元数据契约与打包形态下的原生对话框可用性 ——
  bundle 必须携带合法非空 `CFBundleIdentifier`；打包形态打开原生文件/目录选择器不得终止应用。

### Modified Capabilities

（无 —— dev 形态行为不变；`launcher` / `test-hermeticity` 等既有 spec 的要求文本不因本 change 改变。）

## Impact

- `Cargo.toml`：`[package.metadata.bundle]` 新增一节（唯一代码/配置改动点）。
- 打包流程：`cargo bundle -r` 产物的 `Info.plist` 内容变化（identifier 由空变非空）；对本机
  adhoc 签名无影响（`Info.plist=not bound`，plist 未封进签名）。
- 行为增量：打包形态的 Launcher 目录选择器、solution config browse、settings browse 由
  "弹出即崩" 变为可用；dev 形态零变化。
- 无 API / 协议 / 数据迁移面；回滚 = revert 该配置行。
- 另册挂账（不在本 change 内）：打包形态 panic 完全不可见（release 无控制台 + `console` 仅
  debug 开），已记入 `Docs/pending-decisions.md`。
