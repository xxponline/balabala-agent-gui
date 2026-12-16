# Spec Delta

## MODIFIED Requirements

### Requirement: SolutionConfig tab opens through the add-solution entry

The left-slot add-solution entry SHALL open the SolutionConfig form as a
center slot tab through an entry point separate from the file-object
backend. Its dedup identity SHALL be a fixed form id, independent of file
paths and section ids. While a SolutionConfig tab is open, activating the
entry SHALL select it instead of opening a second one; the tab SHALL be
closable and SHALL reopen fresh after closing. The solution row's
configuration entry SHALL open the same tab family with the solution node
as its dedup identity — the solution's name, not any path —: re-entering for
the same solution SHALL select its tab, and entries for different solutions
SHALL coexist as separate tabs.

#### Scenario: Entry opens the form as a center tab

- **WHEN** the user activates the add-solution entry while the console is
  the only center tab
- **THEN** a SolutionConfig tab opens after the console and becomes active,
  and no system file picker appears

#### Scenario: Re-entry selects the single tab

- **WHEN** a SolutionConfig tab is open and the user activates the
  add-solution entry again
- **THEN** the existing SolutionConfig tab becomes active and exactly one
  add-solution tab exists

#### Scenario: Closing the form reopens fresh

- **WHEN** the user closes the SolutionConfig tab and later activates the
  add-solution entry again
- **THEN** a fresh SolutionConfig tab opens

#### Scenario: Configuration entry opens one tab per solution

- **WHEN** the user activates the configuration entry on two different
  solution rows
- **THEN** two SolutionConfig tabs exist, each showing its own solution, and
  neither replaced the other

#### Scenario: Re-entry on the same solution selects its tab

- **WHEN** a solution's configuration tab is open, in any slot position, and
  the user activates that solution row's configuration entry again
- **THEN** the existing tab becomes active and no second tab for that
  solution is opened

#### Scenario: Solution tab identity does not collide with other families

- **WHEN** a solution configuration tab is open for a solution whose project
  path is also an open file tab's path
- **THEN** both tabs remain distinct, since the solution form's identity
  lives in its own namespace and carries no path
