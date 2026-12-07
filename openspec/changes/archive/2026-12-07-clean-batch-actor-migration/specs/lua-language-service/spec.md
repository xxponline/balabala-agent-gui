# Spec Delta

## MODIFIED Requirements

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