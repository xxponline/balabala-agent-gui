# Spec Delta

## MODIFIED Requirements

### Requirement: Solution configuration file

A workspace SHALL carry its solution configuration in `balabala.solutions.json`
in the workspace directory: a JSON array of solution items, each declaring a
`SolutionType`. Each item SHALL carry a `name` identifying the solution and a
list of project paths — one project per path — plus two configuration flags:
whether its projects register into the asset service, and whether git
management is enabled for it. A missing flag SHALL default to enabled, so
files written before the flags existed load with unchanged behavior. A legacy
item carrying a singular `path` SHALL load as an item with that single project
path, and a legacy item without `name` SHALL derive it from its first path's
last segment. Saves SHALL write the current shape — `name` and the path list —
so legacy files converge on the next write. The file SHALL be created (empty
array) together with the workspace marker; a workspace without the file SHALL
load as a valid workspace with zero projects.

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

#### Scenario: Legacy singular path loads as one project path

- **WHEN** a solutions file predates the path list and an item declares a
  singular `path: "/Users/me/code/foo"`
- **THEN** the item loads with exactly one project path, `/Users/me/code/foo`,
  and the model contains exactly one project for it

#### Scenario: Legacy item without a name derives it

- **WHEN** an item declares no `name` and its first project path ends in `foo`
- **THEN** the solution loads with the name `foo`

#### Scenario: Save rewrites legacy items in the current shape

- **WHEN** a configuration change is saved to a workspace whose file holds
  legacy items
- **THEN** the persisted items carry `name` and a path list, and the projects
  they resolve to are unchanged

### Requirement: Solution type registry resolves items to projects

Each solution item's `SolutionType` SHALL resolve through a registry of
solution implementations; v1 SHALL ship exactly one type, `simple`, whose item
carries a solution `name` and one filesystem path per project, and SHALL
produce one project per listed path — each rooted at that path with a single
root module named after the project.

#### Scenario: SimpleSolution item produces one project

- **WHEN** the solutions file contains one `simple` item with
  `paths: ["/Users/me/code/foo"]`
- **THEN** the model contains exactly one project rooted at
  `/Users/me/code/foo` whose root module is named `foo`

#### Scenario: Two simple items produce two projects

- **WHEN** the solutions file contains two `simple` items whose path lists
  are disjoint and each lists one path
- **THEN** the model contains exactly two projects, one per item

#### Scenario: SimpleSolution item produces one project per path

- **WHEN** the solutions file contains one `simple` item with
  `paths: ["/Users/me/code/foo", "/Users/me/code/bar"]`
- **THEN** the model contains exactly two projects, rooted at
  `/Users/me/code/foo` and `/Users/me/code/bar`, with root modules named
  `foo` and `bar`

#### Scenario: Project count follows paths across items

- **WHEN** the solutions file contains two `simple` items whose path lists
  are disjoint
- **THEN** the model contains one project per listed path across both items

### Requirement: Project and module structure shape

A project's identity SHALL be its root directory path; its name SHALL be a
display label derived from the root's last segment and MAY repeat across
projects. Each project SHALL have exactly one root module named after the
project and rooted at the project's root directory. Every module SHALL carry
the filesystem root that defines the assets it enumerates, and MAY gain child
modules as solutions emit them. Project dependencies and module references
SHALL form a DAG; cyclic output SHALL be rejected once solution types can
emit dependency edges or module references — a `simple` solution's projects
form a flat parallel set and SHALL NOT gain dependency edges from this
structure.

#### Scenario: Root module shares the project name

- **WHEN** a project is produced with root directory `/a/bar`
- **THEN** the project is named `bar` and its root module is named `bar`

#### Scenario: Repeated display names are distinct projects

- **WHEN** projects rooted at `/a/foo` and `/b/foo` both load
- **THEN** both appear as separate projects named `foo`, distinguished by
  their root paths, and neither shadows the other's identity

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
`SolutionType`, any of a `simple` item's project paths does not exist on disk,
or two items share a `name` or a project path, the system SHALL show an error
dialog describing the failure and SHALL NOT open the workspace. The dialog
SHALL appear at every load boundary (workspace open chosen at startup,
explicit reload) — the system SHALL NOT fall back to an empty project list.

#### Scenario: Corrupt solutions file at startup

- **WHEN** the user chooses a workspace at startup whose
  `balabala.solutions.json` contains invalid JSON
- **THEN** an error dialog describes the parse failure and the application
  exits without opening the workspace

#### Scenario: Solution path missing on disk

- **WHEN** a workspace loads and one of a `simple` item's project paths names
  a directory that does not exist
- **THEN** an error dialog describes the missing path and the workspace is
  not opened

#### Scenario: Unknown solution type

- **WHEN** a solutions file contains an item whose `SolutionType` is not in
  the registry
- **THEN** an error dialog describes the unknown type and the workspace is
  not opened

#### Scenario: Duplicate solution names rejected

- **WHEN** a solutions file contains two items sharing one `name`
- **THEN** an error dialog names the duplicate and the workspace is not
  opened

#### Scenario: Duplicate project paths rejected

- **WHEN** a solutions file lists the same project path in two positions
  (within one item's path list or across items)
- **THEN** an error dialog names the duplicate path and the workspace is not
  opened

### Requirement: Solution creation via the SolutionConfig tab

A workspace with zero solutions SHALL offer an add-solution action in the
left slot. Activating it SHALL open a SolutionConfig tab in the center slot
with a name input and a path-list editor — one row per project path, with an
affordance to add rows — instead of a system file picker. Each path row SHALL
show prechecks for its entered path — empty, duplicate (within the item and
against any existing solution or project root), and valid (an existing
directory) — and the name input SHALL show prechecks for an empty or
duplicated name; submission SHALL be enabled only while all pass. The tab
SHALL also offer two configuration checkboxes — whether the new solution's
projects register into the asset service, and whether git management is
enabled — both defaulting to checked. Submitting SHALL append a `simple`
solution item carrying the name, the project paths in row order, and the two
specified flag values to `balabala.solutions.json`; the resulting solution
row and its project rows SHALL appear in the left slot without restarting the
application. Closing the tab without submitting SHALL leave the file and the
view unchanged.

#### Scenario: Add solution from empty workspace

- **WHEN** the user activates the add-solution action in an empty workspace,
  names the solution `foo`, enters `/Users/me/code/foo`, and submits with all
  prechecks passing
- **THEN** `balabala.solutions.json` gains one `simple` item named `foo` for
  that path and a solution row `foo · simple` with the project row `foo`
  beneath it appears in the left slot

#### Scenario: Multiple paths create multiple project rows

- **WHEN** the user names the solution `web`, adds path rows
  `/Users/me/code/ui` and `/Users/me/code/ui-kit`, and submits
- **THEN** one solution row `web · simple` appears with the project rows
  `ui` and `ui-kit` beneath it, in the row order entered

#### Scenario: Failed precheck blocks submission

- **WHEN** the entered name is empty or duplicates an existing solution
  name, or a path row does not exist as a directory, or duplicates the root
  of an existing solution or project
- **THEN** submission is disabled and the failing precheck is shown in the
  tab

#### Scenario: Cancelled picker writes nothing

- **WHEN** the user activates the add-solution action, uses a path row's
  browse button, and cancels the system picker
- **THEN** `balabala.solutions.json` is unchanged and no project row appears

#### Scenario: Closing the tab writes nothing

- **WHEN** the user activates the add-solution action and closes the tab
  without submitting
- **THEN** `balabala.solutions.json` is unchanged and no project row appears

#### Scenario: Successful creation closes the tab

- **WHEN** a submission succeeds and its project rows appear
- **THEN** the SolutionConfig tab closes itself

#### Scenario: Root outside the workspace is accepted

- **WHEN** a path row names an existing directory outside the workspace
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
  management enabled, the solution row and its project rows appear in the
  left slot, and no asset-service registration is made for those projects
  without restarting the application

### Requirement: Solution configuration edited through the SolutionConfig tab

Activating a solution row's configuration entry SHALL open a SolutionConfig tab
showing that solution's current configuration, read from the service rather than
remembered by the tab. The tab SHALL offer the same two settings as the
creation form plus the project-path list, whose rows can be added and removed
with the creation form's per-row prechecks. It SHALL submit both settings and
the full path list in one operation, enabled only while the form differs from
the service's values, and SHALL stay open after submitting. A rejected
submission leaves the stored configuration unchanged and names the operation.

#### Scenario: Same two settings as the creation form

- **WHEN** a solution's configuration tab is opened
- **THEN** it offers 注册到资产树 and git 管理, the two settings the
  creation form collects, under the same wording

#### Scenario: Tab opens prefilled with current values

- **WHEN** the user opens the configuration tab for a solution whose
  registration is enabled and whose git management is disabled
- **THEN** the form shows registration checked and git management unchecked
  before any edit, and submission is disabled while nothing differs

#### Scenario: Path list opens prefilled and editable

- **WHEN** the user opens the configuration tab for a solution with two
  project paths
- **THEN** the form lists both paths in their stored order with a remove
  affordance per row and an affordance to add a row, and submission is
  disabled while the list matches the stored paths

#### Scenario: Adding a path adds a project after submission

- **WHEN** the user adds a path row `/Users/me/code/ui-kit` and submits
- **THEN** one configuration operation carries the full three-path list and
  the persisted item ends up carrying it, with the new project row appearing
  under the solution

#### Scenario: Removing a path removes its project after submission

- **WHEN** the user removes a path row from a two-path solution and submits
- **THEN** the persisted item carries only the remaining path and its project
  row is the only one left under the solution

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

## REMOVED Requirements

### Requirement: Solution path is an identity, not an editable field

**Reason**: Superseded — the solution's identity is its `name`, so paths are
editable membership rather than identity, and the read-only rule no longer
applies.

**Migration**: Path membership is edited through the configuration tab's
path list, subject to the session gate (see workspace-service). Renaming a
solution — changing its `name` — remains out of scope and stays logged in
`Docs/pending-decisions.md` (§ solution 重命名/移动), narrowed to the name
field.
