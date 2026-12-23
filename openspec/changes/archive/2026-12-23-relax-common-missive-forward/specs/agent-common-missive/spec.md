# Spec Delta

## MODIFIED Requirements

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

## ADDED Requirements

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
