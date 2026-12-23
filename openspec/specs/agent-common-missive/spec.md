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

A `new` common missive SHALL be forwardable to any idle agent session,
regardless of its recorded project or even with none recorded. Delivery SHALL
require a fresh idle target and SHALL inject `[交付 <missive-id>]` followed by
the raw content verbatim; recording SHALL follow delivery, rewriting the
recipient to the chosen session and moving the status `new → PhaseDone`,
creating no successor. Any failed forward SHALL record nothing and leave the
missive `new`.

#### Scenario: A forwarded common missive reaches the chosen idle session

- **WHEN** the operator confirms an idle target for a `new` common missive
- **THEN** the target receives a prompt starting with `[交付 <id>]` followed
  by the content verbatim

#### Scenario: A common missive forwards to an agent of another project

- **WHEN** the operator confirms an idle agent belonging to a project other
  than the one recorded on a `new` common missive
- **THEN** that agent receives the prompt and the common missive records it
  as recipient with status `PhaseDone`

#### Scenario: A successful forward closes the common missive

- **WHEN** the content is injected into the chosen idle session
- **THEN** the common missive names that session as recipient, its status is
  `PhaseDone`, and no new missive exists in the chain

#### Scenario: A failed forward leaves the common missive retryable

- **WHEN** the chosen target became busy or the injection fails
- **THEN** no record changes, the common missive stays `new` with its
  recipient unchanged, and forwarding can be retried

### Requirement: Common forward candidates span all projects

Activating forward on a `new` common missive SHALL resolve every idle agent
session across all projects through the agent service, whether or not the
missive records a project. When no idle agent exists anywhere, an info-level
notice SHALL be presented stating that no idle session is available, without
attributing it to a project.

#### Scenario: Candidates include other projects

- **WHEN** the user activates forward on a `new` common missive while idle
  agents exist in several projects
- **THEN** the single-select dialog lists every idle agent, including those
  outside the missive's recorded project

#### Scenario: A common missive with no project still lists all idle agents

- **WHEN** the user activates forward on a `new` common missive that records
  no project
- **THEN** the idle agents of all projects are listed and no project-missing
  notice is presented

#### Scenario: No idle agent anywhere yields a project-neutral notice

- **WHEN** the user activates forward on a `new` common missive and no idle
  agent exists in any project
- **THEN** an info-level notice states that no idle session is available and
  the missive stays `new`

### Requirement: Common forward candidates mark and order other-project agents

When the missive records a project, each candidate option SHALL show only the
display name for an agent of that project and SHALL show the display name
followed by the agent's project path for an agent of another project.
Same-project candidates SHALL appear before other-project candidates,
preserving the agent list order within each group. A missive with no recorded
project SHALL show every candidate with only its display name in the original
order.

#### Scenario: Other-project candidates are extended and ordered last

- **WHEN** a `new` common missive records project A and idle candidates
  include agents from project A and project B
- **THEN** project A's options show plain display names and appear first,
  project B's options show the display name with project B's path appended
  and appear after, and original order is preserved within each group

#### Scenario: No recorded project leaves labels and order untouched

- **WHEN** a `new` common missive records no project
- **THEN** every option shows only the display name and options keep the
  original list order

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
