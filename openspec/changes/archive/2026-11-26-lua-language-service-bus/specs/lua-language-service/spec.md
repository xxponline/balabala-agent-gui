# Spec Delta

## ADDED Requirements

### Requirement: Service is reachable only through the bus

The service's public surface SHALL expose no callable injection or query
API: every interaction between the GUI and the Lua service SHALL travel as
an envelope — root injection and symbol search as asks, index state and
diagnostics as tells. Callers SHALL NOT invoke the service through direct
in-process function calls.

#### Scenario: Section drives the service through asks

- **WHEN** the user injects a root or types a search query in the
  lua-index section
- **THEN** both travel as asks through the service layer and their
  results arrive as replies at the GUI mailbox

#### Scenario: No direct-call surface remains

- **WHEN** a caller looks for an injection or query entry point on the
  service crate
- **THEN** none exists — injection and queries are only expressible as
  bus messages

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
