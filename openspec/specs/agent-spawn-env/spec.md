# agent-spawn-env Specification

## Purpose

Guards the process environment that agent sessions are spawned with, so that
pi installations relying on user-shell toolchains (node, bun, …) start
reliably no matter how the GUI itself was launched.

## Requirements

### Requirement: PATH augmentation for script-shim pi spawns
When creating a session, if the resolved pi binary is a script whose
`#!/usr/bin/env <interpreter>` interpreter cannot be resolved from the
inherited process `PATH`, the application SHALL augment the spawned pi
process's `PATH` with the directories of the user's interactive login shell
`PATH`, merged without duplicates and preserving both the shell's and the
inherited environment's entries.

#### Scenario: Finder-launched GUI spawns a node-shim pi
- **WHEN** the GUI process `PATH` lacks the directory of the `node` interpreter named by the configured pi binary's shebang, the user's interactive login shell `PATH` contains it, and a session is created
- **THEN** the session spawns successfully and answers the startup probe

#### Scenario: Resolvable interpreter skips shell discovery
- **WHEN** the resolved pi binary's shebang interpreter is already resolvable from the inherited process `PATH`
- **THEN** the user's shell is not executed and the session spawns with the inherited `PATH` plus the binary-directory entries

#### Scenario: Augmented PATH keeps inherited entries without duplicates
- **WHEN** shell `PATH` discovery runs and produces directories
- **THEN** the spawned process `PATH` contains each directory exactly once and still contains every entry of the inherited process `PATH`

### Requirement: PATH augmentation includes the pi binary's own directory
The augmented `PATH` SHALL include the directory of the resolved pi binary and,
when that path is a symbolic link, the directory of its final link target.

#### Scenario: Sibling tools of the pi binary resolve
- **WHEN** the resolved pi binary is `/a/b/pi` symlinked to `/c/d/cli.js`
- **THEN** the spawned process's `PATH` contains both `/a/b` and `/c/d`

### Requirement: Shell PATH discovery runs at most once per process
The application SHALL obtain the user's interactive login shell `PATH` by
running the user's shell (`$SHELL`, falling back to the platform login shell)
with login+interactive semantics at most once per GUI process, reusing the
cached result for every later session spawn.

#### Scenario: Second spawn reuses the cached shell PATH
- **WHEN** two sessions are created in one GUI process run and both need interpreter resolution
- **THEN** the user's shell is executed to discover `PATH` at most once

#### Scenario: Discovery failure is remembered
- **WHEN** the shell `PATH` discovery attempt fails
- **THEN** later session spawns do not retry the discovery within the same GUI process run

### Requirement: Shell PATH discovery failure degrades to inherited environment
If shell `PATH` discovery fails (shell missing, non-zero exit, timeout,
unsupported shell, or no usable output), session spawn SHALL proceed with the
inherited environment unchanged except for the pi binary directory entries,
SHALL log a warning, and SHALL NOT fail session creation because of the
discovery failure.

#### Scenario: Shell probe failure does not block session creation
- **WHEN** the user's shell cannot be run to discover `PATH`
- **THEN** the session spawns with the inherited `PATH` (plus binary directory entries) and the spawn outcome is exactly what the un-augmented environment would have produced

#### Scenario: No user-visible error for probe failure
- **WHEN** shell `PATH` discovery fails but spawning succeeds
- **THEN** no error notice is shown to the user; the failure is recorded only in the application log at warning level

### Requirement: PATH augmentation applies to every pi spawn path
Every code path that spawns the pi agent process (production session factory
with tool bridge, and the plain spawn used by test sessions) SHALL receive the
same environment augmentation; session behavior other than the environment
SHALL be unchanged.

#### Scenario: Bridge-launched session gets the augmented PATH
- **WHEN** a session is created through the production factory that injects the ask-user tool bridge
- **THEN** the spawned pi process's `PATH` is the augmented one

#### Scenario: Windows spawn path unchanged
- **WHEN** running on Windows
- **THEN** no shell-based discovery is attempted and spawn environment handling behaves as before
