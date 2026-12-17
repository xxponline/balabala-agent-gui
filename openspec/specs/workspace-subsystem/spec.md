# workspace-subsystem Specification

## Purpose

Owns the workspace domain behind a single workspace root and the persistent
dataset inside it: the marker identity, `balabala.solutions.json`, the
solution/project structure, and git-managed worktrees. This capability
absorbs the former solution service plus the workspace-lifecycle
persistence contract; its boundary is the data boundary (root + contained
persistence). App-level data (workspace history, the legacy store) is out
of scope — it never lives inside a workspace root.

## Requirements

### Requirement: Persistence write failure surfacing

If writing a workspace-scoped configuration file fails (e.g. disk full,
permission denied), the system SHALL keep the in-memory state intact and
SHALL surface the failure to the user as an on-screen error indicator (red
status bar or tooltip). It SHALL NOT panic and SHALL NOT roll back the
in-memory change.

#### Scenario: Save failure shown in UI

- **WHEN** the user adds a solution and the subsequent write to the
  workspace's solutions file fails
- **THEN** the in-memory state keeps the change, and a red error indicator
  is visible explaining the save failure

### Requirement: Workspace creation writes identity and solutions files

Confirming creation SHALL write `.balabala.workspace.json` (with a format
version) and an empty `balabala.solutions.json` into the chosen directory,
then open it as the current workspace. Creation SHALL be atomic from the
user's perspective: if either write fails, no workspace is opened and the
failure is surfaced per the write-failure contract.

#### Scenario: Confirmed creation opens the workspace

- **WHEN** the user confirms creation for `/a/new`
- **THEN** `/a/new/.balabala.workspace.json` and
  `/a/new/balabala.solutions.json` exist and the workspace opens empty

#### Scenario: Write failure surfaces without opening

- **WHEN** creation is confirmed but writing the solutions file fails
- **THEN** the failure is surfaced as an on-screen error and no workspace is
  opened
### Requirement: Workspace data lives in the workspace directory

All workspace-scoped state SHALL be stored inside the workspace directory:
marker and configuration files now, and git worktree working copies under
the workspace's `.balabala.worktrees` directory. The application root SHALL
NOT store workspace configuration.

#### Scenario: Config written inside workspace

- **WHEN** workspace configuration changes after the workspace is open
- **THEN** the write lands in files under the workspace directory, and no
  workspace file in the application root is modified

#### Scenario: Worktrees written inside workspace

- **WHEN** a worktree is created for a project of the open workspace
- **THEN** its working copy exists under the workspace directory's
  `.balabala.worktrees`, not under the application root and not beside the
  project's own files

### Requirement: Solution and project state lives in the service

The solution service SHALL own the workspace's solution and project state on
the service side: loading `balabala.solutions.json` and resolving its items
into projects. View layers SHALL read this state through the service
contract and SHALL NOT keep a parallel copy of solutions or projects. The
published snapshot SHALL be hierarchical — each solution with the projects it
resolved, and each git-managed project with the worktrees registered for it —
and SHALL be the single expanded source the view renders; the flat
project set and the asset-registration handoff SHALL be derived from it
rather than published alongside it. The asset handoff's knowledge SHALL stop
at projects: it hands off project descriptors and SHALL NOT discover modules
or enumerate assets. Each node SHALL carry the actions the service declares
for it. Binding a workspace through a load SHALL also record where its
configuration lives, so later writes need not be told again. When solutions
or projects change the service SHALL publish a change notification so views
refresh without restarting the application.

#### Scenario: Project rows come from the service

- **WHEN** a workspace opens
- **THEN** the project rows shown in views are the projects the service
  resolved, with no view-side re-resolution of the solutions file

#### Scenario: Handoff stops at projects

- **WHEN** the service hands its project tree to the asset side
- **THEN** the tree carries project descriptors only — no module or file
  rows — and the asset side derives everything below from them

#### Scenario: Snapshot nests projects under their solution

- **WHEN** a workspace with two solutions opens
- **THEN** the published snapshot lists each solution with its own resolved
  projects beneath it, and the view derives its flat project list from that
  structure

#### Scenario: Snapshot nests worktrees under their project

- **WHEN** a git-managed project has two registered worktrees
- **THEN** the published snapshot lists those worktree nodes beneath that
  project, and a project without worktrees carries an empty worktree layer

#### Scenario: Nodes declare their actions

- **WHEN** the view reads a snapshot in which the service declared
  configuration actions on solution nodes
- **THEN** those solution nodes carry the action descriptors, with labels,
  alongside their identity

#### Scenario: Project and worktree nodes declare their actions

- **WHEN** the view reads a snapshot for a git-managed project that has a
  worktree
- **THEN** the project node carries its git action descriptors — including
  the from-worktree sync descriptor with one child per registered worktree —
  and the worktree node carries its delete and project-sync descriptors,
  each with its label

#### Scenario: Writes reuse the bound workspace

- **WHEN** a workspace has been loaded and a later create or configure
  operation succeeds
- **THEN** the operation applies to that workspace's configuration file
  without the message re-supplying its directory


### Requirement: Project and worktree nodes declare session entries

The workspace service SHALL declare two session entries on every project and
worktree node it publishes — a plain one, and one stating that project-local
files are trusted for the session's run — each executed by the view, since
starting a session is not this service's operation. Ids and labels stay owned by
the declaring service and the descriptors carry no toggle value; an invoke naming
either id is rejected without changing state.

#### Scenario: Both row kinds carry both entries

- **WHEN** the view reads a snapshot with a git-managed project and one of its
  worktrees
- **THEN** the project node and the worktree node each carry the plain session
  entry and the trusted variant, with the service's labels

#### Scenario: A declared session entry is executed by the view

- **WHEN** the view renders the menu of a project or worktree node
- **THEN** both session entries appear there while the view still sends this
  service no invoke message for them

#### Scenario: Session entries are not toggles

- **WHEN** the view reads either session descriptor
- **THEN** it carries no current value, so the menu renders no checked state
  for it

#### Scenario: Invoking a session entry changes nothing

- **WHEN** an invoke message names either session id against this service
- **THEN** no state, file, or handoff changes and the failure names that
  action id
### Requirement: Solution load failures surface as structured errors

When loading fails — the solutions file cannot be parsed, an item declares an
unknown `SolutionType`, any of a `simple` item's project paths does not exist
on disk, or the file repeats a solution name or a project path — the service
SHALL reply with the failure reason and SHALL NOT return partial project
state. Every load boundary (workspace open chosen at startup, explicit
reload) SHALL present the error dialog and SHALL NOT open the workspace.

#### Scenario: Corrupt file at startup

- **WHEN** the user chooses a workspace at startup whose
  `balabala.solutions.json` contains invalid JSON
- **THEN** the load reply carries the parse failure, an error dialog
  describes it, and the workspace is not opened

#### Scenario: Failed load yields no partial tree

- **WHEN** one item's project path is missing on disk and others are valid
- **THEN** the reply is the failure only — no partial project tree is
  returned or cached

#### Scenario: Duplicate identity fails the load

- **WHEN** the file repeats a solution name or a project path
- **THEN** the load reply carries the duplicate's name or path as the
  failure reason and no partial project tree is returned

### Requirement: Workspace open is one bounded operation

Opening a workspace SHALL be a single bounded operation from the caller's
perspective: one open request carries the chosen directory through marker
validation and solution loading to either a published workspace snapshot or
a named failure. The caller SHALL own the operation's deadline; when no
outcome arrives before it, the pending open SHALL be dropped and the user
SHALL see the open named as failed. When a newer open supersedes an
in-flight one, only the newest target SHALL take effect — a stale outcome
SHALL NOT overwrite the newer attempt's state, raise a dialog, or publish a
snapshot. A failed open SHALL NOT publish partial workspace state, and a
failed reload SHALL leave the previously open workspace untouched.

#### Scenario: Two opens settle on the latest target

- **WHEN** a second workspace open starts while the first is still in
  flight
- **THEN** the outcome of the first open is discarded without a dialog or
  snapshot, and the workspace that lands is the second target

#### Scenario: Open deadline names the failure

- **WHEN** an open produces no outcome before the caller's deadline
- **THEN** the pending open is dropped, no workspace is published, and the
  failure surface names the open operation

#### Scenario: Marker failure aborts the same operation

- **WHEN** the chosen directory's marker is missing or corrupt
- **THEN** the single open operation ends in the marker failure — the
  error surface describes it and no workspace opens — with no separate
  validation round-trip visible to the caller

#### Scenario: Failed reload keeps the previous workspace

- **WHEN** a reload of the open workspace fails
- **THEN** the previously open workspace and its published state remain
  intact, and the failure is surfaced without partial replacement

### Requirement: Asset registration flag gates project handoff

Each solution SHALL carry a flag controlling whether its projects register
into the asset service. Projects of a solution with the flag disabled SHALL
be absent from the handoff tree while remaining present in the solution's
own project set; toggling the flag SHALL take effect on the next handoff
without restarting, and the flag SHALL persist to the solutions file.

#### Scenario: Disabled solution stays out of the asset tree

- **WHEN** a solution with asset registration disabled resolves to one
  project and the workspace opens
- **THEN** the project is absent from the asset registration handoff

#### Scenario: Enabling mid-session registers on next handoff

- **WHEN** the user enables asset registration for that solution
- **THEN** the project appears in the handoff and its assets enumerate
  without restarting the application

### Requirement: Git-managed resolution combines root and solution

Each enumerated project's git-managed flag SHALL be resolved as enabled only
when its root directory is a git directory AND its solution enables git
management; the resolved flag SHALL travel with the project to the asset
side. The service SHALL NOT read `.gitignore` or any module-scoped data.

#### Scenario: Git root with git management enabled

- **WHEN** a project's root contains `.git/` and its solution enables git
  management
- **THEN** the project's resolved flag is git-managed

#### Scenario: Git root with git management disabled

- **WHEN** a project's root contains `.git/` but its solution disables git
  management
- **THEN** the project's resolved flag is not git-managed

#### Scenario: Non-git root regardless of solution setting

- **WHEN** a project's root is not a git directory
- **THEN** the project's resolved flag is not git-managed whatever the
  solution's git setting

### Requirement: Create and configure operations are idempotent

Operations that create or configure a solution SHALL be idempotent: re-sending
the same create request for an existing solution SHALL NOT duplicate it, and
re-applying the same configuration SHALL leave state unchanged and SHALL NOT
re-trigger handoffs. The service SHALL expose these idempotent checks as
shared utilities that view layers use for the same guarantees before sending.
All user-initiated solution writes SHALL travel through a single invoke
message carrying the action id, the target node, and any arguments; a
configure request SHALL carry every flag value the caller specifies in that
one message, with an unspecified value left unchanged, and MAY carry the full
project-path list, which SHALL replace the stored list by value in the listed
order — an omitted list leaves the stored paths untouched. A configure
operation's target SHALL be resolved from that node rather than supplied
separately, and an unresolvable node or unknown action id SHALL be rejected
without changing state.

#### Scenario: Re-adding an existing solution changes nothing

- **WHEN** a create request repeats a solution already in the workspace by
  name
- **THEN** the solution set is unchanged and no duplicate project or
  handoff results

#### Scenario: Re-applying the same configuration is a no-op

- **WHEN** a configure request repeats the solution's current flag values
- **THEN** state, the persisted file, and the handoff tree are unchanged

#### Scenario: One request sets both flags

- **WHEN** a configure request carries a value for each of the two flags and
  either differs from the solution's current value
- **THEN** the solution ends up carrying both requested values and a single
  resulting snapshot is published to watchers

#### Scenario: Unspecified flag stays untouched

- **WHEN** a configure request carries a value for one flag and omits the
  other
- **THEN** only the named flag changes and the omitted one keeps its stored
  value

#### Scenario: Paths list replaces by value

- **WHEN** a configure request supplies a project-path list differing from
  the stored one
- **THEN** the persisted item carries exactly the supplied paths in the
  supplied order, one project per path, and a single resulting snapshot is
  published

#### Scenario: Omitted paths list stays untouched

- **WHEN** a configure request carries flag values and no paths list
- **THEN** the stored project paths and their projects are unchanged

#### Scenario: Target comes from the invoke node

- **WHEN** the view invokes a configuration action naming a solution node
- **THEN** the configuration applies to that node's solution, with no
  separate target field in the message

#### Scenario: Unknown action id changes nothing

- **WHEN** an invoke message carries an action id the service did not
  declare
- **THEN** no state or file changes and the failure is reported

### Requirement: Pull and push require a git-managed tracked-clean project

Pull and push SHALL be offered on project nodes and executed only when the
project resolves as git-managed and its tracked state is clean — no staged
or unstaged changes to tracked files; untracked files SHALL NOT block
execution. A refused execution SHALL surface as that action's failure
notice and SHALL leave the repository untouched.

#### Scenario: Tracked-clean git-managed project pulls

- **WHEN** the user invokes pull on a git-managed project with no tracked
  changes
- **THEN** the pull runs against the project's upstream

#### Scenario: Uncommitted tracked changes block pull

- **WHEN** the user invokes pull on a project with unstaged edits to a
  tracked file
- **THEN** execution is refused with a failure notice naming the action,
  and the working tree is unchanged

#### Scenario: Untracked files do not block push

- **WHEN** the user invokes push on a project whose only outstanding files
  are untracked
- **THEN** the push runs, because untracked files are not uncommitted
  changes to tracked state

#### Scenario: Non-git project cannot pull or push

- **WHEN** the user invokes pull or push on a project whose root is not a
  git directory or whose solution disabled git management
- **THEN** execution is refused with a failure notice naming the action

### Requirement: Git operations complete out of band and report by action id

Because git subprocesses exceed the request deadline, the service SHALL
acknowledge a pull, push, worktree create, worktree delete, worktree sync,
or project sync invoke immediately — the accepted reply settles the
request/reply exchange at once — and run the tracked-clean gate and the
git work off the service's sequential message-handling path. On completion
the service SHALL publish an outcome notification carrying the action id,
the status observed for each repository the run examined, and, on failure,
the refusal or failure reason; the notification SHALL NOT depend on the
original request/reply exchange, which is already settled. The outcome
SHALL surface as a notice naming the action, including gate refusals
discovered during the background run.

#### Scenario: Slow pull does not time out the invoke

- **WHEN** the user invokes pull and the network operation runs longer than
  the request deadline
- **THEN** the invoke is acknowledged immediately, the service keeps
  processing other messages while it runs, and no late-reply failure is
  recorded

#### Scenario: Failed push surfaces its reason

- **WHEN** a background push is rejected by the remote
- **THEN** a notice appears naming the push action with the rejection
  reason, and no repository state changed

#### Scenario: Tracked changes refuse out of band

- **WHEN** the user invokes pull on a project with uncommitted tracked
  changes and the background tracked-clean check finds them
- **THEN** the invoke is acknowledged immediately, a failure notice naming
  the pull action arrives once the check completes, and the repository is
  untouched

#### Scenario: Worktree creation completes out of band

- **WHEN** the user creates a worktree for a git-managed project and the
  git worktree add runs long
- **THEN** the invoke is acknowledged immediately, the worktree appears in
  the snapshot with a change notification once the add completes, and other
  messages are processed while it runs

### Requirement: Git work does not delay other services

System git subprocesses SHALL NOT run on the service's message-handling
execution flow: the work SHALL be handed off so that messages for other
services continue to be processed while a git command runs. A git command
against a repository with hundreds of thousands of files in flight SHALL
NOT delay a message sent to another service by more than normal handler
latency.

#### Scenario: Another service stays responsive during a large-repo status

- **WHEN** the tracked-clean check of a large repository is in flight
- **THEN** messages sent to other services are processed with normal
  handler latency, agent output keeps flowing, and the layer's timers keep
  firing while the check runs

#### Scenario: Snapshot assembly does not hold the handler thread

- **WHEN** a snapshot is produced for a workspace whose projects need git
  worktree listing
- **THEN** messages to other services are processed while the listing
  runs, and the listing result still reaches the snapshot that requested it

### Requirement: Worktrees are created under the workspace directory

Creating a worktree for a git-managed project SHALL run the system git
worktree add for that project and place the working copy under the
workspace's `.balabala.worktrees` directory with a name derived from the
requested ref and sanitized for path safety. The worktree SHALL appear in
the snapshot beneath its project, discovered from git's own worktree
metadata rather than a parallel manifest. Creation SHALL be refused for a
project that is not git-managed.

#### Scenario: Created worktree appears under its project

- **WHEN** the user creates a worktree for a git-managed project
- **THEN** the working copy exists under the workspace's
  `.balabala.worktrees` directory and the snapshot lists the worktree
  beneath that project

#### Scenario: Non-git project cannot create a worktree

- **WHEN** the user invokes create worktree on a project whose root is not
  a git directory
- **THEN** execution is refused with a failure notice naming the action

#### Scenario: Worktree list comes from git metadata

- **WHEN** a worktree was registered for the project outside this
  application and the snapshot is read
- **THEN** that worktree is listed beneath its project, because the
  registered set is discovered from git's own worktree metadata

### Requirement: Worktree deletion requires no running agent and git's own cleanliness check

Deleting a worktree SHALL be refused while any agent session — in any
state, including exited — is rooted in the owning project's root or that
worktree's path, so deletion clears the session list first. Otherwise it
SHALL run the system git worktree remove without force, so git's own
cleanliness check decides: a worktree with modified or untracked files
stays in place. A successful deletion removes the working copy and its
git worktree metadata.

#### Scenario: Running agent blocks deletion

- **WHEN** the user deletes a worktree of a project that has a session in
  the starting or running state
- **THEN** deletion is refused with a notice and the worktree is untouched

#### Scenario: Exited session in the worktree blocks deletion

- **WHEN** the user deletes a worktree whose only session has exited
- **THEN** deletion is refused with a notice naming the session, and the
  worktree is untouched

#### Scenario: Exited session in the owning project blocks deletion

- **WHEN** the user deletes a worktree of a project whose only session has
  exited
- **THEN** deletion is refused with a notice naming the session, and the
  worktree is untouched

#### Scenario: Dirty worktree is refused by git's check

- **WHEN** the user deletes a worktree that contains an uncommitted file
- **THEN** git's cleanliness check refuses the removal, the directory and
  its metadata remain, and the failure is surfaced as the action's notice

#### Scenario: Clean idle worktree is removed

- **WHEN** the user deletes a clean worktree of a project with no agent
  sessions at all
- **THEN** the working copy and its git worktree metadata are removed and
  the snapshot no longer lists it

### Requirement: Worktree syncs from its project

The worktree sync action SHALL merge the project's current HEAD into that
worktree, running out of band after an immediate acknowledgement, and SHALL
execute only when the worktree's tracked state is clean — the project's own
working tree does not gate this direction because the merge never modifies
it. On conflict the action SHALL fail with a notice naming the conflicted
files and leave the repository in its unfinished-merge state.

#### Scenario: Clean worktree receives the project's commits

- **WHEN** the user invokes the worktree sync on a worktree whose tracked
  state is clean and whose branch has diverged from the project
- **THEN** the invoke is acknowledged immediately, the merge runs in the
  background, a completion notice naming the action reports the merge
  result, and the worktree's HEAD contains the project's HEAD afterwards

#### Scenario: Dirty worktree refuses the sync

- **WHEN** the user invokes the worktree sync on a worktree with
  uncommitted tracked changes
- **THEN** a failure notice naming the action reports the tracked-changes
  reason, the repository is untouched, and the worktree's row badges dirty

#### Scenario: Merge conflict surfaces files and leaves the merge open

- **WHEN** the merge conflicts because both sides changed the same lines
- **THEN** a failure notice naming the action lists the conflicted files,
  the worktree's row badges conflict rather than dirty, and the repository
  remains in its unfinished-merge state for the user to resolve

#### Scenario: Non-git-managed project refuses the sync

- **WHEN** the user invokes the worktree sync for a project that is not
  git-managed or whose solution has git management turned off
- **THEN** a failure notice naming the action arrives and no repository is
  touched

### Requirement: Project fast-forwards from a worktree

The project's from-worktree sync action SHALL fast-forward the project's
branch from the selected worktree's HEAD and SHALL execute only when all
four gates hold: the project's tracked state is clean, the worktree's
tracked state is clean, the worktree's HEAD contains the project's HEAD,
and the worktree's HEAD is ahead by at least one commit. A failed gate
SHALL surface as the action's failure notice with no repository change.

#### Scenario: Ahead worktree fast-forwards the project

- **WHEN** the user picks a worktree that is tracked-clean, contains the
  project's HEAD, and is ahead of it by commits, with the project also
  tracked-clean
- **THEN** the invoke is acknowledged immediately, the background run
  fast-forwards the project's branch, a completion notice naming the action
  reports it, and both rows badge clean afterwards

#### Scenario: Missing project commits direct back to the worktree sync

- **WHEN** the picked worktree does not contain the project's HEAD because
  the project advanced or the histories diverged
- **THEN** a failure notice naming the action directs the user to run the
  worktree-side sync first, and no repository is touched

#### Scenario: Equal heads refuses as a no-op

- **WHEN** the picked worktree's HEAD equals the project's HEAD
- **THEN** a failure notice naming the action reports there is nothing to
  sync, and no repository is touched

#### Scenario: Dirty side refuses and badges dirty

- **WHEN** either the project or the picked worktree has uncommitted tracked
  changes
- **THEN** a failure notice naming the action reports which side is dirty,
  that side's row badges dirty, and no repository is touched

### Requirement: Repository status surfaces on nodes

Every git outcome event SHALL carry the status observed for each repository
the run examined — clean, dirty, or conflict — and the overview SHALL render
it as a badge on that repository's row. A row whose status has never been
observed SHALL badge as unknown, and conflict SHALL be distinct from dirty:
an unfinished merge, not merely uncommitted changes. Repositories not
examined by the run SHALL keep their previous badge.

#### Scenario: Successful run badges clean

- **WHEN** a git action completes successfully after its gates passed
- **THEN** every repository the run examined badges clean on its row

#### Scenario: Gate refusal badges dirty

- **WHEN** a tracked-clean gate refuses an action
- **THEN** the refusing repository's row badges dirty, distinct from the
  initial unknown state

#### Scenario: Conflict badges conflict

- **WHEN** a merge run ends in conflict
- **THEN** the affected row badges conflict, a state visually distinct
  from both clean and dirty

#### Scenario: Fresh overview starts unknown

- **WHEN** the overview opens before any git outcome has been observed
- **THEN** repository rows badge unknown until an outcome event arrives

### Requirement: Solutions file stores plain paths

Project paths persisted to `balabala.solutions.json` SHALL be stored in
plain form — without the Windows extended-length (`\\?\`) prefix that path
canonicalization produces — and the loader SHALL normalize historical
entries that carry the prefix, so a saved path and its loaded identity
compare equal. The file is user-editable plain JSON whose path values
SHALL round-trip unchanged through save and load.

#### Scenario: Saved path is plain

- **WHEN** a project rooted at a Windows path is added through a flow that
  canonicalizes paths and the solutions file is written
- **THEN** the file contains that path without any `\\?\` prefix

#### Scenario: Historical prefixed entries normalize on load

- **WHEN** an existing solutions file contains a `\\?\`-prefixed path and
  the workspace loads
- **THEN** the loaded project resolves to the same identity as its plain
  form, so submitting the same project again is treated as a no-op rather
  than a duplicate
### Requirement: Path removal requires no session under the project

A configure request whose supplied project-path list omits a currently stored
path SHALL be rejected while any session of any status — including exited —
anchors under the removed project's root or one of its registered worktree
paths; the rejection SHALL name the blocking session and leave state
unchanged. With no anchoring session, the removal SHALL apply. Hand-edited
files are not gated at load: this gate covers the configuration operation.

#### Scenario: Removal blocked by a running session

- **WHEN** a configure request removes a path under whose root a running
  session anchors
- **THEN** the request is rejected, the rejection names that session, and
  the stored paths are unchanged

#### Scenario: Removal blocked by an exited session

- **WHEN** the only session under the removed root has exited
- **THEN** the request is still rejected until that session no longer
  anchors there

#### Scenario: Worktree sessions block removal of their project

- **WHEN** a session anchors under one of the removed project's registered
  worktree paths
- **THEN** the request is rejected and names that session

#### Scenario: Sessions of other projects do not block

- **WHEN** sessions anchor under other projects' roots or worktrees and none
  under the removed project
- **THEN** the removal applies and only that path's project leaves the tree

### Requirement: Project membership changes preserve worktree registrations

Removing a project path from a solution SHALL NOT delete or forget its
registered worktrees: their registrations remain keyed by the project root.
Adding the same path again — to any solution — SHALL restore the project's
worktree rows from those registrations without re-registering them.

#### Scenario: Re-adding a path restores its worktrees

- **WHEN** a path with two registered worktrees is removed and later added
  again
- **THEN** its project row reappears with the same two worktree rows

#### Scenario: Removal deletes nothing on disk

- **WHEN** a path is removed from a solution
- **THEN** its worktree directories and their registrations remain intact
