# Proposal

## Why

A solution's two configuration flags — whether its projects register into the
asset service, and whether git management is enabled — can only be changed
after the fact, by right-clicking the solution row. The add-solution form
collects nothing but a path, and the create path hardcodes both flags to
enabled, so a user who wants a project kept out of the asset tree (or not git
managed) must create it "wrong" and then correct it in two separate toggles.
Creation should carry the same specification the rest of the system already
honors.

## What Changes

- The SolutionConfig tab gains two checkboxes — 注册到资产树 and git 管理 —
  both defaulting to checked, matching the current hardcoded behavior and the
  file's missing-flag default.
- `CreateReq` carries `register_to_asset_manager` and `git_enabled` as
  `Option<bool>` (same shape as `ConfigureReq`); `None` means unspecified and
  resolves to enabled on the service side.
- `on_create` persists the requested values instead of the hardcoded
  `true`/`true`.
- Unchanged by design: `create_is_noop` stays path-only (duplicate paths are
  already blocked by the form's uniqueness precheck, so a duplicate create
  with different flags is unreachable from the UI), and the right-click
  configure toggles remain the way to change flags after creation.

## Capabilities

### New Capabilities

(none)

### Modified Capabilities

- `project-model`: the "Solution creation via the SolutionConfig tab"
  requirement gains the two creation-time configuration flags — form
  presence, defaults, and the persisted item carrying the specified values
  (including the scenario where an unregistered project stays out of the
  asset tree on creation).

## Impact

- **Code**: `crates/solution-service` (`CreateReq`, `on_create`),
  `src/app.rs` (`request_create_solution`), `src/solution_config` (form UI),
  plus their tests (`panel_tests.rs`, `service.rs` create/idempotency tests,
  `app.rs` submit-seam tests).
- **Contracts**: in-process `CreateReq` gains two fields — all construction
  sites must be updated (5 known call sites).
- **Specs**: one delta under `project-model`; `solution-service` idempotency
  and `asset-service` registration requirements are untouched.
- **No behavior change** for callers that leave the new fields unspecified:
  defaults match today's hardcoded values, and legacy files load unchanged.
