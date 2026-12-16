# Spec Delta

## ADDED Requirements

### Requirement: Starting a forward presents valid agents through the dialog module
Activating forward on a handoff missive SHALL resolve the idle sessions of its recorded owning project through the agent service and present the outcome through the dialog module: a level-info notification when none exists, a level-error notification when the query fails or times out, or a single-select dialog listing valid sessions. A missive with no recorded project SHALL be treated as having no valid session.

#### Scenario: No valid session opens an info notification
- **WHEN** the user activates forward while the missive's project holds no idle session
- **THEN** an info-level notification dialog is presented with no feedback, and the missive stays `new`

#### Scenario: Agent query failure opens an error notification
- **WHEN** the agent service is unreachable or the query times out
- **THEN** an error-level notification dialog is presented and the missive stays `new`

#### Scenario: Valid sessions open a single-select dialog
- **WHEN** the missive's project holds two idle sessions with display names `后端重构` and `foo/pi-2`
- **THEN** a single-select dialog is presented with two options showing those display names as visible text and carrying their composite identities as hidden ids

#### Scenario: Missive without a project yields no candidates
- **WHEN** the handoff missive records no project
- **THEN** it is treated as having no valid session and an info-level notification dialog is presented

### Requirement: Repeated forward activation replaces the in-flight dialog
Activating forward again for the same missive SHALL replace any in-flight forward dialog for it.

#### Scenario: Repeated activation replaces the in-flight dialog
- **WHEN** the user activates forward again while a forward dialog for the same missive is still open
- **THEN** the old dialog is withdrawn and a newly resolved dialog is presented

### Requirement: Cancelling or timing out a forward selection changes nothing
A cancel receipt or a timeout of the forward single-select dialog SHALL change nothing: the handoff missive SHALL stay `new` with its recipient unchanged, no content SHALL be injected, and no notice SHALL be recorded.

#### Scenario: Cancelled selection leaves the handoff untouched
- **WHEN** the user cancels the forward single-select dialog
- **THEN** the missive remains `new` with its recipient unchanged and no injection occurs

#### Scenario: Timed-out selection leaves the handoff untouched
- **WHEN** the forward single-select dialog times out with no operator action
- **THEN** the missive remains `new` with its recipient unchanged, no injection occurs, and forward remains available

### Requirement: A confirmed forward re-validates the handoff is still new
On a confirmation receipt carrying a chosen session identity, the forward flow SHALL re-read the handoff missive from the missive service and proceed only when its status is still `new` and its type is `handoff_to_implement`; otherwise it SHALL change nothing — no injection, no recipient rewrite, no status transition, and no notice.

#### Scenario: A missive that is no longer new is not forwarded
- **WHEN** the operator confirms a selected target but the handoff missive has meanwhile left `new`
- **THEN** nothing is injected and the missive's recipient and status are unchanged

#### Scenario: Confirmation proceeds when the missive is still new
- **WHEN** the operator confirms a selected target and a fresh read shows the handoff missive is still `new`
- **THEN** the flow proceeds to re-validate the target and deliver the handoff

### Requirement: An invalid target changes nothing
At delivery time the chosen session SHALL be re-validated: present in the fresh session projection, not exited, running and not busy, answering that it is idle, with an available injection channel whose injection succeeds. When the target is invalid or injection fails, the forward SHALL change nothing — no content injected, the handoff missive keeps `new` with its recipient unchanged, and no user-facing notice is recorded; only the failure is logged.

#### Scenario: Target exited between selection and delivery
- **WHEN** the chosen session exited after it was listed as available
- **THEN** no content is injected, the handoff missive stays `new` with its recipient unchanged, and no notice is shown

#### Scenario: Target became busy before delivery
- **WHEN** the chosen session became busy after confirmation
- **THEN** no content is injected and the handoff missive stays `new` with its recipient unchanged

#### Scenario: Target idleness cannot be established
- **WHEN** the idleness probe times out or reports that idleness cannot be answered
- **THEN** no content is injected and the handoff missive stays `new` with its recipient unchanged

#### Scenario: Injection fails
- **WHEN** the injection channel is missing or delivering the prompt fails
- **THEN** no record change occurs and the handoff missive stays `new` with its recipient unchanged

## REMOVED Requirements

### Requirement: A dead target still records with an undelivered notice
**Reason**: The forward flow now re-validates the target at delivery time and an invalid target must change nothing; a dead or unknown session no longer records the handoff and no undelivered notice is surfaced.

**Migration**: A handoff whose chosen target is no longer valid stays `new` with its recipient unchanged and can be forwarded again through the same dialog flow. Remove the undelivered-notice path.
