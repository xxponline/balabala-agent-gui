# Spec Delta

## ADDED Requirements

### Requirement: Cpp index section injects roots and shows index state

The Debug menu SHALL list a `cpp-index` debug section (debug builds
only, via the existing section registry). The section SHALL offer a root
path injection control whose submission replaces the C++ service's
workspace root set, and SHALL display the current index state: file
count, elapsed time, phase (in progress / idle / failed), and — when
applicable — the clangd resolution hint (for example that the configured
path was skipped and PATH was used).

#### Scenario: Injecting a root updates the section

- **WHEN** the user submits a directory path in the section's injection
  control
- **THEN** the C++ service begins driving clangd over that directory and
  the section shows its progress and, once idle, file count and elapsed
  time

#### Scenario: Resolution hint is visible

- **WHEN** the configured clangd directory was missed and PATH was used
- **THEN** the section's state display shows the fallback hint rather
  than only an idle phase

#### Scenario: Section appears only in debug builds

- **WHEN** a release build starts
- **THEN** the `cpp-index` section is absent from the Debug menu along
  with every other section

### Requirement: Cpp index section offers a system folder picker

The cpp-index section's root injection control SHALL include a browse
entry point that opens the operating system's default directory selection
dialog. Confirming a directory SHALL fill the root input with the
selected path and submit it as the workspace root set. Canceling SHALL
leave the root input and the injected workspace unchanged.

#### Scenario: Picked directory is filled and injected

- **WHEN** the user activates the browse entry point and confirms a
  directory in the system dialog
- **THEN** the root input shows the picked path and the C++ service
  begins driving clangd over it as the workspace root set

#### Scenario: Canceling the dialog writes nothing

- **WHEN** the user cancels the system directory dialog
- **THEN** the root input text and the injected workspace remain
  exactly as they were before

### Requirement: Cpp index section runs live symbol search

The section SHALL contain a search input that queries the C++ service's
symbol search as the user types and lists the returned hits (name, kind,
file, line, column) in the section body. With no workspace injected, the
hit list SHALL be empty. Stale replies (whose echoed query no longer
matches the current input) SHALL NOT overwrite the list.

#### Scenario: Typing a query lists hits

- **WHEN** a workspace is injected and the user types a symbol prefix
  into the search input
- **THEN** matching hits appear in the list without any explicit submit
  action

#### Scenario: Stale reply does not overwrite current results

- **WHEN** a reply for an earlier query arrives after the user has
  typed further
- **THEN** the list still reflects the most recent query's results

#### Scenario: Search before injection shows nothing

- **WHEN** the section is opened and no root has been injected
- **THEN** the hit list is empty and no error is shown

### Requirement: Cpp index section shows workspace diagnostics

The section SHALL display the diagnostics the C++ service publishes for
the injected workspace (file, position, severity, message), refreshed
from each published snapshot. Diagnostics arrive asynchronously from the
background process; the section SHALL show its current best state while
more are pending rather than blocking interaction.

#### Scenario: Diagnostics appear after injection

- **WHEN** the user injects a workspace and clangd reports diagnostics
- **THEN** the diagnostics list populates from the published snapshots

#### Scenario: Interacting while diagnostics accumulate

- **WHEN** clangd is still parsing a large workspace
- **THEN** the injection control and search input remain responsive
