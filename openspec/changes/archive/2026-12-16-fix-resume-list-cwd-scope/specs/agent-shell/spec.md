# Spec Delta

## ADDED Requirements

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
