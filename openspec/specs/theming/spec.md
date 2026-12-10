# theming Specification

## Purpose

Defines the application's light/dark theme behavior: following the operating
system appearance, keeping every chrome surface consistent with the active
theme, and mapping terminal colors (defaults and ANSI palette) per theme while
preserving session-emitted colors.

## Requirements

### Requirement: Theme follows operating-system appearance

The application SHALL honor a persisted three-state theme preference — follow
system, light, or dark — defaulting to follow system, applied at startup
before the Launcher appears; a missing or unreadable preference file
SHALL behave as the default. In follow system mode the application SHALL
render matching the operating system's appearance and switch live when it
changes. A pinned light or dark preference SHALL hold against system
appearance changes until it returns to follow system.

#### Scenario: Dark system appearance at launch

- **WHEN** the application starts while the operating system is in dark
  appearance and the theme preference is follow system (the default)
- **THEN** the window chrome, panels, and terminal area render in the dark
  theme without any user action

#### Scenario: Live switch while running

- **WHEN** the operating system appearance changes from light to dark (or vice
  versa) while the application is open and the theme preference is follow
  system
- **THEN** all open windows re-render in the new theme before the next user
  interaction, with no restart required

#### Scenario: Pinned preference holds against system changes

- **WHEN** the theme preference is pinned to light while the operating system
  is in dark appearance, and the operating system later switches to light
- **THEN** the application keeps rendering in the pinned light theme, and the
  system appearance change does not alter it

#### Scenario: Preference applied at startup before the Launcher

- **WHEN** the application starts with a stored preference of dark while the
  operating system is in light appearance
- **THEN** the Launcher and, after a workspace is chosen, the main window
  render in the dark theme without any user action

#### Scenario: Preference persists across restarts

- **WHEN** the user changes the theme preference to dark, quits, and launches
  the application again
- **THEN** the application starts in the dark theme without re-selecting it

#### Scenario: Missing or unreadable preference falls back to the default

- **WHEN** the application starts and the stored preference file is missing,
  unreadable, or contains an unrecognized value
- **THEN** the preference behaves as follow system and the theme matches the
  operating system appearance

#### Scenario: Returning to follow system snaps to the current appearance

- **WHEN** the preference is pinned to dark, the operating system is in light
  appearance, and the user sets the preference back to follow system
- **THEN** the application switches to the light theme immediately, without
  waiting for another system appearance change

### Requirement: Chrome surfaces are theme-consistent

Every application chrome surface (solution-overview rows, asset-overview
rows, terminal pane frame, status bar, tab area, buttons, and read-only
viewer panels) SHALL use colors derived from the active theme, including
background, border, hover, selection, muted text, and status accent colors.
No chrome surface SHALL keep a color that is legible in only one theme.

#### Scenario: Sidebar hover and active rows in both themes

- **WHEN** the theme is dark and the user hovers or selects a project,
  agent, or asset-overview row
- **THEN** the hover background, active-row highlight, and text colors are
  legible against the dark background (and symmetrically in the light theme)

#### Scenario: Status badges and destructive affordances

- **WHEN** a session badge shows green (waiting), yellow (executing), or
  red (exited) and hover reveals a close control
- **THEN** badge and control colors remain distinguishable from the row
  background in the active theme

### Requirement: Session content colors follow the active theme

Session-rendered content whose colors are designed by the session interface
(tool-card panel backgrounds, scrollbar track/thumb, code-block syntax
highlighting) SHALL render legibly in the active theme: the console
component reads the application's framework-global theme, so this content
follows every theme switch automatically. There SHALL be no separate
injection channel — spawning a session or changing the theme SHALL NOT
require re-providing a color set. Session-emitted semantic colors (status,
errors, diffs) SHALL resolve against the active theme's palette.

#### Scenario: Light theme receives light color set

- **WHEN** the application runs in the light theme and a session shows
  tool-card panels and syntax-highlighted code
- **THEN** those panels and highlights render in theme-matching colors,
  legible on the light console background

#### Scenario: Theme change updates live sessions

- **WHEN** the theme switches (system appearance change or user preference)
  while sessions are running
- **THEN** all resident consoles and their tool cards, scrollbars, and
  syntax highlighting re-render in the new theme without restarting any
  session or losing scroll position

#### Scenario: No injection on spawn

- **WHEN** a new session is spawned under the active theme
- **THEN** its content renders in the active theme immediately, with no
  host color-set provisioning step
