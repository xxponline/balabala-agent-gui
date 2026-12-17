# Spec Delta

## MODIFIED Requirements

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
  left slot, and no asset-subsystem registration is made for those projects
  without restarting the application
