# Spec Delta

## MODIFIED Requirements

### Requirement: Default-open dispatch through a unified backend

The center slot's tab model SHALL own the single backend entry point for
opening center tabs. It SHALL accept a wrapped object (an absolute path
plus its kind) from a source slot, select the first registered handler
that claims the object, and open the handler's panel as a new center tab
appended after the console and activated. When no registered handler
claims the object, the backend SHALL do nothing visible. Every center-tab
opening in the application — file objects, debug sections, settings and
configuration panels, form tabs — SHALL route through this single
deduplicating entry; no tab family SHALL maintain a parallel
open-and-focus routine.

#### Scenario: .rs file opens a viewer tab

- **WHEN** a wrapped object for `/a/proj/src/main.rs` is submitted to the
  backend
- **THEN** the first claiming handler's panel opens as a new center tab and
  becomes the active tab

#### Scenario: Unclaimed object opens nothing

- **WHEN** a wrapped object for a directory or for a file no handler claims
  is submitted to the backend
- **THEN** no tab is created, no existing tab changes, and the center slot
  looks unchanged

#### Scenario: Non-file tab families share the same entry

- **WHEN** a debug section, a settings panel, or a form tab is opened while
  the console is the only center tab
- **THEN** it opens appended after the console and activated through the
  same backend entry, and the console remains the first tab

## ADDED Requirements

### Requirement: Tab identities are one namespaced model

The tab model SHALL represent every openable tab as a distinguished
identity (file path, section id, config panel id, form id, or equivalent)
within one model, so that identity spaces cannot collide and dedup
semantics are declared per tab family rather than implied by separate
lookup tables.

#### Scenario: Equal strings from different families stay distinct

- **WHEN** a file path and a section identifier happen to be the same
  string and both are opened
- **THEN** two independent tabs exist, each deduped within its own family

#### Scenario: Dedup is per tab family

- **WHEN** an object is submitted whose identity already has an open tab in
  the same family
- **THEN** the existing tab is selected instead of a second tab being
  created

### Requirement: Tab bookkeeping survives tab close through the model

The open-tab ledger SHALL live in the center-slot tab model, not in view
objects. Closing a tab SHALL remove its ledger entry through a
model-visible callback so the same object can be reopened, and the ledger
SHALL always agree with the actual center layout after any open, close, or
focus sequence — including closes that race a queued tab effect.

#### Scenario: Ledger follows the layout after close

- **WHEN** the user closes any tab family's tab
- **THEN** the model's ledger drops the entry, a reopen creates a fresh
  tab, and no stale handle or phantom entry remains

#### Scenario: Ledger self-corrects when a queued effect misses

- **WHEN** a close effect reaches a tab the user already closed by hand
- **THEN** the effect is dropped silently and the ledger still agrees with
  the tabs actually present in the center slot
