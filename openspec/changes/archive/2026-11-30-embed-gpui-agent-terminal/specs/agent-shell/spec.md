# Spec Delta

## REMOVED Requirements

### Requirement: Terminal output rendering

**Reason:** 渲染模型换代——控制台以原生组件渲染会话内容（见 ADDED
"原生控制台渲染"），不再存在 cell 网格、vt100 屏幕与终端光标；逐格
绘制、行宽=列数×字宽、宽字符占位等契约随网格一并消亡。

**Migration:** 渲染行为由 ADDED "原生控制台渲染"承接；颜色/高亮语义由
上游 `gpui-agent-terminal`（内建 markdown、工具卡、通知渲染）与框架
窗口级选区承载；ANSI 颜色透传场景不再适用（组件按主题语义调色）。

### Requirement: Adaptive terminal grid sizing

**Reason:** 无网格可 sizing——组件按自身内建布局占满面板，行列度量
概念消亡。

**Migration:** 面板尺寸自适应由组件内建布局完成；上游
`gpui-agent-terminal` "三分区布局与状态行"覆盖其可观察行为。

### Requirement: Grid resize propagation

**Reason:** 无 vt100 屏幕与嵌入 TUI 可传播——组件每帧自读面板尺寸
重排，不存在"向会话传播网格尺寸"的通路，也不存在 exited 会话 reflow
问题（exited 组件保留 transcript，见 ADDED）。

**Migration:** 窗口缩放的可观察行为（内容随面板重排）由组件内建布局
承接；exited 会话内容保留由 MODIFIED "Observed subprocess exit"承接。

### Requirement: Terminal area click coordinates forwarded

**Reason:** 点击不再以 0-based cell 坐标转发给会话——点击语义（工具卡
展开、thinking 展开、滚动条拖动、文本拖选）由组件本地命中处理。

**Migration:** 工具卡点击展开等行为由上游 `gpui-agent-terminal`
"工具卡语义对齐 / thinking 块语义对齐" 覆盖；宿主不再转发任何点击
坐标；拖选手势由 MODIFIED "Terminal area text selection"承接。

### Requirement: Cross-platform monospace font resolution

**Reason:** 无网格无等宽字体契约——原生文本渲染由框架解析字体，
无需宿主解析等宽字体列表。

**Migration:** 无（框架字体解析承担）；相关验收测试随本变更删除。

### Requirement: Resolved font verified as monospace

**Reason:** 同上——等宽校验是 cell 网格不漂移的前提，网格消亡后
无验收对象。

**Migration:** 无。

### Requirement: No horizontal drift inside the cell grid

**Reason:** 逐行像素宽度=列数×字宽的漂移契约是网格渲染的内部不变量，
原生文本渲染不存在该漂移源。

**Migration:** 无（框架文本布局承担行对齐）。

### Requirement: Real-font metrics regression coverage

**Reason:** 真实字体度量回归（cell advance/行高断言）专为网格契约而设，
随网格层整体删除。

**Migration:** 无；渲染回归由组件快照测试与上游选区/渲染测试承担。

## MODIFIED Requirements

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

## ADDED Requirements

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
