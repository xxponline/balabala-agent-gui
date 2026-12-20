# Spec Delta

## ADDED Requirements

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
