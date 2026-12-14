# Spec Delta

## MODIFIED Requirements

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
