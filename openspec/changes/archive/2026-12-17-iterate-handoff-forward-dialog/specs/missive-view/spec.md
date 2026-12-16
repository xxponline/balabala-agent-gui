# Spec Delta

## ADDED Requirements

### Requirement: The forward entry requests a forward from the missive domain
Activating `转发` SHALL submit a forward request naming that missive to the missive domain. The view SHALL NOT query agents, list candidates, or present any in-panel selection popup; any selection or notification dialog SHALL be presented by the dialog module overlay. The view SHALL NOT deliver or record by itself; the resulting row state arrives through the published snapshots.

#### Scenario: Activation submits one forward request
- **WHEN** the user activates `转发` on a `handoff_to_implement` row in `new`
- **THEN** one forward request naming that missive is submitted and no in-panel popup is opened

#### Scenario: No candidate list in the panel
- **WHEN** the user activates `转发` while the project holds two idle sessions
- **THEN** the panel itself lists no candidates and offers no session-creation entry

#### Scenario: A failed or cancelled forward leaves the row forwardable
- **WHEN** a requested forward ends without delivery
- **THEN** the row still shows the handoff in `new` and `转发` remains available for retry

## REMOVED Requirements

### Requirement: The forward entry opens an agent selection
**Reason**: The in-panel candidate popup is replaced by dialog-module dialogs (a notification when no valid session exists, a single-select dialog when sessions exist) presented as the shared overlay; the panel no longer queries or lists candidates.

**Migration**: The forward entry only submits a forward request to the missive domain, which queries the agent service and opens the appropriate dialog. Operators pick the target in the single-select dialog instead of the panel popup.

### Requirement: Selecting a candidate submits the forward
**Reason**: Candidate selection moves from the panel popup to the dialog-module single-select dialog; the missive domain handles the confirm receipt and the forward pipeline.

**Migration**: Confirming the single-select dialog dispatches the forward inside the missive domain. Cancelling or timing out leaves the handoff `new` and `转发` available.
