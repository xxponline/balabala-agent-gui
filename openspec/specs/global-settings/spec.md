# global-settings Specification

## Purpose

Owns application-global (workspace-independent) settings: where the app-level
settings file lives and how it behaves, the General settings panel that edits
it, and resolution of the pi agent binary path used to spawn sessions.

## Requirements

### Requirement: App-global settings file falls back to defaults

The application SHALL store app-global settings in its own file in the
platform application data directory (alongside the theme preference and
workspace history files), carrying a format version. A settings file that is
missing, unreadable, unparseable, or carries an unrecognized version SHALL
fall back to default values and SHALL NOT block startup or workspace
opening. Values SHALL be persisted when the user saves them in the settings
panel.

#### Scenario: Fresh install starts with defaults

- **WHEN** the application starts and no settings file exists
- **THEN** every app-global setting has its default value and no error is
  shown

#### Scenario: Corrupt settings file does not block startup

- **WHEN** the settings file exists but contains invalid JSON
- **THEN** the application starts with default settings and no error is
  shown

#### Scenario: Saved value survives restart

- **WHEN** the user saves a non-default pi agent path, quits, and launches
  the application again
- **THEN** the saved path is in effect without re-entering it

### Requirement: General settings panel registers and opens as a center tab

The application SHALL register a General settings panel in the
configuration-panel registry at assembly time, in release builds, so it
appears in the View > Settings… menu. Selecting it SHALL open the panel as
a center tab appended after the console, or focus the existing tab if it is
already open. The panel SHALL be available only from the main window.

#### Scenario: Opening the General panel

- **WHEN** the user selects General in View > Settings… while its tab is
  closed
- **THEN** the panel opens as a new center tab after the console and
  becomes active

#### Scenario: Re-selecting focuses the open panel

- **WHEN** the user selects General in View > Settings… while its tab is
  open
- **THEN** no second tab is created and the existing tab becomes active

### Requirement: Panel validates the pi agent path before persisting

The General panel SHALL let the user edit the pi agent path as a free-form
path and SHALL validate it when the user saves: the value MUST name an
existing file to be persisted. An invalid value SHALL be reported in the
panel and SHALL NOT be persisted; a valid value SHALL be persisted
immediately without restarting the application.

#### Scenario: Typo is caught at save time

- **WHEN** the user saves a path that does not exist
- **THEN** the panel shows an error naming the invalid path and the stored
  setting keeps its previous value

#### Scenario: Valid path persists immediately

- **WHEN** the user saves a path that exists
- **THEN** the value is persisted and later session spawns use it without
  restarting the application

### Requirement: Panel offers a native file picker

The General panel SHALL provide a Browse affordance that opens the
platform's native file picker for choosing the pi agent executable.
Canceling the picker SHALL leave the edited value unchanged. The picker
SHALL follow the existing native-dialog test gate: test builds never open a
native dialog.

#### Scenario: Browse chooses a file

- **WHEN** the user activates Browse and picks an executable file
- **THEN** the picked path appears in the field

#### Scenario: Canceling the picker changes nothing

- **WHEN** the user activates Browse and cancels the picker
- **THEN** the field keeps its previous value

### Requirement: Session spawn resolves the pi binary in configured order

When creating a session, the application SHALL resolve the pi agent binary
in this order: (1) the configured pi agent path when it is non-empty;
(2) the `PI_BIN` environment variable when set and non-empty; (3) the
existing platform resolution (`pi_shell_rs` fallback, including the Windows
PATH search), ending in `pi`. The configured path SHALL take precedence
over the environment variable.

#### Scenario: Configured path wins over the environment

- **WHEN** the settings file names `/opt/pi/bin/pi` and `PI_BIN` names a
  different binary, and a session is created
- **THEN** the process started is `/opt/pi/bin/pi`

#### Scenario: Empty setting keeps the environment variable

- **WHEN** the configured path is empty and `PI_BIN` is set
- **THEN** the process started is the `PI_BIN` binary

#### Scenario: Nothing configured keeps today's behavior

- **WHEN** the configured path is empty and `PI_BIN` is unset
- **THEN** resolution behaves exactly as before this change

### Requirement: Invalid configured path fails session creation visibly

When the configured pi agent path is non-empty but does not name an
existing file, session creation SHALL fail rather than fall back to the
environment variable or PATH, no session row SHALL appear, and a notice
SHALL name the failed creation and the invalid path.

#### Scenario: Stale configured path fails loudly

- **WHEN** the settings file names a path that has since been deleted and
  the user creates a session
- **THEN** no new session row appears and a notice names the failed
  creation together with the invalid path

### Requirement: Pi agent path applies only to later sessions

Changing the pi agent path SHALL affect only sessions created after the
change; sessions already running SHALL continue against their original
process untouched.

#### Scenario: Running session is unaffected

- **WHEN** the user changes the pi agent path while a session is running
- **THEN** that session keeps running its original process and the new
  path is used for the next session created
