# Spec Delta

## MODIFIED Requirements

### Requirement: Dependency logs from the host image are collected

Log records emitted by host-side dependencies — including tracing-based
libraries such as the UI framework and the actor runtime — SHALL be routed
into the same pipeline, records, and the single filtering authority as
first-party records. The authority's default spec MAY refine a
dependency's default level (the shipped default narrows `kameo` to warn+);
records at or above that target's active filter SHALL still appear.

#### Scenario: Framework tracing event becomes a record

- **WHEN** the UI framework emits a tracing event at or above the active
  level filter
- **THEN** a record for it appears in the log output with the framework's
  crate as its tag

## REMOVED Requirements

### Requirement: Plugin logs reach the host pipeline

**Reason**: 插件面整体退役（change `retire-router-vml`，用户裁定 Q2：
插件今后不直挂总线，将来需要时走单独的"插件对外节点"）——插件 dylib
装载链（service-plugin Forwarder + 宿主 `host_log_sink`）随
service-manager/loader 整册删除，`plugin:<id>` 来源结构性不存在。

**Migration**: 无插件即无插件日志面；宿主记录管线、`src` 字段与格式/
过滤语义不变（见下方 ADDED 同族要求）。未来"插件对外节点"若复活日志面，
另票恢复本要求。

#### Scenario: Plugin's own record appears in the shared log

- **WHEN** a running plugin emits an info-level record
- **THEN** it appears in the same log file as host records, tagged with the
  plugin's source

#### Scenario: Dependency events inside a plugin are captured

- **WHEN** a tracing-based dependency inside the plugin emits an event
  within the level filter
- **THEN** it appears in the log output rather than being discarded

### Requirement: Every record is a structured JSON object

**Reason**: `src` 的 `plugin:<id>` 来源与"插件转发记录同形"条款随插件面
退役；字段契约主体不变，由 ADDED 异名承接（同名 REMOVED+ADDED 为
schema 禁式 —— 改名是场景删减的唯一合法通道）。

**Migration**: 见 ADDED `Records are structured JSON objects`（非插件
场景逐字保全）。

#### Scenario: Record on disk carries the required fields

- **WHEN** a record is emitted and the log file is read
- **THEN** the line parses as one JSON object containing ts, level, tag,
  target, src, and msg

#### Scenario: Plugin record has the same shape

- **WHEN** a plugin emits a record that reaches the log file
- **THEN** its fields are those of a host record, with src set to
  `plugin:<id>`

### Requirement: DisplayTag identifies the emitting crate

**Reason**: "共享依赖在插件内与宿主内以 `src` 消歧"条款与场景随插件面
退役；`tag` 判据本身不变。

**Migration**: 见 ADDED `Tag identifies the emitting crate`（tag 场景
逐字保全）。

#### Scenario: Tag names the emitting crate

- **WHEN** the agent-service crate emits a record
- **THEN** the record's tag is `agent-service` while its target remains the
  full module path

#### Scenario: Shared dependency disambiguated by source

- **WHEN** kameo emits records both in the host and inside a plugin
- **THEN** their tags are both `kameo`, but src differs (`host` versus
  `plugin:<id>`)

### Requirement: Level filtering has defined defaults and a single authority

**Reason**: "插件镜像透传不过滤 / 运行时调级同施于插件记录"条款与对应
场景随插件面退役；宿主单点权威与默认档不变。

**Migration**: 见 ADDED `Level filtering defaults and authority`（三个
宿主场景逐字保全）。

#### Scenario: Debug build emits debug records by default

- **WHEN** a debug build emits a debug-level record with no environment
  override set
- **THEN** the record appears in the log output

#### Scenario: Release build caps at info by default

- **WHEN** a release build emits a debug-level record
- **THEN** the record does not appear in the log output

#### Scenario: Environment override raises the level

- **WHEN** the application runs with `RUST_LOG=debug` in a release build
- **THEN** debug-level records appear in the log output

#### Scenario: Runtime filter change affects plugin records

- **WHEN** the filter is lowered at runtime and a plugin then emits a
  debug-level record
- **THEN** the plugin record appears in the log output

### Requirement: Log viewer shows current-session records live

**Reason**: "按插件 `src` 过滤"场景随插件面退役；查看器实时显示、级别/
标签过滤与有界保留不变。

**Migration**: 见 ADDED `Log viewer shows session records live`（其余
场景逐字保全）。

#### Scenario: Open viewer receives new records live

- **WHEN** the log viewer tab is open and any component emits a record
- **THEN** the new record appears in the viewer without user action

#### Scenario: Level filter narrows the display

- **WHEN** the user sets the viewer's level filter to warn and above
- **THEN** only warn and error records remain listed, and lower-level
  records stop appearing

#### Scenario: Source filter isolates plugin records

- **WHEN** the user filters by a plugin's source
- **THEN** only records with that `src` value are listed

#### Scenario: Viewer exists in release builds

- **WHEN** the user opens the log viewer in a release build
- **THEN** the viewer opens and shows records emitted since startup

### Requirement: Logger bootstrap failures report through stderr

**Reason**: "共享出口同时可达宿主与插件镜像"条款与"插件镜像已占
log slot"场景随插件面退役；出口单点、stderr 单行与豁免唯一性不变
（出口本体已随 D1 迁 `logging::bootstrap_warn`）。

**Migration**: 见 ADDED `Logger bootstrap failures use the shared stderr
outlet`（宿主场景与豁免唯一性场景逐字保全）。

#### Scenario: Log file is unavailable

- **WHEN** the log directory cannot be created or the log file cannot be
  opened, and the application continues without file output
- **THEN** a single stderr line names the degraded state and the application
  keeps running

#### Scenario: Plugin image already owns the log slot

- **WHEN** a plugin image's attempt to install its forwarding logger fails
  because that image already has a logger
- **THEN** a single stderr line states that the forwarder did not take over,
  and the plugin's records continue to go to its own logger

#### Scenario: The exception is granted once

- **WHEN** a call site outside the shared outlet needs a startup diagnostic
- **THEN** it uses the leveled logging API, and only the shared outlet
  carries the raw-stderr exemption

## ADDED Requirements

### Requirement: Records are structured JSON objects

Each log record written to disk SHALL be exactly one line containing a JSON
object with at least: `ts` (timestamp), `level`, `tag` (emitting crate),
`target` (full module path), `src` (origin marker; with the plugin face
retired it is always `host`), and `msg`. `file` and `line` SHALL be
present when the record carries them.

#### Scenario: Record on disk carries the required fields

- **WHEN** a record is emitted and the log file is read
- **THEN** the line parses as one JSON object containing ts, level, tag,
  target, src, and msg

#### Scenario: src carries the host origin

- **WHEN** any record is read from the log file
- **THEN** its `src` field is `host` (the `plugin:<id>` origin retired
  with the plugin face, change `retire-router-vml`)

### Requirement: Tag identifies the emitting crate

Each record's `tag` SHALL identify the crate that emitted it, derived from
the record's module path at a single point so the mapping can be refined
without touching call sites.

#### Scenario: Tag names the emitting crate

- **WHEN** the agent-service crate emits a record
- **THEN** the record's tag is `agent-service` while its target remains the
  full module path

### Requirement: Level filtering defaults and authority

The default filter SHALL be debug-level records and above in debug builds
and info-level and above in release builds, overridable per run by the
`RUST_LOG` environment variable. Filtering SHALL be decided at one
authoritative point in the host. The authority's default spec MAY carry
per-target refinements of the default level. Release builds SHALL NOT
emit records below info.

#### Scenario: Debug build emits debug records by default

- **WHEN** a debug build emits a debug-level record with no environment
  override set
- **THEN** the record appears in the log output

#### Scenario: Release build caps at info by default

- **WHEN** a release build emits a debug-level record
- **THEN** the record does not appear in the log output

#### Scenario: Environment override raises the level

- **WHEN** the application runs with `RUST_LOG=debug` in a release build
- **THEN** debug-level records appear in the log output

#### Scenario: kameo actor chatter is filtered by default

- **WHEN** the actor runtime emits a debug- or info-level record while
  spawning an actor or handling a message — the `actor.lifecycle` and
  per-message `actor.handle_message` spans (the shipped default narrows
  `kameo` to warn+), with no environment override set
- **THEN** it does not appear in the log output, while a `kameo` warn-level
  record still does

### Requirement: Log viewer shows session records live

The log viewer SHALL display the current session's retained records as they
arrive, without reopening the tab, and SHALL offer filtering by level, by
tag, and a text search over messages. The viewer SHALL be backed by a
bounded in-memory retention of recent records; the full session history
remains available in the log files on disk. The viewer SHALL exist in
release builds.

#### Scenario: Open viewer receives new records live

- **WHEN** the log viewer tab is open and any component emits a record
- **THEN** the new record appears in the viewer without user action

#### Scenario: Level filter narrows the display

- **WHEN** the user sets the viewer's level filter to warn and above
- **THEN** only warn and error records remain listed, and lower-level
  records stop appearing

#### Scenario: Viewer exists in release builds

- **WHEN** the user opens the log viewer in a release build
- **THEN** the viewer opens and shows records emitted since startup

### Requirement: Logger bootstrap failures use the shared stderr outlet

When the logging pipeline cannot be installed, or cannot take over the log
slot, the diagnostic SHALL be written to stderr through one shared
bootstrap outlet in the host image. No other production path MAY write raw
stdout or stderr, and the outlet SHALL NOT route its message back into the
log pipeline.

#### Scenario: Log file is unavailable

- **WHEN** the log directory cannot be created or the log file cannot be
  opened, and the application continues without file output
- **THEN** a single stderr line names the degraded state and the application
  keeps running

#### Scenario: The exception is granted once

- **WHEN** a call site outside the shared outlet needs a startup diagnostic
- **THEN** it uses the leveled logging API, and only the shared outlet
  carries the raw-stderr exemption
