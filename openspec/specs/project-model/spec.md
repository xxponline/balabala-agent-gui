# project-model Specification

## Purpose

Turns a workspace's solution configuration into the Project/Module structure
everything else anchors on: it owns the `balabala.solutions.json` contract,
the solution-type registry, load-time validation, and the structural shape
projects and modules must satisfy.

## Requirements

### Requirement: Solution configuration file

A workspace SHALL carry its solution configuration in `balabala.solutions.json`
in the workspace directory: a JSON array of solution items, each declaring a
`SolutionType`. Each item SHALL carry two configuration flags — whether its
projects register into the asset service, and whether git management is
enabled for it — and a missing flag SHALL default to enabled, so files
written before the flags existed load with unchanged behavior. The file SHALL
be created (empty array) together with the workspace marker; a workspace
without the file SHALL load as a valid workspace with zero projects.

#### Scenario: Empty solutions file yields zero projects

- **WHEN** a workspace loads and its `balabala.solutions.json` contains `[]`
- **THEN** the workspace opens with no project rows and no error

#### Scenario: Missing solutions file is a valid empty workspace

- **WHEN** a workspace loads and its `balabala.solutions.json` does not exist
- **THEN** the workspace opens with no project rows and no error

#### Scenario: Legacy item without flags loads with unchanged behavior

- **WHEN** a solutions file predates the flags and its items declare
  neither of them
- **THEN** both flags behave as enabled: the item's projects register into
  the asset service and git management applies as before
### Requirement: Solution type registry resolves items to projects

Each solution item's `SolutionType` SHALL resolve through a registry of
solution implementations; v1 SHALL ship exactly one type, `simple`, whose item
carries a filesystem `path` and SHALL produce exactly one project rooted at
that path with a single root module named after the project.

#### Scenario: SimpleSolution item produces one project

- **WHEN** the solutions file contains one `simple` item with
  `path: "/Users/me/code/foo"`
- **THEN** the model contains exactly one project rooted at
  `/Users/me/code/foo` whose root module is named `foo`

#### Scenario: Two simple items produce two projects

- **WHEN** the solutions file contains two `simple` items with distinct paths
- **THEN** the model contains exactly two projects, one per item
### Requirement: Project and module structure shape

A project SHALL have a stable name and a root directory path. Each project
SHALL have exactly one root module named after the project and rooted at the
project's root directory. Every module SHALL carry the filesystem root that
defines the assets it enumerates, and MAY gain child modules as solutions
emit them. Project dependencies and module references SHALL form a DAG;
cyclic output SHALL be rejected once solutions can emit multiple projects or
module references.

#### Scenario: Root module shares the project name

- **WHEN** a project is produced with root directory `/a/bar`
- **THEN** the project is named `bar` and its root module is named `bar`

#### Scenario: Cyclic project dependency rejected

- **WHEN** a solution type emits projects A and B where A depends on B and
  B depends on A
- **THEN** loading that workspace fails validation and the failure surfaces
  through the solution load-error contract

#### Scenario: Module root mirrors the project root

- **WHEN** a project rooted at `/a/bar` is loaded with its single root module
- **THEN** the root module's filesystem root is `/a/bar`, defining its
  enumeration scope
### Requirement: Solution load failure blocks the workspace

If `balabala.solutions.json` cannot be parsed, declares an unknown
`SolutionType`, or a `simple` item's `path` does not exist on disk, the system
SHALL show an error dialog describing the failure and SHALL NOT open the
workspace. The dialog SHALL appear at every load boundary (workspace open
chosen at startup, explicit reload) — the system SHALL NOT fall back to an
empty project list.

#### Scenario: Corrupt solutions file at startup

- **WHEN** the user chooses a workspace at startup whose
  `balabala.solutions.json` contains invalid JSON
- **THEN** an error dialog describes the parse failure and the application
  exits without opening the workspace

#### Scenario: Solution path missing on disk

- **WHEN** a workspace loads and a `simple` item names a directory that does
  not exist
- **THEN** an error dialog describes the missing path and the workspace is
  not opened

#### Scenario: Unknown solution type

- **WHEN** a solutions file contains an item whose `SolutionType` is not in
  the registry
- **THEN** an error dialog describes the unknown type and the workspace is
  not opened
### Requirement: Solution creation via the SolutionConfig tab

A workspace with zero solutions SHALL offer an add-solution action in the
left slot. Activating it SHALL open a SolutionConfig tab in the center slot
with a path input instead of a system file picker. The tab SHALL show
prechecks for the entered path — empty, duplicate, and valid (an existing
directory) — and SHALL enable submission only while they all pass. The tab
SHALL also offer two configuration checkboxes — whether the new solution's
projects register into the asset service, and whether git management is
enabled — both defaulting to checked. Submitting SHALL append a `simple`
solution item for that path carrying the two specified flag values to
`balabala.solutions.json`; the resulting solution row and its project SHALL
appear in the left slot without restarting the application. Closing the tab
without submitting SHALL leave the file and the view unchanged.

#### Scenario: Add solution from empty workspace

- **WHEN** the user activates the add-solution action in an empty workspace,
  enters `/Users/me/code/foo`, and submits with all prechecks passing
- **THEN** `balabala.solutions.json` gains one `simple` item for that path
  and a solution row for `foo` with the project row `foo` beneath it appears
  in the left slot

#### Scenario: Failed precheck blocks submission

- **WHEN** the entered path does not exist as a directory, or duplicates the
  root of an existing solution or project
- **THEN** submission is disabled and the failing precheck is shown in the tab

#### Scenario: Cancelled picker writes nothing

- **WHEN** the user activates the add-solution action, uses the tab's browse
  button, and cancels the system picker
- **THEN** `balabala.solutions.json` is unchanged and no project row appears

#### Scenario: Closing the tab writes nothing

- **WHEN** the user activates the add-solution action and closes the tab
  without submitting
- **THEN** `balabala.solutions.json` is unchanged and no project row appears

#### Scenario: Successful creation closes the tab

- **WHEN** a submission succeeds and its project row appears
- **THEN** the SolutionConfig tab closes itself

#### Scenario: Root outside the workspace is accepted

- **WHEN** the entered path is an existing directory outside the workspace
  directory and all other prechecks pass
- **THEN** submission appends the item like any other valid path

#### Scenario: Default checkboxes preserve enabled behavior

- **WHEN** the user submits without changing either checkbox
- **THEN** the appended item carries both flags enabled, matching the
  behavior of files written before the flags were specified at creation

#### Scenario: Unchecking registration keeps the project out of the asset tree

- **WHEN** the user unchecks 注册到资产树, keeps git 管理 checked, and
  submits with all prechecks passing
- **THEN** the appended item carries registration disabled and git
  management enabled, the solution row and its project row appear in the
  left slot, and no asset-service registration is made for that project
  without restarting the application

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
