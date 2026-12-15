# service-config Specification

## Purpose

Owns workspace-scoped per-service configuration: where each service's
settings file lives and who may write it, the release-level registry of
configuration panels (registered by any provider — a workspace service or
the application itself), the View > Settings… entry that opens them, and
the bus-mediated path a panel uses to change its service's settings.

## Requirements

### Requirement: Each service owns its own workspace config file

A service that needs workspace-scoped settings SHALL store them in its own
file directly under the workspace directory, named `.balabala.<service>.json`.
The service SHALL be the only writer of its file: configuration changes
reaching the service over the bus are persisted by the service itself, and
no other component (including its config panel) SHALL write the file. The
workspace marker file SHALL NOT gain service configuration sections.

#### Scenario: Service persists its own setting

- **WHEN** a config panel submits a setting change to its owning service
  and the service accepts it
- **THEN** the value is written to that service's own file under the
  workspace directory and no other workspace file is modified

#### Scenario: Panel never writes the file directly

- **WHEN** a configuration panel is open and the user edits a value
- **THEN** the panel reaches its service through the bus contract rather
  than writing any file itself

### Requirement: Missing or unreadable service config falls back to defaults

A service config file that is missing, unreadable, unparseable, or carries
an unrecognized format version SHALL NOT block workspace opening or service
startup: the service SHALL proceed with default settings. A service SHALL
create its config file lazily — only when a setting is first accepted for
persistence.

#### Scenario: Fresh workspace starts with defaults

- **WHEN** a workspace opens that contains no service config files
- **THEN** every service starts with default settings and no error is shown

#### Scenario: Corrupt config does not block startup

- **WHEN** a service's config file exists but contains invalid JSON
- **THEN** the service starts with default settings and workspace opening
  proceeds normally

### Requirement: Configuration panels register at assembly time

The application SHALL maintain an in-process registry of configuration
panels, populated at assembly time, each entry carrying an id, a title, and
a factory, deduplicated by id. The registry SHALL be present in release
builds — unlike the debug section registry it SHALL NOT be gated behind
debug assertions. A panel's provider registers it through this registry
whether that provider is a workspace service or the application itself
(app-global panels, for example the General settings panel).

#### Scenario: Release build lists registered panels

- **WHEN** a release build starts and services have registered their
  configuration panels
- **THEN** the registry contains each panel with its id and title

#### Scenario: Duplicate id registration is idempotent

- **WHEN** a panel id is registered twice during assembly
- **THEN** the registry holds a single entry for that id, the later
  registration replacing the earlier one

#### Scenario: App-global panel appears in the listing

- **WHEN** a release build starts and the application has registered its
  General settings panel alongside service-provided panels
- **THEN** the registry contains the General panel with its id and title,
  listed in registration order

### Requirement: View menu opens configuration panels as center tabs

The View menu SHALL carry a Settings… item listing the registered
configuration panels by title. Selecting an item SHALL open that panel as
a center tab appended after the console, or focus the existing tab if it
is already open. The entry SHALL exist in release builds.

#### Scenario: Opening a settings panel from the menu

- **WHEN** the user selects a registered panel in View > Settings…
  while its tab is closed
- **THEN** the panel opens as a new center tab after the console and
  becomes active

#### Scenario: Re-selecting an open panel focuses it

- **WHEN** the user selects the same panel in View > Settings… while
  its tab is open
- **THEN** no second tab is created and the existing tab becomes active

#### Scenario: No registered panels yields an inert entry

- **WHEN** no configuration panels are registered and the user opens
  the View menu
- **THEN** the Settings… item is present but selecting it opens nothing

### Requirement: Setting changes are acknowledged or surfaced as failures

A configuration panel that changes a service's workspace settings SHALL
submit that setting change as a bus ask and SHALL receive a reply naming
the outcome. An accepted change SHALL be persisted by the service and
reflected in its published state without restarting the application. A
rejected change SHALL surface to the user as a failure notice naming the
operation, pairing with the pending ask the same way existing service
operations do.

#### Scenario: Accepted change applies without restart

- **WHEN** a panel submits a valid setting change and the service accepts it
- **THEN** the reply confirms acceptance, the service's published state
  reflects the new value, and the application keeps running

#### Scenario: Rejected change surfaces a failure notice

- **WHEN** a panel submits a setting change the service rejects (for
  example the value names a directory that does not exist)
- **THEN** the reply carries the rejection reason and a failure notice
  naming the operation is shown to the user
