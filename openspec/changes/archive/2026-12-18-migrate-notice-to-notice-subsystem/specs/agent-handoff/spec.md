# Spec Delta

## MODIFIED Requirements

### Requirement: Starting a forward presents valid agents through the dialog module
Activating forward on a handoff missive SHALL resolve the idle sessions of its recorded owning project through the agent service and present the outcome: the two notification outcomes — no valid session exists, and the query fails or times out — SHALL be presented as transient notices through the notice module, while a valid candidate list SHALL be presented as a single-select dialog through the dialog module. A missive with no recorded project SHALL be treated as having no valid session.

#### Scenario: No valid session opens an info notification
- **WHEN** the user activates forward while the missive's project holds no idle session
- **THEN** an info-level notice is presented in the notice module's bottom-right stack with no feedback, and the missive stays `new`

#### Scenario: Agent query failure opens an error notification
- **WHEN** the agent service is unreachable or the query times out
- **THEN** an error-level notice is presented in the notice module, and the missive stays `new`

#### Scenario: Valid sessions open a single-select dialog
- **WHEN** the missive's project holds two idle sessions with display names `后端重构` and `foo/pi-2`
- **THEN** a single-select dialog is presented through the dialog module with two options showing those display names as visible text and carrying their composite identities as hidden ids

#### Scenario: Missive without a project yields no candidates
- **WHEN** the handoff missive records no project
- **THEN** it is treated as having no valid session and an info-level notice is presented in the notice module

### Requirement: Repeated forward activation replaces the in-flight dialog
Activating forward again for the same missive SHALL replace any in-flight forward single-select dialog for it. Transient notices from an earlier activation SHALL NOT be withdrawn by a later activation: the notice module holds no per-missive bookkeeping, so a prior notice remains until it expires or is clicked.

#### Scenario: Repeated activation replaces the in-flight dialog
- **WHEN** the user activates forward again while a forward dialog for the same missive is still open
- **THEN** the old dialog is withdrawn and a newly resolved dialog is presented

#### Scenario: Repeated activation leaves a prior notice on screen
- **WHEN** the user activates forward again while a notice from the previous activation is still shown in the notice module
- **THEN** the prior notice remains until it expires or is clicked, and the new outcome is presented alongside it
