# detail-content Specification

## Purpose

Owns detail object content: which objects the domain claims and opens —
files and missive chains —, long-term content held in the domain model rather
than in views or the backing services, the load/dirty/failed lifecycle, the
external-change chrome, and the three read-only viewers (text, markdown, and
missive chain) with the text/markdown mode toggle.

## Requirements

### Requirement: Content data lives in the domain model

The detail content domain SHALL hold each opened object's content long-term in
its view-model after a successful fetch — a file's text or a missive chain.
Views SHALL render only from domain-held content and SHALL NOT read storage
themselves. When a tab closes, the domain SHALL drop that object's content.

#### Scenario: Views render domain-held content

- **WHEN** a file's content has been delivered and its view renders
- **THEN** the view displays exactly the domain-held content and no
  storage read occurs during rendering

#### Scenario: Content is dropped on close

- **WHEN** a tab is closed and later reopened
- **THEN** the content shown is a fresh fetch, not a retained copy

### Requirement: The domain claims open intents and dispatches by file type

The domain SHALL accept open intents for files whose extension is `rs`,
`lua`, or `md`, and SHALL dispatch `md` files to the markdown viewer and
`rs`/`lua` files to the text viewer. An intent for any other path SHALL
cause no visible change: no tab, no read, no state change.

#### Scenario: Unclaimed object opens nothing

- **WHEN** an open intent is submitted for a directory or a file whose
  extension is not `rs`, `lua`, or `md`
- **THEN** no tab opens, no file read starts, and no existing tab changes

#### Scenario: rs and lua open the text viewer

- **WHEN** an open intent is submitted for `/a/proj/src/main.rs` or
  `/a/proj/net.lua`
- **THEN** a read-only text viewer tab titled with the file's name opens
  with that file's syntax highlighting

#### Scenario: md opens the markdown viewer

- **WHEN** an open intent is submitted for `/a/proj/README.md`
- **THEN** a read-only markdown viewer tab titled with the file's name
  opens in rendered mode

### Requirement: The tab opens before content arrives

On accepting an open intent the domain SHALL open the tab immediately,
without waiting for the content fetch (file read or chain request). The view
SHALL show a loading state with fetch progress until content arrives, then
replace it with the content. An open intent for a path already loading or
open SHALL NOT start a second read.

#### Scenario: Slow read shows progress then content

- **WHEN** a large file is opened and the read takes noticeable time
- **THEN** the tab is visible immediately showing a loading indicator with
  progress, and the content replaces it when the read completes

#### Scenario: Repeated intent during load is deduplicated

- **WHEN** an open intent is submitted for a path that is already loading
- **THEN** no second read starts and the existing tab is selected

#### Scenario: The chain tab opens before the chain arrives

- **WHEN** a missive open intent is accepted and the chain request takes
  noticeable time
- **THEN** the chain tab is visible immediately showing a loading state, and
  the chain replaces it when the reply arrives

### Requirement: Read failures are visible as an error state

When a fetch fails or validation rejects the object (missing, unreadable, or
not text), the domain SHALL show an error state in the open tab naming the
reason. A failed fetch SHALL NOT be presented as empty content.

#### Scenario: Unreadable file shows the reason

- **WHEN** an open intent is accepted for a file that cannot be read
  (for example, permission denied)
- **THEN** the tab displays an error state naming the failure reason
  instead of an empty viewer

#### Scenario: A failed chain request shows the reason

- **WHEN** a chain request fails (unknown missive id, no bound workspace, or
  timeout)
- **THEN** the chain tab displays an error state naming the failure reason
  instead of an empty viewer

### Requirement: External change shows a persistent reload chrome

When a watched file changes on disk, the view SHALL show a chrome bar
stating the file has changed on disk with a single reload control. The
chrome SHALL remain visible until the user reloads: there SHALL be no
ignore control and no automatic reload. Repeated changes while the chrome
is shown SHALL keep it shown without stacking.

#### Scenario: Disk change lights the chrome

- **WHEN** the file on disk is modified after being opened
- **THEN** a chrome bar appears above the content offering reload and
  stays until the user acts

#### Scenario: No automatic reload

- **WHEN** the chrome bar is shown and the user does nothing
- **THEN** the displayed content stays at the version read at open time

#### Scenario: Repeated changes keep one chrome bar

- **WHEN** the file changes several times while the chrome bar is shown
- **THEN** exactly one chrome bar remains visible

### Requirement: Reload replaces content with a fresh read

Activating reload SHALL put the entry back into the loading state and start
a fresh read. On success the new content replaces the old and the chrome
bar clears; on failure the error state shows the reason.

#### Scenario: Reload picks up the new content

- **WHEN** the user activates reload after a disk change
- **THEN** the loading state shows briefly, the newly read content is
  displayed, and the chrome bar disappears

#### Scenario: Reload failure shows the error

- **WHEN** the file was deleted on disk and the user activates reload
- **THEN** the tab shows the error state naming the failure reason

### Requirement: Closing the tab ends watching and drops content

When a tab closes, the domain SHALL promptly stop change watching for that
object where it applies, cancel any in-flight fetch, and drop its held
content. A later reopen SHALL start a fresh open with a fresh fetch (and a
fresh watch where it applies). A fetch reply arriving after its tab closed
SHALL be discarded without reviving state.

#### Scenario: Close stops the watch

- **WHEN** an open watched file's tab is closed
- **THEN** change notifications for that file cease and the domain stops
  holding its content

#### Scenario: Reopen watches again

- **WHEN** the same file is reopened after its tab was closed
- **THEN** a fresh read runs and external changes light the chrome again

#### Scenario: A late chain reply is discarded

- **WHEN** a chain reply arrives after its tab was closed
- **THEN** no state is revived and no tab reopens

### Requirement: The markdown viewer toggles rendered and source in place

The markdown viewer SHALL offer a single toggle control that switches
between rendered mode and source mode (raw markdown with syntax
highlighting). Toggling SHALL replace the visible representation in place
without reopening the tab, and the mode SHALL NOT persist across close and
reopen: reopened files start rendered. Neither mode SHALL permit modifying
the buffer or saving.

#### Scenario: Toggle switches representation in place

- **WHEN** the user activates the toggle on an open markdown tab
- **THEN** the view switches between rendered and source in place, the tab
  keeps its position and remains active

#### Scenario: Reopen resets to rendered

- **WHEN** a markdown tab is toggled to source, closed, and the file is
  reopened
- **THEN** the new tab shows rendered mode

#### Scenario: Text tabs have no toggle

- **WHEN** the user looks at a `rs`/`lua` text viewer tab
- **THEN** no markdown toggle control is shown

### Requirement: All viewers are read-only

The text viewer, the markdown viewer, and the missive chain viewer SHALL
display content read-only: typed characters SHALL NOT modify the displayed
content, and there SHALL be no save affordance for editing it. The chain
viewer's answer inputs (the bottom answer box and the question form's
answer fields) are action surfaces, not editors: typing in them SHALL NOT
modify the displayed chain or any displayed record, and submitting SHALL
record a new answer rather than edit any displayed record.

#### Scenario: Typing does not modify

- **WHEN** the user types printable characters while a viewer tab is active
- **THEN** the displayed content is unchanged

#### Scenario: Typing in the chain viewer does not modify

- **WHEN** the user types printable characters while a chain tab is active
- **THEN** the held chain and its displayed content are unchanged

### Requirement: Missive chain opens are claimed and dispatched to the chain viewer

The domain SHALL accept open intents naming a missive id and SHALL dispatch
them to the read-only missive chain viewer. The intent SHALL NOT start any
file read or change watching, and SHALL NOT affect the file-type claim gate.

#### Scenario: A missive intent opens the chain viewer

- **WHEN** an open intent naming a missive id is accepted
- **THEN** a chain tab opens with the missive chain viewer and no file read
  or change watch starts

#### Scenario: File claiming is unaffected

- **WHEN** missive open intents and file open intents are interleaved
- **THEN** each dispatches to its own viewer family and neither claims the
  other's objects

### Requirement: One chain is shown in one tab with a selection cursor

A chain tab SHALL be identified by the anchor missive id of the intent that
first opened it, and that identity SHALL NOT change when the chain loads.
When an open intent names a missive whose chain is already loaded in an open
chain tab, the domain SHALL NOT open a second tab: it SHALL activate that tab
and move its selection cursor to the named missive.

#### Scenario: Clicking another node of an open chain selects it

- **WHEN** an open intent names a missive whose chain is already loaded in an
  open chain tab
- **THEN** that tab is activated, its selection cursor moves to the named
  missive, and no second tab opens

#### Scenario: Repeated intent for the same missive selects the tab

- **WHEN** an open intent names a missive that is already loading or open as
  a chain tab anchor
- **THEN** no second chain request starts and the existing tab is selected

#### Scenario: Intents racing an in-flight load open separate tabs

- **WHEN** a chain load is in flight and an open intent names a different
  missive whose membership in that chain is not yet known
- **THEN** a separate chain tab opens for it and no merge of the two tabs is
  attempted

### Requirement: The chain is held as a doubly-navigable structure with a selection cursor

The domain SHALL hold each loaded chain as its complete node sequence ordered
from chain head to tail, with every node reachable in both directions from its
neighbors (predecessor and successor positions), plus a selection cursor
initialized to the named missive. All members SHALL be held regardless of
their status or view side.

#### Scenario: Chain lands in order with the cursor at the requested node

- **WHEN** the chain for missive #5 arrives and its head is #3
- **THEN** the held chain is the ordered sequence #3, #4, #5 and the
  selection cursor is at #5

#### Scenario: Neighbors are reachable in both directions

- **WHEN** the selection cursor is at a middle node of a held chain
- **THEN** its predecessor position and its successor position are both
  derivable from the held chain

### Requirement: The chain viewer offers an answer box for an unanswered question

While the opened chain holds a missive in `new`, the chain viewer SHALL
render an answering surface for it branching by the missive's type: for
`ask_questions` the structured question form, for `common` a bottom answer
box with a submit control, and for `handoff_to_implement` no answering
surface — its action surface is the missive panel's forward entry. When the
chain holds no missive in `new`, no answering surface SHALL be shown.
Submitting SHALL dispatch the answer with the unanswered missive's id for
recording and delivery and SHALL leave the held chain unchanged; the
viewer SHALL NOT record or deliver by itself.

#### Scenario: An unanswered question gets an answer box

- **WHEN** a chain tab is open for a chain whose unanswered `common`
  question is in `new`
- **THEN** a bottom answer box with a submit control is rendered below the
  chain

#### Scenario: An unanswered ask_questions missive gets the question form

- **WHEN** a chain tab is open for a chain whose unanswered `ask_questions`
  missive is in `new`
- **THEN** the question form is rendered in that member's rendering branch
  and no bottom answer box is rendered

#### Scenario: An unanswered handoff gets no answer box

- **WHEN** a chain tab is open for a chain whose unanswered
  `handoff_to_implement` missive is in `new`
- **THEN** no answering surface is rendered in the chain tab

#### Scenario: An answered chain has no answer box

- **WHEN** the chain holds no missive in `new`
- **THEN** no answering surface is rendered in the chain tab

### Requirement: Answer submission is single-flight

While an answer submission is in flight, the submit control SHALL stay
disabled and a further activation SHALL dispatch nothing; the control
SHALL return to its ready state when the outcome lands.

#### Scenario: Submission is single-flight

- **WHEN** a submission is in flight and the user activates submit again
- **THEN** no second dispatch occurs and the control stays disabled until
  the outcome lands

### Requirement: A successful answer refreshes the chain

After a submission is reported successful, the domain SHALL fetch the chain
fresh so the recorded answer member appears with its recorded fields, and
the answering surface SHALL be gone because the question is no longer `new`.
After a failed submission the tab SHALL show an error naming the reason and
keep the answering surface with its entered text so the answer can be
retried.

#### Scenario: The recorded answer appears

- **WHEN** an answer submission succeeds
- **THEN** the chain tab shows the freshly fetched chain including the
  answer member with its recorded fields, and no answering surface remains

#### Scenario: A failed submission keeps the answer for retry

- **WHEN** an answer submission fails
- **THEN** the tab shows an error naming the reason, the answering surface
  keeps its entered text, and the question is still displayed as unanswered

### Requirement: Chain members render through type-specific branches

The chain viewer SHALL render each chain member through a rendering branch
selected by the member's type: `ask_questions`, `ack_questions`, and
`common` each have their own branch, and any member whose type has no
dedicated branch SHALL render through the `common` branch, which shows the
raw text body as markdown. Members with unparsable typed content SHALL also
render through the `common` branch instead of failing.

#### Scenario: An ask_questions member renders its question form

- **WHEN** a chain member has type `ask_questions`
- **THEN** that member renders through the question form branch

#### Scenario: An ack_questions member renders its reconciliation text

- **WHEN** a chain member has type `ack_questions`
- **THEN** its flat question/answer text is rendered as markdown

#### Scenario: A common member renders as markdown

- **WHEN** a chain member has type `common` or carries older untyped data
- **THEN** its raw text body is rendered as markdown

#### Scenario: Unparsable typed content falls back to the common branch

- **WHEN** a typed member's content fails its type's schema at render time
- **THEN** the member renders through the `common` branch showing the raw
  content text, and no error state is shown

### Requirement: Chain members are visually separated

The chain viewer SHALL place a visible divider between consecutive rendered
chain members so each member's block is distinguishable from the next.

#### Scenario: Consecutive members are separated

- **WHEN** a chain of three members is rendered
- **THEN** a divider is visible between the first and second members and
  between the second and third members

### Requirement: The question form renders one answer group per question

For an `ask_questions` member, its branch SHALL render the shared context
once (when present) before the items, then per question item: the index and
title on one line, the item body in multi-line rendered form, one
single-choice preset per suggestion, and a multi-line answer field. The
answer field is the single source of truth: activating a preset SHALL
replace the field's text with that suggestion's text, and editing the field
afterwards SHALL stand as the answer regardless of presets.

#### Scenario: The shared context renders once above the items

- **WHEN** the payload carries a shared context and multiple question items
- **THEN** the context is rendered once before the first item and is not
  repeated inside any item

#### Scenario: Activating a preset fills the answer field

- **WHEN** the user activates a suggestion preset
- **THEN** that question's answer field text becomes the suggestion's text

#### Scenario: Edited field text stands as the answer

- **WHEN** the user edits an answer field after activating a preset
- **THEN** the edited text is the submitted answer for that question

### Requirement: The question form submits a complete answer set

Activating submit on the question form SHALL first verify every question
item's answer field is non-empty; if any is empty, nothing SHALL be
dispatched and the form SHALL name the questions lacking an answer. When
all are non-empty, the form SHALL dispatch one answer text that is a flat
reconciliation of the items in order: each item's index and title followed
by its answer field's text; the shared context SHALL NOT be included.

#### Scenario: A complete form dispatches the reconciliation

- **WHEN** every answer field is non-empty and the user activates submit
- **THEN** one answer is dispatched whose text lists each question's index
  and title with its answer text, and no shared context

#### Scenario: An empty field blocks submission and is named

- **WHEN** one answer field is empty and the user activates submit
- **THEN** no answer is dispatched and the form names that question as
  lacking an answer

#### Scenario: Preset-filled fields count as answered

- **WHEN** every answer field was filled by activating a preset and the
  user activates submit
- **THEN** the submission proceeds as a complete form

### Requirement: Chain content beyond the pane height is scrollable

When the rendered chain body — members, dividers, and the answering
surface — is taller than the chain viewer pane, the chain viewer SHALL
make it vertically scrollable so any part of it, including the tail
answering surface, can be brought into view. Scrolling SHALL only
change the visible portion: the displayed content and the behavior of
visible members and the answering surface are unchanged. Loading and
error pages SHALL not become scroll regions.

#### Scenario: A long chain scrolls to its tail

- **WHEN** a chain renders taller than the chain viewer pane
- **THEN** the chain body scrolls vertically and the last member and the
  chain-tail answering surface can be brought into view

#### Scenario: A fitting chain displays in full

- **WHEN** the rendered chain fits within the pane height
- **THEN** the whole chain including the answering surface is visible
  without scrolling

#### Scenario: Scrolling changes only the visible portion

- **WHEN** the user scrolls a chain body whose content exceeds the pane
- **THEN** the displayed chain content is unchanged and visible members
  and the answering surface keep their existing interactions

#### Scenario: Loading and error pages stay fixed

- **WHEN** the chain entry is in the loading or failed state
- **THEN** that page fills the pane as before and offers no scroll region

### Requirement: A visible scrollbar shows the chain's scroll range

When the chain body overflows the pane, the chain viewer SHALL show a
vertical scrollbar along the right edge of the pane, following the
scroll-hint presentation used by the text and markdown viewers. When
the rendered chain fits the pane, no scrollbar SHALL be shown.
Dragging the thumb SHALL scroll the chain body only.

#### Scenario: An overflowing chain shows its scrollbar

- **WHEN** the chain body is taller than the chain viewer pane and the
  user scrolls it
- **THEN** a vertical scrollbar appears at the pane's right edge and
  its thumb represents and tracks the visible portion of the chain

#### Scenario: A fitting chain shows no scrollbar

- **WHEN** the rendered chain fits within the pane height
- **THEN** no scrollbar is shown

#### Scenario: The scrollbar moves only the chain body

- **WHEN** the user drags the scrollbar thumb of an overflowing chain
- **THEN** only the chain body's visible portion moves and the
  displayed chain content and its interactions are unchanged
