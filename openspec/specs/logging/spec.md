# logging Specification

## Purpose

Owns application logging: leveled, structured records produced by host and
plugin code alike, authoritative level filtering, JSONL file output with
bounded rotation, and the in-app log viewer fed from the current session's
in-memory records.

## Requirements

### Requirement: Logging initializes before any other subsystem

The application SHALL initialize the logging system as the first step of
process startup, before any other subsystem runs, so records from the
Launcher phase onward are captured. A failure to initialize file logging
(for example an unwritable data directory) SHALL NOT prevent the application
from starting; the application SHALL continue without file output rather
than abort.

#### Scenario: Launcher-phase records are captured

- **WHEN** the application starts and emits records before any window or
  workspace exists
- **THEN** those records appear in the log output like any later records

#### Scenario: Unwritable log directory does not block startup

- **WHEN** the log directory cannot be created or written
- **THEN** the application starts and runs normally without file logging

### Requirement: Every record is a structured JSON object

Each log record written to disk SHALL be exactly one line containing a JSON
object with at least: `ts` (timestamp), `level`, `tag` (emitting crate),
`target` (full module path), `src` (origin: `host` or `plugin:<id>`), and
`msg`. `file` and `line` SHALL be present when the record carries them.
Records produced by host code and records forwarded from plugins SHALL have
identical shape.

#### Scenario: Record on disk carries the required fields

- **WHEN** a record is emitted and the log file is read
- **THEN** the line parses as one JSON object containing ts, level, tag,
  target, src, and msg

#### Scenario: Plugin record has the same shape

- **WHEN** a plugin emits a record that reaches the log file
- **THEN** its fields are those of a host record, with src set to
  `plugin:<id>`

### Requirement: DisplayTag identifies the emitting crate

Each record's `tag` SHALL identify the crate that emitted it, derived from
the record's module path at a single point so the mapping can be refined
without touching call sites. Records emitted from a shared dependency inside
a plugin SHALL remain distinguishable from the same dependency's records
inside the host through the `src` field.

#### Scenario: Tag names the emitting crate

- **WHEN** the agent-service crate emits a record
- **THEN** the record's tag is `agent-service` while its target remains the
  full module path

#### Scenario: Shared dependency disambiguated by source

- **WHEN** kameo emits records both in the host and inside a plugin
- **THEN** their tags are both `kameo`, but src differs (`host` versus
  `plugin:<id>`)

### Requirement: Level filtering has defined defaults and a single authority

The default filter SHALL be debug-level records and above in debug builds
and info-level and above in release builds, overridable per run by the
`RUST_LOG` environment variable. Filtering SHALL be decided at one
authoritative point in the host: plugin images pass records through
unfiltered, and a runtime filter change SHALL apply to subsequent host and
plugin records alike. Release builds SHALL NOT emit records below info.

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

### Requirement: Records land in rotated JSON files

Log files SHALL be JSONL files in the application's per-user data directory.
Files SHALL roll over daily and whenever the current file exceeds 10 MB,
whichever comes first; file names SHALL carry a timestamp; at most 14
archived files SHALL be retained. Each record SHALL be written to the file
before the next log call returns, so records emitted immediately before a
crash are present on disk.

#### Scenario: Files live in the data directory

- **WHEN** the application has logged for a day
- **THEN** the data directory contains JSONL log files with timestamped
  names

#### Scenario: Retention is bounded

- **WHEN** logging runs long enough to exceed the retention window
- **THEN** at most 14 archived files remain and older ones are deleted

#### Scenario: A record is readable immediately after emission

- **WHEN** a record is emitted and the file is read immediately afterward
- **THEN** the record is present in the file

### Requirement: Plugin logs reach the host pipeline

After a plugin service starts, log records emitted by the plugin image —
both its own calls and events from its dependencies routed through the log
facade — SHALL be delivered to the host's logging pipeline and appear in the
log output with `src` set to `plugin:<id>`. Plugin-side logging SHALL NOT
silently discard records.

#### Scenario: Plugin's own record appears in the shared log

- **WHEN** a running plugin emits an info-level record
- **THEN** it appears in the same log file as host records, tagged with the
  plugin's source

#### Scenario: Dependency events inside a plugin are captured

- **WHEN** a tracing-based dependency inside the plugin emits an event
  within the level filter
- **THEN** it appears in the log output rather than being discarded

### Requirement: Dependency logs from the host image are collected

Log records emitted by host-side dependencies — including tracing-based
libraries such as the UI framework and the actor runtime — SHALL be routed
into the same pipeline, records, and filter as first-party records.

#### Scenario: Framework tracing event becomes a record

- **WHEN** the UI framework emits a tracing event at or above the active
  level filter
- **THEN** a record for it appears in the log output with the framework's
  crate as its tag

### Requirement: Log viewer shows current-session records live

The log viewer SHALL display the current session's retained records as they
arrive, without reopening the tab, and SHALL offer filtering by level, by
tag, by source, and a text search over messages. The viewer SHALL be backed
by a bounded in-memory retention of recent records; the full session history
remains available in the log files on disk. The viewer SHALL exist in
release builds.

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

### Requirement: Production runtime output goes through the logging system

Production runtime diagnostics SHALL be emitted as leveled log records;
raw writes to stdout or stderr SHALL NOT be used for runtime diagnostics in
production code paths. Test code is exempt and retains its direct output. A
build script retains cargo protocol output; other output from a build script
still fails the gate. A lint gate SHALL prevent reintroduction.

#### Scenario: Lint gate rejects raw output

- **WHEN** a raw print to stdout or stderr is added to a production code
  path
- **THEN** the lint gate fails, directing the author to a leveled record

#### Scenario: Test output is exempt

- **WHEN** test code prints diagnostics to stdout
- **THEN** the lint gate does not flag it

#### Scenario: Build script keeps protocol output

- **WHEN** a build script prints a `cargo:`-prefixed directive from within its
  own build-script unit
- **THEN** the lint gate does not flag it

#### Scenario: Build script diagnostic is still flagged

- **WHEN** a build script prints a human-readable diagnostic that is not a
  `cargo:` directive
- **THEN** the lint gate fails it, because build failures reach the author
  through the build tool's error reporting rather than through stdout

#### Scenario: Build-time helper library is not a build script

- **WHEN** code compiled as part of a library prints a `cargo:`-prefixed
  directive
- **THEN** the lint gate flags it, since the exemption follows the
  compilation unit and not the file name or the printed text

### Requirement: Logger bootstrap failures report through stderr

When the logging pipeline cannot be installed, or cannot take over the log
slot, the diagnostic SHALL be written to stderr through one shared bootstrap
outlet reachable from both the host image and plugin images. No other
production path MAY write raw stdout or stderr, and the outlet SHALL NOT
route its message back into the log pipeline.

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

### Requirement: The print gate runs as an automated check

The repository SHALL run the print lint gate across every workspace member
and every test target as an automated check on each change, so that
reintroduction is caught without depending on a developer invoking it
locally. The check SHALL fail on print-gate violations and SHALL NOT fail on
pre-existing warnings from other lints. It SHALL complete in an environment
that has no private credentials.

#### Scenario: New raw print is caught

- **WHEN** a pushed change adds a raw print to a production code path
- **THEN** the automated check fails and names the file and line

#### Scenario: Existing warnings do not block

- **WHEN** the check runs while unrelated lint warnings remain in the
  workspace
- **THEN** the check passes, because only gate violations fail it

#### Scenario: Check runs without private credentials

- **WHEN** the check runs on a machine with no SSH keys or repository
  secrets configured
- **THEN** it fetches the project's dependencies and completes
