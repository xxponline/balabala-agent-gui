# Spec Delta

## MODIFIED Requirements

### Requirement: Solution row context menu offers declared actions

Right-clicking a solution row SHALL open a context menu whose entries are the
actions the solution service declared for that node, built from the snapshot
without contacting the service. The set a solution declares SHALL be a single
configuration entry, declared as executed by the view: activating it SHALL open
that solution's configuration tab and SHALL send the service no invoke message.
The solution row SHALL have no default-open behavior on left click beyond the
collapse toggle.

#### Scenario: Menu comes from the service's declarations

- **WHEN** the user right-clicks a solution row
- **THEN** a menu lists exactly the actions the service declared for that node,
  with the service's labels, and no message is sent to build it

#### Scenario: Configuration entry opens the tab and messages nothing

- **WHEN** the user activates the configuration entry of a solution row
- **THEN** that solution's configuration tab opens or gains focus, and the
  solution service receives no invoke message for the activation

#### Scenario: No configuration toggle entries remain in the menu

- **WHEN** the user right-clicks a solution row whose flags are currently
  enabled
- **THEN** the menu carries no checked per-flag toggle entries and activating
  any entry writes nothing by itself

#### Scenario: Left click toggles rather than opens

- **WHEN** the user left-clicks a solution row
- **THEN** its collapse state toggles and no tab, viewer, or external
  program is opened
