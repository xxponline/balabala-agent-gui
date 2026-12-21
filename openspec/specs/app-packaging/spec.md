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

### Requirement: Packaged bundle ships shared core dylibs, plugin dylibs and std dylibs

The packaged macOS application bundle SHALL carry the shared `core` and
`core-ui` dynamic libraries, every plugin dynamic library, and the matching
`libstd` dynamic libraries inside `Contents/Frameworks`, and the host
executable SHALL resolve them through bundle-relative runtime paths
(`@executable_path/../Frameworks` / `@loader_path`) after codesigning.

#### Scenario: Bundle contains the shared and plugin dylibs

- **WHEN** packaging produces the `.app` bundle
- **THEN** `Contents/Frameworks` holds the `core` and `core-ui` dylibs, each
  plugin cdylib, and the `libstd` dylibs matching the pinned toolchain, and
  every artifact carries a valid code signature

#### Scenario: Host resolves shared dylibs from the bundle

- **WHEN** the packaged application starts from its bundle location
- **THEN** the host loads the shared dylibs from `Contents/Frameworks` via
  bundle-relative rpaths and reaches the main window with plugins registered

#### Scenario: Missing shared artifact fails packaging

- **WHEN** a required shared dylib, plugin dylib, or std dylib is absent from
  the packaging inputs
- **THEN** packaging fails with an explicit error naming the missing artifact
  and emits no `.app` bundle

### Requirement: Plugins share one core and core-ui instance

The host and every plugin SHALL link the same `core` and `core-ui` dynamic
libraries and SHALL NOT statically embed a second copy of them or of the
folded third-party crates (gpui-kit / tokio / kameo / log / serde). Provider
registration and cross-boundary calls SHALL therefore observe one TypeId
identity, one logger and one shared global state across the host and all
plugins.

#### Scenario: No static duplicate of shared libraries in a plugin

- **WHEN** a built plugin cdylib is inspected with `otool -L` / `nm`
- **THEN** it references `@rpath` entries for the shared `core`/`core-ui`
  dylibs and contains no statically linked copy of them or of the folded
  third-party crates

#### Scenario: Host and plugin share one registry and one logger

- **WHEN** a plugin registers a port and writes a log record at runtime
- **THEN** the host resolves the registered port by `PortKey<T>` downcast, the
  record reaches the host's single logger sink, and shared handles compare
  equal across the boundary

#### Scenario: Direct third-party dependency is rejected

- **WHEN** a plugin crate or the host directly depends on gpui-kit, kameo,
  tokio, log, serde or serde_json instead of using the `core`/`core-ui`
  re-exports
- **THEN** the dependency gate fails before packaging

### Requirement: Toolchain upgrade rebuilds the whole batch

The host executable, the shared `core`/`core-ui` dylibs and every plugin
SHALL be built together with one pinned toolchain and one lockfile; mixing
artifacts built by different toolchains SHALL NOT be supported and SHALL be
rejected or fail loudly rather than load silently.

#### Scenario: Upgrading the toolchain rebuilds every artifact

- **WHEN** the pinned rustc/cargo version changes
- **THEN** all shared dylibs, plugins and the host are rebuilt in one batch
  and the verification suite passes before packaging

#### Scenario: Mixed-toolchain artifacts are rejected

- **WHEN** a plugin or shared dylib built with a different toolchain than the
  host is presented for loading or packaging
- **THEN** packaging or loading fails with an explicit diagnostic naming the
  version mismatch, and the application does not continue with mixed
  artifacts
