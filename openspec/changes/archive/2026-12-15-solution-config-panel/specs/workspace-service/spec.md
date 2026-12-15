# Spec Delta

## MODIFIED Requirements

### Requirement: Create and configure operations are idempotent

Operations that create or configure a solution SHALL be idempotent: re-sending
the same create request for an existing solution SHALL NOT duplicate it, and
re-applying the same configuration SHALL leave state unchanged and SHALL NOT
re-trigger handoffs. The service SHALL expose these idempotent checks as
shared utilities that view layers use for the same guarantees before sending.
All user-initiated solution writes SHALL travel through a single invoke
message carrying the action id, the target node, and any arguments; a
configure request SHALL carry every flag value the caller specifies in that
one message, with an unspecified value left unchanged, and SHALL NOT be split
across one message per flag. A configure operation's target SHALL be resolved
from that node rather than supplied separately, and an unresolvable node or
unknown action id SHALL be rejected without changing state.

#### Scenario: Re-adding an existing solution changes nothing

- **WHEN** a create request names a solution path that already exists in
  the workspace
- **THEN** the solution set is unchanged and no duplicate project or
  handoff results

#### Scenario: Re-applying the same configuration is a no-op

- **WHEN** a configure request repeats the solution's current flag values
- **THEN** state, the persisted file, and the handoff tree are unchanged

#### Scenario: One request sets both flags

- **WHEN** a configure request carries a value for each of the two flags and
  either differs from the solution's current value
- **THEN** the solution ends up carrying both requested values and a single
  resulting snapshot is published to watchers

#### Scenario: Unspecified flag stays untouched

- **WHEN** a configure request carries a value for one flag and omits the
  other
- **THEN** only the named flag changes and the omitted one keeps its stored
  value

#### Scenario: Target comes from the invoke node

- **WHEN** the view invokes a configuration action naming a solution node
- **THEN** the configuration applies to that node's solution, with no
  separate target field in the message

#### Scenario: Unknown action id changes nothing

- **WHEN** an invoke message carries an action id the service did not
  declare
- **THEN** no state or file changes and the failure is reported
