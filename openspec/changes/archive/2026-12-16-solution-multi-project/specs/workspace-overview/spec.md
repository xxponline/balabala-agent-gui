# Spec Delta

## MODIFIED Requirements

### Requirement: Solution rows group their projects

Each solution SHALL render as a row above its projects in the
solution-overview, and rows SHALL be ordered by their position in the
solution configuration. Within a solution, project rows SHALL follow the
order of the solution's path list.

#### Scenario: Solution row sits above its project

- **WHEN** the workspace has one `simple` solution at `/Users/me/code/foo`
  resolving to project `foo`
- **THEN** a solution row renders directly above the project row `foo`

#### Scenario: Multiple solutions order by configuration

- **WHEN** the solutions file lists two solutions
- **THEN** their rows appear in the same order as the file lists them

#### Scenario: Projects follow the path list order

- **WHEN** a solution lists its project paths in the order `ui`, `ui-kit`,
  `api`
- **THEN** its project rows render in that same order beneath the solution
  row

### Requirement: Solution row identity and label

A solution row SHALL be labelled with the solution's name and its type
marker — `name · simple` — and its identity SHALL be the solution's name in
a namespace distinct from any path-based row identity, so a solution and its
projects never collide as tree entries. A solution and a project may carry
the same display text without colliding.

#### Scenario: Type marker distinguishes the twin rows

- **WHEN** a solution named `web` with projects `ui` and `ui-kit` is
  rendered
- **THEN** the solution row's label `web · simple` carries a type marker the
  project rows do not, while the project rows read `ui` and `ui-kit`

#### Scenario: Label carries the solution name

- **WHEN** a `simple` solution named `web` resolving to projects `ui` and
  `ui-kit` is rendered
- **THEN** the solution row's label is derived from `web`, not from any of
  the project paths

#### Scenario: Solution and project rows are distinct entries

- **WHEN** a solution named `foo` and its project `foo` are both rendered
- **THEN** they occupy separate rows with distinct identities, and neither
  shadows the other's selection, expansion, or menu
