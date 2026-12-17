# lua-language-subsystem Specification

## Purpose

Owns the Lua indexing shell: a process-level component that indexes Lua
workspaces, answers symbol-search and diagnostics queries for the
workbench and the agent, and exposes a neutral public API independent of
any specific analysis backend.

## Requirements

### Requirement: Root injection replaces the workspace set

The service SHALL accept a list of workspace root paths and SHALL treat
each accepted list as a full replacement of the previously injected set:
roots removed from the list SHALL no longer contribute files, symbols,
or diagnostics to any query result. An empty list SHALL clear the
workspace entirely.

#### Scenario: Injecting a new root set drops the old one

- **WHEN** a root set of `/a` is injected, then a root set of `/b` is
  injected
- **THEN** queries return only symbols and diagnostics under `/b`, and
  nothing under `/a`

#### Scenario: Empty injection clears everything

- **WHEN** an empty root list is injected after a non-empty one
- **THEN** symbol search and diagnostics return empty results

### Requirement: Symbol search answers by name

The service SHALL provide symbol search that accepts a query string and
returns matching symbols as hits carrying at minimum the symbol name, a
kind (function, variable, field, module, or equivalent classification),
the containing file path, and the line and column of the definition.
Matching SHALL include at least exact and prefix matches on the symbol
name. With no workspace injected, search SHALL return an empty list
rather than failing.

#### Scenario: Prefix query returns definitions

- **WHEN** a workspace containing `on_ready` in `src/net/client.lua` is
  indexed and the user searches for `on_`
- **THEN** a hit for `on_ready` is returned with its file, line, and
  column

#### Scenario: Search with no workspace returns empty

- **WHEN** no root has ever been injected and a search is issued
- **THEN** the result is an empty list and no error is surfaced

### Requirement: Workspace diagnostics cover all indexed files

The service SHALL provide a diagnostics query that returns lint
diagnostics for every indexed file in the injected workspace, each
diagnostic carrying at minimum the file path, position, severity, and
message. With no workspace injected, the result SHALL be an empty list.

#### Scenario: Diagnostics after indexing

- **WHEN** a workspace containing a syntax error is indexed and the
  diagnostics query runs
- **THEN** a diagnostic for that file is returned with its severity and
  message

### Requirement: Analysis runs off the UI thread

Indexing and diagnostics computation SHALL run on a background
thread; queries SHALL read the current indexed state without blocking
the calling thread on an in-progress analysis run.

#### Scenario: Querying during indexing

- **WHEN** a large workspace is still being indexed and a symbol search
  is issued
- **THEN** the query completes against the state indexed so far without
  waiting for indexing to finish

### Requirement: Public API exposes backend-neutral types

The service's public API SHALL NOT expose types originating from the
analysis backend dependency; all returned data (hits, diagnostics,
statuses) SHALL be expressed in the service's own types. Swapping the
backend implementation SHALL not require changes to callers.

#### Scenario: Callers see only service types

- **WHEN** a caller uses symbol search and diagnostics
- **THEN** every returned type is defined by this service, with no
  backend crate types in the signature

### Requirement: Service is reachable only through the bus

The service's public surface SHALL expose no callable injection or query
API: every interaction between the GUI and the Lua service SHALL travel as
messages on the domain's actor participation path (per `service-routing`)
— root injection and symbol search as asks answered by futures, index
state and diagnostics as tells carrying their snapshot in-band. Callers
SHALL NOT invoke the service through direct in-process function calls.

#### Scenario: Section drives the service through asks

- **WHEN** the user injects a root or types a search query in the
  lua-index section
- **THEN** both travel as asks on the actor path and their results arrive
  as typed replies to the calling future, with the view reading the
  domain's published snapshot

#### Scenario: No direct-call surface remains

- **WHEN** a caller looks for an injection or query entry point on the
  service crate
- **THEN** none exists — injection and queries are only expressible as
  messages to the domain actor

### Requirement: Root injection travels as an ask with failure surfaced

Root injection SHALL be delivered as an ask so that a delivery failure
(service not yet available, routing failure) is returned to the caller
and surfaced to the user as a failure notice naming the operation. The
workspace replacement SHALL begin only after the service accepts the ask.

#### Scenario: Injection while the service is unavailable

- **WHEN** the user submits a root set while the lua service is not
  available
- **THEN** the ask fails immediately, a failure notice naming the
  operation is shown, and the workspace is unchanged

#### Scenario: Accepted injection replaces the workspace

- **WHEN** the service accepts an injection ask for a new root set
- **THEN** an acknowledgement reaches the GUI and the replacement
  proceeds as specified by the root-replacement requirement

### Requirement: Index state and diagnostics are pushed to the watcher

The service SHALL push a snapshot carrying the index status and workspace
diagnostics to the subscribed GUI participant on every phase transition
(empty, in-progress, idle, failed) and SHALL throttle in-progress
progress updates to at most one per second. Each push SHALL carry its
snapshot in-band so the GUI needs no follow-up query to render it.

#### Scenario: Injection shows in-progress promptly

- **WHEN** a root injection is accepted
- **THEN** an in-progress snapshot reaches the GUI without waiting for
  indexing to finish

#### Scenario: Completion lands status and diagnostics together

- **WHEN** indexing and the diagnostics sweep finish
- **THEN** one push carries the idle status (file count, elapsed time)
  and the full diagnostics list

#### Scenario: Long indexing does not flood the mailbox

- **WHEN** a large workspace indexes for many seconds while file counts
  change continuously
- **THEN** progress pushes to the GUI are limited to one per second

#### Scenario: Subscription survives a loading service

- **WHEN** the GUI subscribes while the service is still loading
- **THEN** the handshake completes once the service becomes available
  and subsequent pushes reach the GUI

### Requirement: Failed or stale searches render as an empty hit list

A search ask that fails (target unavailable, routing error, timeout)
SHALL be rendered as an empty hit list with no error shown, matching the
no-workspace behavior. A reply for a superseded query SHALL NOT overwrite
the results of the query currently displayed.

#### Scenario: Typing while the service is unavailable

- **WHEN** the user types a query before the service becomes available
- **THEN** the hit list stays empty and no error is displayed

#### Scenario: Superseded query replies are ignored

- **WHEN** a reply for an older query arrives after a newer query was
  submitted
- **THEN** the displayed hits correspond to the newest query
