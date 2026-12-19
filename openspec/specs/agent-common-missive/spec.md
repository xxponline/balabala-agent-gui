# agent-common-missive Specification

## Purpose

Gives an agent session a free-text `common_missive` tool for sending the
operator a common missive, and lets the operator act on a `new` common
missive from the panel by forwarding it to an idle agent or completing it
directly.

## Requirements

### Requirement: A common_missive tool is available when enabled

A session whose agent template enables `common_missive` SHALL expose a
`common_missive` tool carrying a title and a content string (raw markdown
text). Its model-visible description SHALL state that it is used only when
the user explicitly requests creating a CommonMissive, and it SHALL carry no
general prompt snippet or guidelines. A session whose template disables
`common_missive` SHALL NOT expose it.

#### Scenario: The session declares the tool

- **WHEN** an agent session starts from a template that enables
  `common_missive`
- **THEN** the model's tool declarations include `common_missive` with title
  and content parameters and no prompt guidance

#### Scenario: The description restricts use to explicit requests

- **WHEN** the model reads the tool's description
- **THEN** it states the tool is used only when the user explicitly requests
  creating a CommonMissive

#### Scenario: Disabled template omits the tool

- **WHEN** an agent session starts from a template that disables
  `common_missive`
- **THEN** the model's tool declarations contain no `common_missive` entry

### Requirement: A common_missive call records one missive

A successful call SHALL create exactly one missive: type `common`, sender
the calling session, recipient the operator, status `new`, no predecessor,
content stored verbatim as raw text, and the calling session's project
recorded.

#### Scenario: A call records one missive

- **WHEN** a session rooted at a project calls the tool with a title and a
  markdown body
- **THEN** exactly one missive exists carrying that title and body
  verbatim, with the session as sender, the operator as recipient, status
  `new`, no predecessor, type `common`, and the project recorded

#### Scenario: The recorded missive reaches the panel

- **WHEN** the creation succeeds while the missive panel is open
- **THEN** the new row appears on the active side of the panel without any
  refresh action

#### Scenario: A failed call stores nothing and says why

- **WHEN** the call fails because no workspace is bound, the service is
  unavailable, or the operation times out
- **THEN** no missive is stored and the model receives an error result
  naming the reason

### Requirement: A successful common_missive call ends the turn

On a successful call the tool result SHALL name the new missive id and
state that the missive was created for the operator, and the session SHALL
become idle awaiting the operator without generating a further model turn.
On a failed call the result SHALL be an error and the session SHALL NOT end
its turn on that account.

#### Scenario: Success idles the session

- **WHEN** the common_missive call succeeds
- **THEN** the tool result names the missive id, the session becomes idle,
  and no further model generation starts

#### Scenario: Failure leaves the turn to the model

- **WHEN** the common_missive call fails
- **THEN** the model receives an error result and may continue its turn
  normally

### Requirement: A new common missive can be forwarded to an agent

A `new` common missive SHALL be forwardable to an idle agent session of the
project recorded on it. Delivery SHALL require a fresh idle target and SHALL
inject `[交付 <missive-id>]` followed by the raw content verbatim into the
chosen session; recording SHALL follow delivery, rewriting the recipient to
the chosen session and moving the status `new → PhaseDone`, creating no
successor. Any failed forward SHALL record nothing and leave the missive
`new`.

#### Scenario: A forwarded common missive reaches the chosen idle session

- **WHEN** the operator confirms an idle target for a `new` common missive
- **THEN** the target receives a prompt starting with `[交付 <id>]` followed
  by the content verbatim

#### Scenario: A successful forward closes the common missive

- **WHEN** the content is injected into the chosen idle session
- **THEN** the common missive names that session as recipient, its status is
  `PhaseDone`, and no new missive exists in the chain

#### Scenario: A failed forward leaves the common missive retryable

- **WHEN** the chosen target became busy or the injection fails
- **THEN** no record changes, the common missive stays `new` with its
  recipient unchanged, and forwarding can be retried

### Requirement: A new common missive can be completed directly

The operator SHALL be able to complete a `new` common missive directly from
the missive panel's row menu without forwarding it. Activating that action
SHALL submit a complete operation so the missive's status becomes
`PhaseDone`. No completion action SHALL be offered for other missive types or
other statuses.

#### Scenario: Completing a new common row moves it to PhaseDone

- **WHEN** the operator activates the completion action on a `new` common
  missive row
- **THEN** that missive's status becomes `PhaseDone` and it leaves the
  active side for the finished side

#### Scenario: Other rows carry no completion action

- **WHEN** the panel shows `common` rows outside `new` status and rows of
  other types
- **THEN** none of those rows carries the completion action
