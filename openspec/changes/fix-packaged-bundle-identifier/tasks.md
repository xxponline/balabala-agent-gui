# Tasks

## 1. 证伪触发器（design D4：先证假设，再改配置）

- [x] 1.1 拷贝 `target/release/bundle/osx/balabala-agent-gui.app` 到 `/tmp`，用
      `plutil -replace CFBundleIdentifier -string com.balabala.balabala-agent-gui`
      改**拷贝**的 Info.plist —— 验证：`plutil -p <copy>/Contents/Info.plist`
      显示 `CFBundleIdentifier => "com.balabala.balabala-agent-gui"`（非空），
      且仓内文件零改动
- [x] 1.2 Finder 打开该拷贝，分别点 Launcher 的 open-workspace 目录选择器与
      solution config 的 browse —— 验证：两处弹框出现且进程持续存活
      （对照：未改的 `target/release/bundle/osx` 原产物必崩，见
      `~/Library/Logs/DiagnosticReports/balabala-agent-gui-*.ips`）。
      若仍崩 → 触发器不在 identifier，回到 design D4 分支重开
- [x] 1.3 （旁证，可选）终端直接跑原产物
      `target/release/bundle/osx/balabala-agent-gui.app/Contents/MacOS/balabala-agent-gui`
      点 browse —— 验证：stderr 打出 panic 原文
      `unexpected NULL returned from +[NSOpenPanel openPanel]`，与 `.ips` 栈顶
      `objc2 … retain_semantics::none_fail` 吻合

> 证据（1.1–1.3）：原产物 `CFBundleIdentifier => ""`；`/tmp/bbg-falsify.app`
> 改后为 `com.balabala.balabala-agent-gui`，`git status --porcelain` 空；1.2 操作者
> 真机反馈“两处弹框都出现且应用存活”；1.3 stderr 抓到
> `unexpected NULL returned from +[NSOpenPanel openPanel]` → abort。

## 2. 打包配置修复（design D1/D2）

- [x] 2.1 `Cargo.toml` 增加
      `[package.metadata.bundle] identifier = "com.balabala.balabala-agent-gui"`
      （org 与 `crates/logging` 的 `ProjectDirs::from("com.balabala", …)` 同源）
      —— 验证：`cargo bundle -r` 成功，`plutil -p target/release/bundle/osx/balabala-agent-gui.app/Contents/Info.plist`
      中 `CFBundleIdentifier` 非空且为该值
- [x] 2.2 重打后核对 dmg 产物同步更新 —— 验证：
      `plutil -p target/release/bundle/dmg/balabala-agent-gui.app/Contents/Info.plist`
      identifier 同样非空

> 证据（2.1–2.2）：`cargo bundle -r` 成功（不再报 `No [package.metadata.bundle]
> section`）；`plutil -extract CFBundleIdentifier raw` 对 osx 与 dmg 两处产物
> 均回 `com.balabala.balabala-agent-gui`。

## 3. 防回归自检（design D3：闸放本机脚本）

- [x] 3.1 在 `scripts/` 增加打包自检（对 `.app` 的 Info.plist 断言
      `CFBundleIdentifier` 非空 + 反向域名正则）—— 验证：对 1.1 之前口径的空
      identifier 产物跑该脚本**失败**并打印 offending 值，对 2.1 产物跑**通过**
      （spec: Packaging fails loudly … / Pre-existing invalid artifact is detected）
      —— 证据：`scripts/check-bundle-identifier.sh` 对空串产物与删键产物均
      exit 1 并打印 offending value，对修复产物 exit 0
- [x] 3.2 把自检接进打包收尾入口并在 README 的打包段写明用法 —— 验证：按
      README 步骤执行一次，能看到自检步骤被执行并通过
      —— 证据：`scripts/package.sh`（`cargo bundle -r` → 自检）跑通 exit 0；
      README 新增“打包 / Packaging”段写明两者用法

## 4. 真机验收（spec 场景逐条，Finder 启动、不经终端）

- [x] 4.1 Launcher open-workspace 目录选择器：弹框出现、进程不退出、选目录后
      工作区正常打开 —— 对应 spec `Native pickers work …` 的
      `Launcher open-workspace picker` 场景
- [x] 4.2 solution config 的 path 行 browse：弹框出现、进程不退出、确认后路径
      回填该行 —— 对应 `Solution configuration browse` 场景
- [x] 4.3 settings browse（`pick_file`）与任一 picker 的**取消**路径：应用存活、
      对应输入零变化 —— 对应 `Cancel leaves state unchanged` 场景

> 证据（4.1–4.3）：Finder 双击启动修复后的产物（不经终端），操作者逐条反馈
> 三处均“通过”：Launcher open-workspace 弹框且选目录后工作区打开、solution
> config path 行 browse 弹框且确认后回填、settings Browse 存活 + 取消路径
> 输入零变化。

## Workflow follow-up

- 归档本 change（`openspec archive fix-packaged-bundle-identifier`）前确认
  1–4 全绿；归档时 `specs/app-packaging/spec.md` 落成主规格 `openspec/specs/app-packaging/`。
- 另册挂账（已记 `Docs/pending-decisions.md`，不在本 change 内）：打包形态
  panic 不可见 —— panic hook 落 JSONL。
