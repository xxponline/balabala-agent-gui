# agent-shell Specification

## Purpose

Provides a desktop GUI shell around `pi` agent sessions: the
solution-overview manages multiple sessions (create, select, close, observe
lifecycle), and a main pane renders the active session's terminal output and
forwards user input.

## Requirements

### Requirement: Session item display

Each agent item in the solution-overview SHALL be indented under its parent
project row and SHALL display the session's prefixed name (e.g. `foo/pi-1`),
a status badge, and a close button that is visible on hover. The status badge
SHALL reflect one of three states: `starting` (session created but no output
yet), `running` (session has produced output and its agent connection is
still open), or `exited` (the session's `pi` process has ended its agent
connection).

#### Scenario: Newly created session shows starting

- **WHEN** a session is created and has not yet produced any output
- **THEN** the sidebar item shows the prefixed name with a `starting` badge

#### Scenario: Running session shows running

- **WHEN** a session has emitted output and its agent connection is still
  open
- **THEN** the sidebar item shows a `running` badge

#### Scenario: Exited session shows exited

- **WHEN** a session's `pi` process ends its agent connection
- **THEN** the sidebar item switches its badge to `exited` and remains in
  the sidebar until the user closes it

#### Scenario: Close button on hover

- **WHEN** the user hovers the pointer over a sidebar agent item
- **THEN** a close button (`x`) becomes visible on that item

### Requirement: Active session startup placeholder

While a newly created session is in the `starting` state, the main pane SHALL
display a placeholder (e.g. "waiting for pi to start…") in addition to the
rendered console surface. Once the session has produced its first observed
output, the placeholder SHALL be removed.

#### Scenario: Placeholder until first output

- **WHEN** the active session is in `starting` state
- **THEN** the main pane shows the placeholder text above or inside the
  console surface

#### Scenario: Placeholder disappears on first output

- **WHEN** the active session transitions from `starting` to `running`
- **THEN** the placeholder is no longer rendered

### Requirement: Keyboard input forwarding

While the application window is focused, the system SHALL deliver input to
the panel of the active center tab. When the console tab is active, that
panel is the active session's console surface, and the system SHALL deliver:
printable characters, Enter, Backspace, Tab, the four arrow keys, PageUp,
PageDown, and IME-committed strings as committed text (their UTF-8
characters). IME composition in progress (preedit) SHALL be rendered by the
input editor locally and SHALL NOT reach the session until committed. The
console surface's global shortcuts (e.g. clearing the input, expanding
content) SHALL be handled by its own key semantics and SHALL NOT be
delivered as raw terminal bytes. When another tab is active, its panel
receives the keystrokes and IME input instead of the session.

Selecting an agent item in the solution-overview SHALL switch to the console
tab and make that session's pane the recipient of keyboard input AND IME
input in the same step: the system SHALL claim input focus for the pane
immediately upon selection, with no additional click required inside the
pane area. While the session is selected, IME-committed strings SHALL be
routed to that session. The macOS-level application losing focus SHALL
remain the only condition under which keystrokes and IME commits are not
delivered to the active tab's panel.

#### Scenario: Printable characters forwarded

- **WHEN** the user types "hello" while the console tab is active and the
  window is focused
- **THEN** the characters appear in that session's input editor

#### Scenario: Keystrokes follow the active tab

- **WHEN** the user types while a viewer tab is active and the window is
  focused
- **THEN** the keystrokes are delivered to the viewer tab's panel and not to
  any session

#### Scenario: IME committed text forwarded as UTF-8

- **WHEN** the user composes "你好" with an IME and commits it (e.g. by
  pressing space or enter on the candidate) while the session is selected
- **THEN** the UTF-8 characters of "你好" appear in that session's input
  editor as committed text

#### Scenario: IME preedit not forwarded

- **WHEN** the user is composing an IME candidate (preedit visible) but has
  not yet committed it
- **THEN** the preedit is rendered locally by the input editor and no input
  reaches the session for the preedit text

#### Scenario: Enter forwarded as CR

- **WHEN** the user presses Enter while the console tab is active
- **THEN** the Enter key input is delivered to the active session (the input
  buffer is submitted)

#### Scenario: Page keys forwarded for history scrollback

- **WHEN** the user presses PageUp or PageDown while the console tab is
  active and the window is focused
- **THEN** the corresponding paging key is delivered to the active session,
  which pages its message history

#### Scenario: Window unfocused does not forward

- **WHEN** the macOS application window is not the focused window
- **THEN** keystrokes are not delivered to any panel

#### Scenario: Sidebar selection grants keyboard and IME focus in one step

- **WHEN** the user clicks a different agent item in the solution-overview
  and then composes text with an IME without clicking inside the pane area
- **THEN** the committed text is delivered to the newly selected session,
  and no input is delivered to the previously selected session

### Requirement: Manual session close

The user SHALL be able to close a session by clicking its close button in
the solution-overview. Closing SHALL immediately shut down the embedded
session (terminating its `pi` process), remove the item from the
solution-overview, and — if the closed session was active — switch the main
pane to the next remaining session or display an empty placeholder if none
remain.

#### Scenario: Closing a non-active session

- **WHEN** the user clicks the close button on an inactive sidebar item
- **THEN** that item disappears from the sidebar and the active session is
  unchanged

#### Scenario: Closing the active session

- **WHEN** the user closes the currently active session
- **THEN** the next sidebar item becomes active and the main pane renders
  it; if no items remain, the main pane shows an empty placeholder

### Requirement: Observed subprocess exit

When a session's `pi` process ends its agent connection on its own (e.g. the
user runs `/exit` inside `pi`), the system SHALL mark the session as
`exited`, keep the session's conversation content visible in the main pane,
show a disconnect notice on that console surface, and keep the item in the
solution-overview until the user explicitly closes it.

#### Scenario: Subprocess exits on its own

- **WHEN** the active session's `pi` process closes its agent connection
- **THEN** the badge becomes `exited`, the conversation content remains
  visible with a disconnect notice, and the sidebar item is still present

#### Scenario: User closes an exited session

- **WHEN** the user clicks the close button on an `exited` item
- **THEN** the item is removed from the sidebar (no `pi` process left to
  terminate)

### Requirement: Pane keyboard focus claim

Each center tab's panel SHALL own a focusable interactive surface. Clicking
anywhere inside the active tab's panel area (including its border and
rendered contents) SHALL claim keyboard focus for that panel. Clicking an
agent row in the solution-overview SHALL switch to the console tab, set the
active selection, AND claim pane keyboard focus for that session in the same
step (one-step focus, consistent with Keyboard input forwarding). While no
pane has focus, the system SHALL NOT enable IME input routing to any
session.

#### Scenario: Click pane claims focus

- **WHEN** the user clicks anywhere inside the console tab's panel area
  while an agent session is active
- **THEN** that pane owns keyboard focus, and IME-committed text will be
  routed to the active session

#### Scenario: Click viewer tab claims focus for the viewer

- **WHEN** the user clicks inside the viewer tab's panel area
- **THEN** that viewer panel owns keyboard focus and keystrokes are
  delivered to it rather than to any session

#### Scenario: Click sidebar switches selection without focus

- **WHEN** the user clicks a sidebar agent row to switch the active session
- **THEN** the console tab renders that agent and its pane claims keyboard
  focus in the same step; no additional click inside the pane area is
  required (the two-step behavior this scenario's name refers to is
  superseded by the one-step model)

#### Scenario: Active vs inactive pane stroke

- **WHEN** an agent session is selected for display in the console tab
- **THEN** the pane border is drawn in the active color (blue); when no
  agent is selected, the pane is not rendered as an interactive surface

### Requirement: Mouse wheel scrolls message history

While the pointer hovers the console tab's session area, the system SHALL
route wheel input to the active session's message history: negative
(scrolling up) moves toward earlier history, positive moves toward newer
content.

#### Scenario: Wheel up pages into history

- **WHEN** the user scrolls up over the session area while the console tab
  is active
- **THEN** the message history scrolls up

#### Scenario: Wheel down scrolls toward newer content

- **WHEN** the user scrolls down while partway up the history
- **THEN** the view moves toward the newest content

### Requirement: Wheel input follows hover and stops propagation

Wheel input SHALL follow pointer hover, not keyboard focus: nothing SHALL
scroll when the console panel is not rendered (for example while a viewer
tab is active). Wheel events SHALL stop propagating so outer scroll
containers do not scroll instead.

#### Scenario: Wheel while a viewer tab is active reaches no session

- **WHEN** the user scrolls over a viewer tab (console panel not rendered)
- **THEN** no session history scrolls

#### Scenario: Outer container does not scroll instead

- **WHEN** the user scrolls over the session area of a panel whose group
  also offers an outer scroll container
- **THEN** the session history scrolls and the outer container's scroll
  position is unchanged

### Requirement: Wheel deltas accumulate to whole lines

Pixel wheel deltas SHALL accumulate across events until a whole line is
formed; fractional remainders SHALL be carried into later events rather than
dropped, so slow scrolling always advances. The accumulator SHALL reset its
remainder whenever the console's line metrics change.

#### Scenario: Slow pixel scroll advances line by line

- **WHEN** the user performs a slow trackpad scroll whose per-event pixel
  deltas are smaller than one line height
- **THEN** the history advances once the accumulated deltas reach a whole
  line, and fractional remainders are carried to the next events

#### Scenario: Remainder resets on line height change

- **WHEN** the console's line height changes (window resize or font
  metrics) while a fractional remainder is held
- **THEN** the held remainder is discarded rather than applied at the new
  line height

### Requirement: Alt multiplies wheel input

Holding Alt while scrolling SHALL multiply the scroll amount by the
alt-wheel multiplier, matching standalone terminal behavior.

#### Scenario: Alt multiplies wheel speed

- **WHEN** the user scrolls one wheel notch while holding Alt
- **THEN** the history scrolls five times the unmodified distance

### Requirement: Terminal area text selection

While the pointer hovers the console tab's session area, a left-button press
SHALL anchor a text selection at that position; dragging SHALL extend the
selection over the text between anchor and focus, normalized so start
precedes end, spanning rows and output areas (message text, tool cards,
`!bash` output, notifications) continuously. The selection SHALL be rendered
as a highlight over the selected text. Selection SHALL stop at the
selectable content's boundaries. The selection state SHALL NOT alter
keyboard focus, and SHALL NOT be forwarded to the session in any form.

#### Scenario: Drag establishes and extends a selection

- **WHEN** the user presses inside the session area and drags over
  displayed text
- **THEN** a highlight covers the text from the anchor position to the
  focus position, including intermediate rows

#### Scenario: Dragging outside the grid clamps to the edge

- **WHEN** the user drags past the right or bottom edge of the selectable
  content
- **THEN** the selection stops at the last selectable position

#### Scenario: Selection spans output areas

- **WHEN** the user drags from message text into a tool card below it (or
  the reverse)
- **THEN** the selection is continuous across both regions

#### Scenario: Selection does not steal keyboard focus

- **WHEN** the user completes a drag selection in the session area
- **THEN** keyboard focus remains on the console pane as it was after any
  other press in the pane area

### Requirement: Selection cleared when its content changes

Selections SHALL be anchored to the content beneath them, not to a scroll
offset. When the content at the selection changes such that the selection
would remain visibly anchored over different text (streaming rewrite,
scroll displacement, card expansion, session switch), the selection SHALL be
cleared or adjusted so it never remains a stale highlight over wrong
content.

#### Scenario: Streaming output clears a displaced selection

- **WHEN** the user selects a region and streaming output replaces or
  displaces the text under it
- **THEN** the selection is cleared (or adjusted), so no stale highlight
  remains over wrong content

#### Scenario: Wheel scroll clears the selection when the region moves

- **WHEN** the user scrolls the history while a selection is active and the
  scroll moves the selected content out from under the selection
- **THEN** the selection is cleared

### Requirement: Selection survives unrelated frame updates

When new content arrives and the text under the selection is unchanged, the
selection SHALL be preserved — output outside the selected region SHALL NOT
disturb it.

#### Scenario: Unrelated output keeps the selection

- **WHEN** the user has a selection and new output arrives that does not
  change the selected text
- **THEN** the selection and its highlight remain

### Requirement: Copy selection with Cmd+C

While a selection is active and the console pane has focus, pressing the
platform's primary-modifier C shortcut SHALL copy the selected text to the
system clipboard and SHALL NOT modify the selection. The primary-modifier
shortcut is Cmd+C on macOS and Ctrl+C on Windows and Linux; the binding
SHALL resolve per platform rather than being fixed to a single modifier, so
the shortcut that works is the one shown beside the menu item. The copied
text SHALL be the selected text as rendered (each character once,
including CJK, with rows joined by newlines). When no selection is active,
the shortcut SHALL NOT write to the clipboard.

#### Scenario: Copy selected text

- **WHEN** the user selects two lines containing ASCII and CJK text and
  presses the platform primary-modifier C shortcut
- **THEN** the clipboard contains exactly the selected text, CJK characters
  appear once, and the lines are joined by a newline

#### Scenario: Cmd+C without selection leaves clipboard untouched

- **WHEN** the user presses the platform primary-modifier C shortcut while
  no selection is active
- **THEN** the system clipboard content is unchanged

#### Scenario: Shortcut resolves to Ctrl+C on Windows

- **WHEN** the user runs the application on Windows and presses Ctrl+C with
  an active selection in the console pane
- **THEN** the selection is copied to the clipboard, and pressing the
  Windows system-reserved Win+C does not perform the copy

#### Scenario: Shortcut resolves to Cmd+C on macOS

- **WHEN** the user runs the application on macOS and presses Cmd+C with an
  active selection in the console pane
- **THEN** the selection is copied to the clipboard

### Requirement: Project session creation

The system SHALL provide a `[+ agent]` button at the bottom of each project
row's agent list. Clicking it SHALL create a new agent session inside that
project, assign a per-project auto-incrementing name `pi-N` (N starts at 1
per project and is never reused within it), display it as `<project>/pi-N`,
start an embedded session driving the `pi` agent process, and make it the
active session in the main pane. If no project exists, no `[+ agent]` button
SHALL render.

#### Scenario: First session

- **WHEN** the user expands a previously empty project `foo` rooted at
  `/Users/me/code/foo` and clicks `[+ agent]`
- **THEN** a new item labelled `foo/pi-1` appears indented under the project,
  the main pane shows that session's output area, and the session's `pi`
  process runs with cwd `/Users/me/code/foo`

#### Scenario: Multiple sessions

- **WHEN** the user clicks `[+ agent]` twice in a row inside project `foo`
- **THEN** the sidebar contains `foo/pi-1` and `foo/pi-2`, and `foo/pi-2` is
  the active session shown in the main pane

#### Scenario: Independent counters per project

- **WHEN** the user creates one agent in project `foo` and one agent in
  project `bar`
- **THEN** the sidebar shows both `foo/pi-1` and `bar/pi-1` as separate items

#### Scenario: No project renders no button

- **WHEN** the workspace has zero projects
- **THEN** no `[+ agent]` button is rendered anywhere in the sidebar

### Requirement: Session working directory

A newly created session's embedded `pi` process SHALL run with its working
directory equal to the root of the container it was created in: the owning
project's root path for sessions created from a project row, or the
worktree's path for sessions created from a worktree row.

#### Scenario: Cwd equals project root

- **WHEN** the user creates a session in project `foo` rooted at
  `/Users/me/code/foo`, a directory outside the workspace
- **THEN** the `pi` process runs with cwd `/Users/me/code/foo`, not the
  workspace directory

#### Scenario: Cwd equals worktree path

- **WHEN** the user creates a session from the worktree row `feat-x`,
  whose path is `/Users/me/ws/.balabala.worktrees/feat-x`
- **THEN** the `pi` process runs with cwd
  `/Users/me/ws/.balabala.worktrees/feat-x`, not the project root and not
  the workspace directory

### Requirement: Worktree session creation

The system SHALL provide a `[+ agent]` button at the bottom of each
worktree row's agent list. Clicking it SHALL create a new agent session
rooted at that worktree's path, assign a per-worktree auto-incrementing
name `pi-N` (independent of the owning project's counter), display it as
`<worktree>/pi-N` indented under the worktree row, and make it the active
session in the main pane. A project whose worktree layer is empty renders
no such button.

#### Scenario: First session in a worktree

- **WHEN** the user expands project `foo`, whose worktree `feat-x` has no
  sessions, and clicks that worktree's `[+ agent]`
- **THEN** an item labelled `feat-x/pi-1` appears indented under the
  worktree row `feat-x`, and the session's `pi` process runs with cwd
  `/Users/me/ws/.balabala.worktrees/feat-x`

#### Scenario: Counters are independent per container

- **WHEN** the user creates one session in project `foo` and one session
  in its worktree `feat-x`
- **THEN** the sidebar shows `foo/pi-1` under the project row and
  `feat-x/pi-1` under the worktree row as separate items

#### Scenario: Worktree session renders under its worktree row

- **WHEN** a session exists with a root equal to a registered worktree
  path while the owning project also has its own sessions
- **THEN** the worktree's session renders beneath the worktree row, not
  among the project-level agent rows

#### Scenario: Project block precedes worktree blocks

- **WHEN** a project has agent sessions and one or more worktree
  sessions
- **THEN** the project's agent rows and its `[+ agent]` render
  immediately after the project row, and each worktree row with its
  agent rows and its own `[+ agent]` renders after the project block

#### Scenario: Empty worktree layer renders no button

- **WHEN** the workspace has a project with an empty worktree layer
- **THEN** no worktree-level `[+ agent]` button renders for that project

### Requirement: Project row and session selection focus model

The center slot SHALL render as a tab group whose content is the active tab;
the console tab SHALL always render the currently selected agent session.
Clicking an agent item in the solution-overview SHALL switch to the console
tab, display that session, and make it the recipient of keyboard input.
Clicking a project row SHALL switch only that row's expanded state and SHALL
NOT switch the active tab.

#### Scenario: Click sidebar item switches active session

- **WHEN** the user clicks sidebar item `bar/pi-1` while `foo/pi-1` is active
- **THEN** the console tab becomes the active tab rendering `bar/pi-1`,
  subsequent keystrokes are sent to `bar/pi-1`, and the status bar shows
  bar's project root path followed by `— pi-1 [Running]`

#### Scenario: Click sidebar item returns from a viewer tab

- **WHEN** the user views `main.rs` in a viewer tab and then clicks sidebar
  item `foo/pi-1`
- **THEN** the center slot switches back to the console tab, which renders
  `foo/pi-1`, and keystrokes are delivered to that session

#### Scenario: Click project row does not switch main pane

- **WHEN** the user clicks a project row while an agent of a different
  project is active
- **THEN** the active tab continues to display what it displayed before, and
  only the clicked project row's expansion state changes

#### Scenario: Active session visual emphasis

- **WHEN** a session is active
- **THEN** its sidebar item is visually highlighted, and the console tab
  shows a highlighted border or status bar indicating which session is
  displayed

### Requirement: Console status bar content

The console tab's status bar SHALL display the active session's project root
absolute path, its prefixed agent name, and its status — for example
`/Users/me/code/foo — pi-1 [Running]`.

#### Scenario: Status bar shows project path and status

- **WHEN** session `pi-1` of project `foo` rooted at `/Users/me/code/foo` is
  active and running
- **THEN** the status bar reads `/Users/me/code/foo — pi-1 [Running]`

### Requirement: Project row collapse toggle

Each project row SHALL expose a collapse toggle that hides or reveals its
agent rows. Toggling SHALL NOT change the active session, SHALL NOT switch
the active tab, and SHALL NOT steal keyboard focus from the current pane.

#### Scenario: Collapsed project hides its agents

- **WHEN** the user collapses a project row that lists two agent items
- **THEN** the two agent items are hidden while the project row remains
  visible

#### Scenario: Toggle preserves active session

- **WHEN** the user collapses the project owning the active session
- **THEN** the main pane still renders that session and keystrokes still
  reach it

### Requirement: Session control failure feedback

Session control requests initiated from the solution-overview — selecting,
creating, or closing a session — SHALL give visible feedback when a request
fails or times out before taking effect: session state, active selection,
and displayed content SHALL remain as they were, and a notice SHALL name the
failed action. Input injection (keystrokes, wheel, clicks) is
fire-and-forget and SHALL NOT emit failure notices.

#### Scenario: Failed close keeps the session

- **WHEN** the user closes a session but the control request fails or times
  out before the session is closed
- **THEN** the session remains in the sidebar list, the active session and
  console tab content are unchanged, and a notice names the failed close

#### Scenario: Failed selection keeps the active session

- **WHEN** the user clicks a different sidebar session item but the
  selection request fails or times out before it takes effect
- **THEN** the previously active session remains active and keeps receiving
  keystrokes, and a notice names the failed selection

#### Scenario: Failed create shows a notice without a new row

- **WHEN** the user clicks `[+ agent]` but creating the session fails (for
  example the `pi` binary cannot be started)
- **THEN** no new session row appears and a notice names the failed creation

### Requirement: Solution rows group their projects

Each solution SHALL render as a row above its projects in the
solution-overview, and rows SHALL be ordered by their position in the
solution configuration.

#### Scenario: Solution row sits above its project

- **WHEN** the workspace has one `simple` solution at `/Users/me/code/foo`
  resolving to project `foo`
- **THEN** a solution row renders directly above the project row `foo`

#### Scenario: Multiple solutions order by configuration

- **WHEN** the solutions file lists two solutions
- **THEN** their rows appear in the same order as the file lists them

### Requirement: Solution row identity and label

A solution row SHALL be labelled with the solution's name and its type
marker, so it is distinguishable from the project row beneath it — v1
`simple` solutions resolve to a project rooted at the solution's own path,
so the two rows otherwise carry the same directory name. Its identity SHALL
use a namespace distinct from any path-based row identity, so a solution
and its project never collide as tree entries.

#### Scenario: Type marker distinguishes the twin rows

- **WHEN** a `simple` solution at `/Users/me/code/foo` and its project `foo`
  are both rendered
- **THEN** the solution row's label carries a type marker the project row
  does not

#### Scenario: Solution and project rows are distinct entries

- **WHEN** the solution and its project are both present
- **THEN** they occupy separate rows with distinct identities, and neither
  shadows the other's selection, expansion, or menu

### Requirement: Solution row collapse toggle

Each solution row SHALL toggle the visibility of its projects (and their
agent rows) when clicked. Toggling SHALL NOT change the active session,
SHALL NOT switch the active tab, and SHALL NOT steal keyboard focus from the
current pane. Collapse state SHALL be held per solution in the view and SHALL
NOT be persisted across restarts.

#### Scenario: Collapsed solution hides its projects

- **WHEN** the user collapses a solution row whose projects list agent items
- **THEN** those project and agent rows are hidden while the solution row
  remains visible

#### Scenario: Toggle preserves active session

- **WHEN** the user collapses the solution owning the active session
- **THEN** the main pane still renders that session and keystrokes still
  reach it

#### Scenario: Collapse state does not survive restart

- **WHEN** the user collapses a solution row and restarts the application
- **THEN** the solution row is expanded again after the workspace opens

### Requirement: Solution row context menu offers declared actions

Right-clicking a solution row SHALL open a context menu whose entries are
the actions the solution service declared for that node, built from the
snapshot without contacting the service. Activating an entry SHALL send the
invoke message for that action and node; the solution row SHALL have no
default-open behavior on left click beyond the collapse toggle.

#### Scenario: Menu comes from the service's declarations

- **WHEN** the user right-clicks a solution row for which the service
  declared configuration actions
- **THEN** a menu lists exactly those actions with the service's labels

#### Scenario: Left click toggles rather than opens

- **WHEN** the user left-clicks a solution row
- **THEN** its collapse state toggles and no tab, viewer, or external
  program is opened

### Requirement: 原生控制台渲染

The console tab SHALL render the active session's conversation content
natively — assistant markdown with syntax-highlighted code, collapsible
thinking blocks, tool cards, `!bash` entries, inline notifications, and the
streaming tail — without a terminal cell grid or ANSI round-trip. Session
content SHALL follow the active theme. Rendering SHALL be driven solely by
the session's event stream: no byte-level screen representation SHALL exist
between the session and the console surface.

#### Scenario: Conversation renders natively

- **WHEN** a session streams a reply containing markdown, a thinking block,
  and a tool call
- **THEN** the console shows the formatted markdown, the collapsible
  thinking block, and the tool card — not a character grid

#### Scenario: Streaming updates live

- **WHEN** session events arrive while the console is visible
- **THEN** the new content renders incrementally without waiting for the
  turn to finish

#### Scenario: No screen representation in the path

- **WHEN** a frame of console output is produced
- **THEN** it originates from the session's structured events, with no
  ANSI encoding or vt100 parsing step in the pipeline

### Requirement: 组件-会话绑定与常驻切换

Every session SHALL be backed by exactly one resident console component for
its lifetime; the binding is one-to-one and SHALL be established through the
service's control plane. Switching the active session SHALL display a
different resident component WITHOUT detaching, re-subscribing, or
reloading either session's state: scroll position, expanded blocks, and
streaming progress SHALL survive the switch. A stale binding SHALL be
replaceable by a fresh attach.

#### Scenario: Switching preserves per-session state

- **WHEN** the user switches from session A (scrolled up with a thinking
  block expanded) to session B and back to A
- **THEN** A's scroll position and expanded block are as they were, with no
  reload flicker or re-subscription

#### Scenario: Background sessions keep streaming

- **WHEN** a non-visible session receives streaming events
- **THEN** its resident component continues to consume them, and its content
  is current when displayed

#### Scenario: Stale binding replaced on re-attach

- **WHEN** a component was destroyed while its session kept running and the
  session is displayed again
- **THEN** a fresh component attaches to the session, replacing the stale
  binding, and the session process is unaffected

### Requirement: 断开重连恢复

When a console component attaches to a session whose content was previously
displayed (component destroyed and recreated while the session continued),
it SHALL restore the conversation history from the session's authoritative
state before rendering, so the display matches the pre-disconnect content.
Restoration SHALL NOT restart the session process. Transient client-side
state — input draft, queued messages, scroll position, expansion toggles —
SHALL NOT be restored (known gap).

#### Scenario: History restored after reconnect

- **WHEN** a component re-attaches to a session that has 40 prior messages
- **THEN** all 40 messages render without replaying events or restarting the
  process

#### Scenario: Streaming in progress during reconnect

- **WHEN** a turn is streaming when the component re-attaches
- **THEN** completed messages appear from the restored history and the
  ongoing turn continues rendering from subsequently arriving events

#### Scenario: Client-side state starts fresh

- **WHEN** a component re-attaches to a session
- **THEN** the input editor is empty, no messages are queued, scroll starts
  at the default position, and collapsed/expanded toggles are at defaults
