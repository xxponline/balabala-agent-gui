# agent-handoff Specification

## Purpose
Lets an agent hand implementation work to another agent through a durable
missive the operator forwards: the handoff tool, the missive it records,
and the forward delivery loop that injects the work into the target.

## Requirements

### Requirement: A handoff_to_implement tool is available in every agent session

A session whose chosen agent template enables `handoff_to_implement` SHALL
expose a `handoff_to_implement` tool carrying a title and a content string (a
flat markdown task description). Its model-visible description SHALL be
minimal: the tool is invoked explicitly by user-authored skills that pair with
project workflows, not through model-directed guidance. A session whose
template disables `handoff_to_implement` SHALL NOT expose it.

#### Scenario: The session declares the tool

- **WHEN** an agent session starts from a template that enables
  `handoff_to_implement`
- **THEN** the model's tool declarations include `handoff_to_implement`
  with title and content parameters and a minimal description

#### Scenario: Disabled template omits the tool

- **WHEN** an agent session starts from a template that disables
  `handoff_to_implement`
- **THEN** the model's tool declarations contain no `handoff_to_implement`
  entry

### Requirement: A handoff call records one missive

A successful call SHALL create exactly one missive: type
`handoff_to_implement`, sender the calling session, recipient the operator,
status `new`, no predecessor, the content stored verbatim as raw text, and
the calling session's project recorded.

#### Scenario: A handoff call records one missive

- **WHEN** a session rooted at a project calls the tool with a title and a
  markdown body
- **THEN** exactly one missive exists carrying that title and body
  verbatim, with the session as sender, the operator as recipient, status
  `new`, no predecessor, type `handoff_to_implement`, and the project
  recorded

#### Scenario: The recorded handoff reaches the panel

- **WHEN** the creation succeeds while the missive panel is open
- **THEN** the new row appears on the active side of the panel without any
  refresh action

#### Scenario: A failed call stores nothing and says why

- **WHEN** the call fails because no workspace is bound, the service is
  unavailable, or the operation times out
- **THEN** no missive is stored and the model receives an error result
  naming the reason

### Requirement: A successful handoff call ends the turn

On a successful call the tool result SHALL name the new missive id and
state that the work has been handed off, and the session SHALL become idle
without generating a further model turn. On a failed call the result SHALL
be an error and the session SHALL NOT end its turn on that account.

#### Scenario: Success idles the session

- **WHEN** the handoff call succeeds
- **THEN** the tool result names the missive id, the session becomes idle,
  and no further model generation starts

#### Scenario: Failure leaves the turn to the model

- **WHEN** the handoff call fails
- **THEN** the model receives an error result and may continue its turn
  normally

### Requirement: Forward delivery requires an idle target

Before injecting, the forward flow SHALL confirm the chosen session is
idle — running and not busy — on fresh evidence, and SHALL NOT queue the
handoff onto a session that is not idle. When the target is not idle, or
idleness cannot be established, the delivery SHALL fail before any record
change.

#### Scenario: A busy target rejects the delivery

- **WHEN** the chosen session became busy after it was listed as available
- **THEN** delivery fails, nothing is recorded, and the handoff missive
  stays `new`

#### Scenario: An unestablishable idleness rejects the delivery

- **WHEN** the idleness probe times out or reports that idleness cannot be
  answered
- **THEN** delivery fails before any record change and the handoff missive
  stays `new`

### Requirement: Forwarding delivers first and records second

After a successful injection of `[交付 <missive-id>]` followed by the
handoff content verbatim into the target session, the forward flow SHALL
record: the handoff missive's recipient SHALL be rewritten to the chosen
session and its status SHALL move `new → PhaseDone`. No successor missive
SHALL be created and the chain SHALL NOT be finalized automatically.

#### Scenario: A successful forward closes the handoff

- **WHEN** the content is injected into the chosen idle session
- **THEN** the handoff missive names that session as recipient, its status
  is `PhaseDone`, and no new missive exists in the chain

#### Scenario: The delivered prompt carries the correlated handoff

- **WHEN** the target session receives the delivered prompt
- **THEN** its message starts with `[交付 <missive-id>]` followed by the
  handoff content verbatim, with no additional preamble

#### Scenario: The chain is left for manual finalization

- **WHEN** a forward succeeds and the operator takes no further action
- **THEN** the handoff missive remains `PhaseDone` and is deleted only
  through manual finalization and deletion like any other chain

### Requirement: A failed forward records nothing

When injection fails or the delivery channel is missing, the forward flow
SHALL record nothing: the handoff missive stays `new` with its recipient
unchanged and remains available for retry.

#### Scenario: A failed injection keeps the handoff retryable

- **WHEN** injecting into the target session fails
- **THEN** no record changes occur, the handoff missive stays `new`, and
  forwarding can be retried

### Requirement: Racing forwards record exactly one handoff

When two forwards of the same handoff race, only one record SHALL be made —
the second record attempt fails with an explicit state-machine error —
while a duplicated injection is tolerated.

#### Scenario: A racing second forward records nothing

- **WHEN** two forwards of the same handoff missive race
- **THEN** only one recipient rewrite and status transition exist, and the
  second record attempt fails with an explicit state-machine error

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
