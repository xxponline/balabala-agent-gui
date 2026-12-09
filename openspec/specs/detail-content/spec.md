# detail-content Specification

## Purpose

Owns file detail content: which files the domain claims and opens, long-term
content held in the domain model rather than in views or the file service,
the load/dirty/failed lifecycle, the external-change chrome, and the two
read-only viewers (text and markdown) with their mode toggle.

## Requirements

### Requirement: Content data lives in the domain model

The detail content domain SHALL hold each opened file's content long-term in
its view-model after a successful read. Views SHALL render only from
domain-held content and SHALL NOT read storage themselves. When a file's tab
closes, the domain SHALL drop that file's content.

#### Scenario: Views render domain-held content

- **WHEN** a file's content has been delivered and its view renders
- **THEN** the view displays exactly the domain-held content and no
  storage read occurs during rendering

#### Scenario: Content is dropped on close

- **WHEN** a file's tab is closed and later reopened
- **THEN** the content shown is a fresh read, not a retained copy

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
without waiting for the read. The view SHALL show a loading state with read
progress until content arrives, then replace it with the content. An open
intent for a path already loading or open SHALL NOT start a second read.

#### Scenario: Slow read shows progress then content

- **WHEN** a large file is opened and the read takes noticeable time
- **THEN** the tab is visible immediately showing a loading indicator with
  progress, and the content replaces it when the read completes

#### Scenario: Repeated intent during load is deduplicated

- **WHEN** an open intent is submitted for a path that is already loading
- **THEN** no second read starts and the existing tab is selected

### Requirement: Read failures are visible as an error state

When a read fails or validation rejects the file (missing, unreadable, or
not text), the domain SHALL show an error state in the open tab naming the
reason. A failed read SHALL NOT be presented as empty content.

#### Scenario: Unreadable file shows the reason

- **WHEN** an open intent is accepted for a file that cannot be read
  (for example, permission denied)
- **THEN** the tab displays an error state naming the failure reason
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

When a file's tab closes, the domain SHALL promptly stop change watching
for that file, cancel any in-flight read, and drop its held content. A
later reopen SHALL start a fresh open with a fresh read and fresh watch.

#### Scenario: Close stops the watch

- **WHEN** an open watched file's tab is closed
- **THEN** change notifications for that file cease and the domain stops
  holding its content

#### Scenario: Reopen watches again

- **WHEN** the same file is reopened after its tab was closed
- **THEN** a fresh read runs and external changes light the chrome again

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

### Requirement: Both viewers are read-only

The text viewer and the markdown viewer SHALL display content read-only:
typed characters SHALL NOT modify the displayed content, and there SHALL be
no save affordance.

#### Scenario: Typing does not modify

- **WHEN** the user types printable characters while a viewer tab is active
- **THEN** the displayed content is unchanged
