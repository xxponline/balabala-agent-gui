# agent-shell Specification

## Purpose

Provides a desktop GUI shell around `pi` agent sessions: the
solution-overview manages multiple sessions (create, select, close, observe
lifecycle), and a main pane renders the active session's terminal output and
forwards user input.

## Requirements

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
the solution-overview. Closing SHALL request a graceful shutdown —
interrupting a run in flight and discarding queued messages — bounded by a
timeout after which the session is terminated immediately. The item SHALL be
removed from the solution-overview when the close takes effect, and if the
closed session was active the main pane SHALL switch to the next remaining
session or display an empty placeholder if none remain.

#### Scenario: Closing a non-active session

- **WHEN** the user clicks the close button on an inactive sidebar item
- **THEN** that item disappears from the sidebar and the active session is
  unchanged

#### Scenario: Closing the active session

- **WHEN** the user closes the currently active session
- **THEN** the next sidebar item becomes active and the main pane renders
  it; if no items remain, the main pane shows an empty placeholder

#### Scenario: Graceful shutdown times out and falls back to termination

- **WHEN** the user closes a session that does not exit on its own before the
  timeout
- **THEN** the session is terminated immediately, its item is removed from the
  sidebar, and no failure notice is shown because the close took effect

### Requirement: Interrupt confirmation before closing a busy session

When the user closes a session whose agent is not idle, the system SHALL
confirm the interruption before acting: it SHALL ask whether to interrupt the
run, close the session only on confirmation, and leave the session and the
active selection untouched on cancellation.

#### Scenario: Confirming interrupts and closes

- **WHEN** the user closes a session whose agent is running and confirms the
  interruption prompt
- **THEN** the run is interrupted, the session shuts down, and its item
  disappears from the solution-overview

#### Scenario: Cancelling keeps the session

- **WHEN** the user closes a session whose agent is running and declines the
  interruption prompt
- **THEN** the session keeps running, its item stays in the solution-overview,
  and the active session is unchanged

#### Scenario: Idle session closes without a prompt

- **WHEN** the user closes a session whose agent is idle
- **THEN** no interruption prompt is shown and the session shuts down
  gracefully

### Requirement: Observed subprocess exit

When a session's `pi` process ends its agent connection — on its own (e.g.
the user runs `/exit` inside `pi`) or because the system acted on a host
quit intent (`/quit`, a double ctrl+c within 500ms, or ctrl+d on empty
input) — the system SHALL mark the session as `exited`, keep the session's
conversation content visible in the main pane, show a disconnect notice on
that console surface, and keep the item in the solution-overview until the
user explicitly closes it. Acting on a quit intent SHALL end only that
session's process: the application SHALL NOT exit, and a quit intent
arriving while the agent is not idle SHALL pass through the same
interruption confirmation as closing a busy session.

#### Scenario: Subprocess exits on its own

- **WHEN** the active session's `pi` process closes its agent connection
- **THEN** the badge becomes `exited`, the conversation content remains
  visible with a disconnect notice, and the sidebar item is still present

#### Scenario: Quit intent ends the session, not the application

- **WHEN** the user triggers a quit intent in a session console (`/quit`,
  double ctrl+c, or empty-input ctrl+d) and the system shuts that session's
  `pi` process down
- **THEN** the process ends, the badge becomes `exited`, the sidebar item
  and conversation remain with a disconnect notice, and the application
  itself does not exit

#### Scenario: Quit intent on a busy session confirms first

- **WHEN** a quit intent arrives while the session's agent is executing
- **THEN** the interruption confirmation is shown before anything ends: on
  confirmation the run is interrupted and the session ends as `exited`; on
  cancellation the session keeps running and nothing about the sidebar or
  the application changes

#### Scenario: Quit intent on an idle session needs no prompt

- **WHEN** a quit intent arrives while the session's agent is waiting for
  user input
- **THEN** no confirmation is shown and the session's `pi` process shuts
  down gracefully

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


### Requirement: Agent sessions start with the trust choice made at the entry

A session created from a project or worktree row SHALL start its `pi` process
under the trust choice that entry states: the plain entry passes no trust
override, leaving the decision to the agent's own trust store, and the trusted
variant runs that process with project-local files trusted for this run only.
The choice SHALL belong to the session, SHALL NOT be persisted by this
application, and SHALL NOT change how any other session starts.

#### Scenario: Plain entry passes no override

- **WHEN** a session is created from the plain entry in a directory the agent
  has not trusted
- **THEN** its `pi` process starts with no trust override, and the session is
  usable under whatever the agent's own store decides

#### Scenario: Trusted variant trusts project-local files for this run

- **WHEN** a session is created from the trusted entry in that same directory
- **THEN** its `pi` process starts with project-local files trusted for this
  run, and that session's trust report reads trusted

#### Scenario: The choice does not leak between sessions

- **WHEN** a trusted session exists and the user then creates a plain session
  in the same directory
- **THEN** the second process carries no trust override, both sessions stay
  open, and each keeps its own outcome

#### Scenario: Nothing is written to the trust store

- **WHEN** either kind of session is created and later closed
- **THEN** this application has persisted no trust decision, and revoking or
  saving trust remains the agent's own command

#### Scenario: Only the override differs between the two entries

- **WHEN** the same row is used for both entries
- **THEN** naming, working directory, activation and console attachment are
  identical, and only the launched process's trust override differs

### Requirement: Every pi launch reports its project trust state

Every `pi` process this application starts SHALL additionally load the
engine's trust-report extension, alongside any tool-bridge extension, so that an
untrusted session is visible in the console instead of being inferred. If that
extension cannot be staged the session SHALL still start and trust SHALL remain
unknown: unknown and trusted report no hint, and this application SHALL NOT
claim trust state in its own chrome.

#### Scenario: The report extension rides on every session

- **WHEN** any session starts, whether or not it carries an injected tool
  bridge
- **THEN** its launch arguments include the trust-report extension as an
  additional extension argument, next to the tool bridge's own

#### Scenario: An untrusted session says so in the console

- **WHEN** a session's process reports the directory untrusted
- **THEN** the console shows the engine's untrusted hint inside its status
  area, naming the agent's own trust command as the way out

#### Scenario: Staging failure degrades instead of failing

- **WHEN** the report extension cannot be written before a session starts
- **THEN** the session still starts normally, the reason is logged, and no
  hint is shown because the state is unknown rather than untrusted

#### Scenario: The interface layer makes no trust claim

- **WHEN** the user inspects session rows, badges, or the status bar
- **THEN** none of them state a trust outcome, since the only reported place
  is the console's own status area
### Requirement: Console status bar content

The console tab's status bar SHALL display the active session's project root
absolute path, its prefixed agent name, and its status — for example
`/Users/me/code/foo — pi-1 [Running]`.

#### Scenario: Status bar shows project path and status

- **WHEN** session `pi-1` of project `foo` rooted at `/Users/me/code/foo` is
  active and running
- **THEN** the status bar reads `/Users/me/code/foo — pi-1 [Running]`

### Requirement: Session control failure feedback

Session control requests initiated from the solution-overview — selecting,
creating, or closing a session — SHALL give visible feedback when a request
fails or times out before taking effect: session state, active selection, and
displayed content SHALL remain as they were, and a notice SHALL name the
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

- **WHEN** the user activates a session entry from a row's menu but creating
  the session fails (for example the `pi` binary cannot be started)
- **THEN** no new session row appears and a notice names the failed creation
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

### Requirement: Resume list scoped to the session's working directory

A console's session-resume selector (`/resume`) SHALL scope its list to that
session's own working directory — the project root or worktree path the
session's `pi` process runs in (per "Session working directory") — and the
list SHALL NOT depend on the directory the application process itself was
launched from. The application SHALL NOT change its own process working
directory to scope the list.

#### Scenario: Packaged application lists sessions despite process cwd `/`

- **WHEN** the application runs as a packaged bundle launched from Finder
  (process working directory `/`) and a session rooted at
  `/Users/me/code/foo` has previously stored sessions under that root
- **THEN** opening `/resume` in that session lists those sessions instead
  of an empty list

#### Scenario: Launch directory does not leak into the list

- **WHEN** the application is launched from a directory other than the
  session's root and the user opens `/resume`
- **THEN** the list contains the sessions stored under the session's working
  directory and none stored under the launch directory

#### Scenario: Each project's sessions stay in their own list

- **WHEN** sessions exist for two different roots (`foo` and `bar`) and the
  user opens `/resume` in a `foo` session
- **THEN** the list shows only `foo`'s sessions, and opening `/resume` in a
  `bar` session shows only `bar`'s

#### Scenario: Re-attached console keeps the same scope

- **WHEN** a console component is destroyed and later re-attaches to the
  same session
- **THEN** `/resume` in the re-attached console lists the same sessions as
  before the re-attach
