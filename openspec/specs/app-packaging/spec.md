# app-packaging Specification

## Purpose

约束打包产物（macOS `.app`）自身的元数据契约与其形态下原生对话框的可用性：
bundle 必须携带合法非空的 `CFBundleIdentifier`，且打包形态打开原生文件/目录
选择器不得终止应用 —— 该 identifier 缺失正是"打包后弹框即崩"的根因。

## Requirements

### Requirement: Packaged bundle carries a non-empty reverse-DNS bundle identifier
The packaged macOS application bundle SHALL contain a non-empty, reverse-DNS
`CFBundleIdentifier` in its `Info.plist`.

#### Scenario: Packaging emits a valid identifier
- **WHEN** the application is packaged for macOS
- **THEN** the produced `.app` `Info.plist` contains a `CFBundleIdentifier`
  that is non-empty and in reverse-DNS form (for example
  `com.balabala.balabala-agent-gui`)

### Requirement: Packaging fails loudly when the bundle identifier would be empty
Packaging SHALL NOT produce an artifact whose `CFBundleIdentifier` is empty or
absent; when the identifier cannot be resolved, the packaging step SHALL fail
with an explicit error instead of emitting a silently invalid bundle.

#### Scenario: Missing identifier configuration is caught
- **WHEN** packaging runs without a resolvable bundle identifier configuration
- **THEN** packaging fails with an explicit error naming the missing identifier
  and no `.app` artifact is emitted

#### Scenario: Pre-existing invalid artifact is detected
- **WHEN** an already-produced `.app` is checked and its `CFBundleIdentifier` is
  empty or not reverse-DNS
- **THEN** the check fails and reports the offending value

### Requirement: Native pickers work in the packaged application
In the packaged application, activating a native file or folder picker — the
Launcher's open-workspace directory picker, the solution configuration browse
entry, and the settings browse entry — SHALL present the platform dialog and
SHALL NOT terminate the application. Cancelling the dialog SHALL leave the
application state unchanged.

#### Scenario: Launcher open-workspace picker
- **WHEN** the user activates the open-workspace directory picker in the
  packaged application
- **THEN** the platform folder dialog appears and the application keeps running

#### Scenario: Solution configuration browse
- **WHEN** the user activates the browse entry of a project path row in the
  solution configuration tab of the packaged application
- **THEN** the platform folder dialog appears, the application keeps running,
  and the picked directory populates the row on confirmation

#### Scenario: Cancel leaves state unchanged
- **WHEN** the user cancels any native picker in the packaged application
- **THEN** the application keeps running and the corresponding input is
  unchanged
