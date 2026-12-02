# Spec Delta

## MODIFIED Requirements

### Requirement: Production runtime output goes through the logging system

Production runtime diagnostics SHALL be emitted as leveled log records; raw
writes to stdout or stderr SHALL NOT be used for runtime diagnostics in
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

## ADDED Requirements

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
