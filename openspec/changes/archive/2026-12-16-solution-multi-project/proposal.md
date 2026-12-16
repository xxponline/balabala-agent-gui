# Proposal

## Why

`simple` — the only solution type v1 ships — is welded one item to one
project: the item's single `path` is at once the solution root, the project
root, and the solution's identity. Grouping several related projects under
one solution is impossible without hand-editing `balabala.solutions.json`,
and every "group" ends up as a pile of twin-named rows. The snapshot and
view layers are already one-to-many (`SolutionNode.projects`,
`SolutionRow.projects`); only the file contract and the expansion step are
pinned to one. Unpinning them also pays off the root cause logged in
`Docs/pending-decisions.md` § solution 重命名/移动 — the path was only an
identity because the item had no other candidate.

## What Changes

- **BREAKING** (internal contract) `SolutionItem::Simple` carries `name`
  (the solution's identity) and `paths: [...]` — one project per path —
  instead of a single `path`. The tree identity becomes
  `solution://<name>`, the row label `name · simple`. The two configuration
  flags stay solution-level and apply to the whole group.
- Legacy files keep loading: a singular `path` reads as `paths: [path]`;
  a missing `name` derives from `paths[0]`'s last segment. Saves write the
  new shape — the file converges lazily.
- The SolutionConfig tab's create mode gains a name input and a path list
  (N rows, each with the existing precheck vocabulary — empty, exists,
  duplicate within the item and across solutions). Edit mode turns the
  read-only path row into an add/remove list; one submission carries both
  flags and the full paths list, value-semantics and idempotent.
- Removing a path is gated strictly, mirroring worktree deletion: while
  any session of any status (including Exited) anchors under the removed
  project root or one of its worktrees, the submission is rejected and
  names the blocking session. No project leaves the tree while a session
  can no longer be seen under it.
- **BREAKING** (spec) The requirement "Solution path is an identity, not an
  editable field" is superseded: `name` is the identity (renaming stays out
  of scope), paths are editable membership. Project display names stay
  path-derived and may repeat across projects; the root path is the
  project's identity.
- Hand-edited files fail load on duplicate `name` values or duplicate
  project paths, following the existing load-failure discipline (structured
  error, workspace not opened).
- A simple solution's projects stay a flat parallel set — no dependency
  edges. The DAG check stays dormant until dependency declarations or
  module references exist; requirement wording that assumed "multiple
  projects" alone activates it is corrected.

## Capabilities

### New Capabilities

(none)

### Modified Capabilities

- `project-model`: the solutions file contract (name + paths, legacy
  fallbacks); the type registry expands one `simple` item to N projects;
  load failure gains the per-path and duplicate-name cases; the creation
  form collects name + path rows; the edit form manages path membership
  (superseding the path-identity requirement); the structure-shape
  requirement clarifies repeated display names and the dormant DAG check.
- `workspace-overview`: solution row identity and label derive from `name`;
  the project rows under a solution follow the `paths` order.
- `workspace-service`: a configure request carries both flags and the full
  paths list (idempotent by value); a strict session gate blocks path
  removal while any session anchors under the project or its worktrees;
  load errors cover the new failure cases.
- `center-tabs`: the SolutionConfig tab's edit dedup identity derives from
  `solution://<name>`; the create form's fields become name + path list.

## Impact

- `crates/workspace-service`: `contract.rs` (`SolutionItem`,
  `ConfigureReq`, action vocabulary), `loader.rs` (parse / expand /
  validation), `service/` (configure tail + removal gate), `vm/` and
  `view/` (rows, labels, SolutionConfig panel create + edit).
- `src/project_model` (`files.rs` solutions-file helpers, `model.rs` v1
  comments) and app-side tests referencing `SolutionItem`'s old shape.
- `Docs/pending-decisions.md` § solution 重命名/移动: root cause resolved;
  the entry narrows to name-field rename only.
- Test surface: workspace-service contract / loader / service / vm /
  panel tests.
