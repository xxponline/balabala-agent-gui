# cpp-language-subsystem Specification

## Purpose

Owns the C++ indexing shell: a bus service that drives an external clangd
process over LSP — resolving which clangd binary to use, injecting
workspace roots, answering symbol searches and publishing workspace
diagnostics as snapshots — with a backend-neutral contract and a
user-configurable clangd installation directory.

## Requirements

### Requirement: Root injection replaces the workspace set

The service SHALL accept a list of workspace root paths as a full
replacement of the previously injected set: roots removed from the list
SHALL no longer contribute files, symbols, or diagnostics to any query
result. An empty list SHALL clear the workspace entirely, stop the
current clangd process, and publish an empty state. A new injection SHALL
discard results from any in-flight previous injection.

#### Scenario: Injecting a new root set drops the old one

- **WHEN** a root set of `/a` is injected, then a root set of `/b` is
  injected
- **THEN** subsequent search and diagnostics results derive only from
  `/b`, and nothing from `/a`

#### Scenario: Empty injection clears everything

- **WHEN** an empty root list is injected after a non-empty one
- **THEN** the workspace is cleared, the clangd process is stopped, and
  symbol search and diagnostics return empty results

### Requirement: clangd binary resolution prefers configuration then PATH

The service SHALL resolve the clangd executable in this order: (1) a
configured installation directory from the service's workspace config
file, if it contains a clangd executable; (2) `clangd` on the system
PATH. Resolution SHALL fall back to PATH whenever the configured
directory is missing, unset, or lacks an executable — a missed
configured path SHALL NOT fail resolution by itself. Only when neither
source yields an executable SHALL the service report failure.

#### Scenario: Configured directory wins

- **WHEN** the config file names a directory containing a clangd
  executable and roots are injected
- **THEN** the process started is the configured clangd

#### Scenario: Missed configured path falls back to PATH

- **WHEN** the config file names a directory that does not exist and
  `clangd` is installed on PATH
- **THEN** resolution succeeds using the PATH clangd

#### Scenario: No clangd anywhere fails visibly

- **WHEN** neither the configured directory nor PATH yields an
  executable and roots are injected
- **THEN** the injection reply is a failure naming the operation, and
  the published status is failed with a "clangd not found" style error

### Requirement: Resolution outcome is visible in published status

The published index status SHALL carry the resolution outcome — which
source (configured directory or PATH) was used, or that none was found —
including a hint when a configured path was skipped. Fallback to PATH
SHALL NOT be silent.

#### Scenario: Fallback hint accompanies a PATH resolution

- **WHEN** the configured directory was missed and PATH was used
- **THEN** the published status includes a hint that the configured
  path was skipped and PATH was used instead

#### Scenario: Successful configured resolution reports its source

- **WHEN** the configured directory was used to start clangd
- **THEN** the published status reports the configured directory as the
  source

### Requirement: Symbol search answers by name

The service SHALL provide symbol search that accepts a query string and
returns matching symbols as hits carrying at minimum the symbol name, a
kind classification, the containing file path, and the line and column
of the definition. Matching SHALL include at least exact and prefix
matches on the symbol name. With no workspace injected, search SHALL
return an empty list rather than failing. The search reply SHALL echo
the query so the caller can discard stale replies.

#### Scenario: Prefix query returns definitions

- **WHEN** an injected workspace contains `connect` declared in
  `src/net.cpp` and the user searches `con`
- **THEN** a hit for `connect` is returned with its file, line, and
  column, and the reply echoes `con`

#### Scenario: Search with no workspace returns empty

- **WHEN** no root has ever been injected and a search is issued
- **THEN** the result is an empty list and no error is surfaced

### Requirement: Published diagnostics cover the workspace

The service SHALL publish workspace diagnostics as part of its index
snapshot: each diagnostic carrying at minimum the file path, position,
severity, and message. Diagnostics are pushed by clangd as it parses;
the service SHALL accumulate them per file and SHALL NOT block queries
on an analysis in progress. With no workspace injected, the published
diagnostics are empty.

#### Scenario: Diagnostics arrive from the running process

- **WHEN** clangd publishes diagnostics for a file in the injected
  workspace
- **THEN** the next published snapshot includes those diagnostics with
  file, position, severity, and message

#### Scenario: Snapshot during indexing shows partial state

- **WHEN** clangd is still indexing a large workspace and a snapshot is
  published
- **THEN** the snapshot reflects what has been received so far rather
  than failing or waiting

### Requirement: Analysis runs off the UI thread

Process I/O, handshake, and state accumulation SHALL run on background
threads; contract replies and snapshot publication SHALL NOT block the
calling thread on clangd. A new root injection SHALL abort or supersede
in-flight work from the previous injection, and stale results SHALL
never be published over newer ones.

#### Scenario: Queries during startup do not block

- **WHEN** clangd is still starting and a symbol search is issued
- **THEN** the call completes without waiting for initialization to
  finish

### Requirement: Public API exposes backend-neutral types

The service's public contract SHALL NOT expose types originating from
the LSP protocol layer; hits, diagnostics, statuses, and configuration
payloads SHALL be expressed in the service's own types. The LSP client
and process supervisor SHALL be replaceable without changes to callers.

#### Scenario: Callers see only service types

- **WHEN** a caller consumes a search reply or index snapshot
- **THEN** every returned type is defined by this service, with no
  protocol-library types in the signature

### Requirement: clangd path configuration persists through the service

The service SHALL accept a clangd installation directory as a bus ask,
validate that the directory exists and contains a clangd executable,
and on acceptance persist it into its own workspace config file
(`.balabala.clangd.json`, per the `service-config` convention) written
by the service itself. Rejection SHALL reply with the reason, and no
file SHALL be written. An accepted change SHALL take effect for
subsequent resolution without restarting the application.

#### Scenario: Valid directory is persisted and applied

- **WHEN** a directory containing clangd is submitted and accepted
- **THEN** the value is written to the service's config file by the
  service, the reply confirms acceptance, and the next resolution uses
  it

#### Scenario: Invalid directory is rejected with a notice

- **WHEN** a directory without a clangd executable is submitted
- **THEN** the reply carries the rejection reason and no file is
  written

### Requirement: Unreadable service config resolves to defaults

A config file that is missing, corrupt, or version-unknown SHALL
resolve to the default (no configured directory → PATH resolution)
without blocking workspace opening or service startup.

#### Scenario: Corrupt config falls back to defaults

- **WHEN** the service's config file contains invalid JSON
- **THEN** the service starts with no configured directory (PATH
  resolution) and workspace opening proceeds normally

#### Scenario: Missing config starts clean

- **WHEN** a workspace opens with no `.balabala.clangd.json`
- **THEN** the service starts with default settings and no error is
  shown
