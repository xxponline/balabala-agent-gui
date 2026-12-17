# file-subsystem Specification

## Purpose

Owns the file reading service: asynchronous file open with a three-state
reply (ready, pending with progress, failed), cancellable read handles,
external change watching installed after a successful read, and the
no-content-retention rule that keeps storage data out of the service.

## Requirements

### Requirement: Open replies with one of three states

A file open request SHALL reply with exactly one of: ready — the content
plus a handle, for reads that complete promptly; pending — a handle and
subsequent periodic progress reports followed by a completion carrying the
content, for reads that take noticeable time; or failed — a reason, when
validation rejects the file (missing, unreadable, or not text). Validation
SHALL be part of open and SHALL NOT be a separate request.

#### Scenario: Small file replies ready

- **WHEN** a small text file is opened
- **THEN** the reply carries the file content and a handle, with no
  pending phase

#### Scenario: Large file replies pending with progress

- **WHEN** a large or slow-to-decode file is opened
- **THEN** the reply carries a handle, periodic progress reports follow,
  and the content arrives in a completion notification

#### Scenario: Invalid file replies failed with a reason

- **WHEN** an open request names a missing file or a non-text file
- **THEN** the reply is a failure naming the reason and no read starts

### Requirement: Handles make reads cancellable

Every open SHALL carry a unique handle. A cancel request for that handle
SHALL abort an in-flight read and suppress its completion. Cancelling a
handle that already completed or is unknown SHALL be a harmless no-op.

#### Scenario: Cancel aborts an in-flight read

- **WHEN** a pending read is cancelled before completion
- **THEN** no completion carrying content is delivered for that handle

#### Scenario: Cancel of a finished handle is harmless

- **WHEN** a cancel request names a handle whose read already completed
- **THEN** nothing changes and no error surfaces

### Requirement: Watching begins after a successful read

After a read completes successfully, the service SHALL install external
change watching on that file. When the file changes on disk, the service
SHALL notify the subscribing domain with the file's path. Watch
notifications SHALL NOT carry file content.

#### Scenario: Disk edit notifies the domain

- **WHEN** a successfully read file is modified by an external editor
- **THEN** the service sends a change notification naming that file

#### Scenario: Notifications carry no content

- **WHEN** a change notification is delivered
- **THEN** it identifies the changed file and carries no file content

### Requirement: Watching stops on demand

An unwatch request SHALL stop watching the named file and suppress further
change notifications for it. Unwatch SHALL also cancel that file's
in-flight read if one is running. Unwatch for a file not watched SHALL be
a harmless no-op.

#### Scenario: Unwatch stops notifications

- **WHEN** an unwatch request names a watched file
- **THEN** later external modifications produce no notifications

#### Scenario: Unwatch cancels an in-flight read

- **WHEN** unwatch names a file whose read is still pending
- **THEN** the read is aborted and no completion is delivered

### Requirement: The service does not retain file content

The service SHALL NOT store file content after delivery: it SHALL NOT keep
read or decoded data in any long-term state. The only per-file state the
service keeps SHALL be whether that file is being read or watched. Content
lifetime belongs to the calling domain.

#### Scenario: Content is not kept after delivery

- **WHEN** a read completes and its content has been delivered
- **THEN** the service retains only that file's read/watch state, and no
  request can retrieve the delivered content again from the service
