# Spec Delta

## MODIFIED Requirements

### Requirement: Threads and pipeline section reports OS truth and local depths

The threads/pipeline debug section SHALL show: the process's actual
OS-reported thread count (macOS, Windows, and Linux each via their native
mechanism; shown as unavailable when the platform query fails), the frame
drop count reported by the agent service, the current session count, and the
per-domain typed-path failure counts (send failures and ask timeouts per
domain, rendered as an empty-sample line when nothing has been sampled).
The former bus metrics — router in-flight requests and GUI mailbox backlog —
are retired with the envelope bus and SHALL NOT be shown or sampled. Values
SHALL be sampled only while the section is visible.

#### Scenario: Thread count reflects spawned sessions

- **WHEN** the user opens the section with several sessions running
- **THEN** the displayed thread count matches the process's real OS thread count and rises with session count

#### Scenario: Metrics refresh only while visible

- **WHEN** the section's tab is closed or inactive
- **THEN** no sampling of OS thread count or pipeline metrics occurs

#### Scenario: Platform query failure degrades to unavailable

- **WHEN** the OS thread count query fails on the current platform
- **THEN** the section displays an unavailable marker instead of a stale or fabricated number

#### Scenario: Retired bus metrics are gone

- **WHEN** the user reads the section after the envelope bus retirement
- **THEN** no row for router in-flight requests or mailbox backlog is
  rendered, and the typed-path failure row still reports per-domain counts
