# Spec Delta

## ADDED Requirements

### Requirement: Solution configuration edited through the SolutionConfig tab

Activating a solution row's configuration entry SHALL open a SolutionConfig tab
showing that solution's current configuration, read from the service rather than
remembered by the tab. It SHALL submit both settings in one operation, enabled
only while the form differs from the service's values, and SHALL stay open after
submitting. A rejected submission leaves the stored configuration unchanged and
names the operation.

#### Scenario: Same two settings as the creation form

- **WHEN** a solution's configuration tab is opened
- **THEN** it offers 注册到资产树 and git 管理, the two settings the
  creation form collects, under the same wording

#### Scenario: Tab opens prefilled with current values

- **WHEN** the user opens the configuration tab for a solution whose
  registration is enabled and whose git management is disabled
- **THEN** the form shows registration checked and git management unchecked
  before any edit, and submission is disabled while nothing differs

#### Scenario: Submission carries both values in one operation

- **WHEN** the user changes both settings and submits
- **THEN** one configuration operation carries both requested values to the
  solution service and the persisted solution item ends up carrying both

#### Scenario: Saved values are not dirty values

- **WHEN** a submission is accepted and the solution's reported values now
  match the form
- **THEN** submission is disabled again without the tab closing and the
  solution row's state reflects the new configuration

#### Scenario: Rejected submission is reported and changes nothing

- **WHEN** the solution service rejects a configuration submission
- **THEN** a failure naming the operation is shown, the persisted
  configuration is unchanged, and the tab stays open with the edited values

#### Scenario: Closing the configuration tab writes nothing

- **WHEN** the user edits the settings and closes the tab without submitting
- **THEN** the solution's persisted configuration is unchanged

#### Scenario: Unconfigured solution disappears from the snapshot

- **WHEN** the configuration tab is open for a solution that is no longer in
  the snapshot the service reports
- **THEN** submission is disabled and the tab states that the solution is
  unavailable rather than submitting against a stale target

### Requirement: Solution path is an identity, not an editable field

A solution's path identifies the solution, so the configuration tab SHALL
present it read-only and SHALL NOT offer a way to change it. Renaming or moving
a solution is outside this capability.

#### Scenario: Path cannot be edited from the configuration tab

- **WHEN** the user opens a solution's configuration tab and attempts to alter
  the displayed path
- **THEN** the path is unchanged after any interaction with the tab, the
  solution keeps its identity, and no configuration write has occurred

> Renaming or moving a solution is deferred and logged in
> `Docs/pending-decisions.md` (§ solution 重命名/移动) — the path is an
> identity because a rename would also need a service action, tab-key
> migration, and collapse-set follow-up.

#### Scenario: Creation form still accepts a typed path

- **WHEN** the user opens the add-solution form
- **THEN** the path is entered there, with its existing prechecks, and this
  read-only rule applies only to a tab editing an existing solution
