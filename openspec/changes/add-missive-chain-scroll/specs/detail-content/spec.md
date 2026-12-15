# Spec Delta

## ADDED Requirements

### Requirement: Chain content beyond the pane height is scrollable

When the rendered chain body — members, dividers, and the answering
surface — is taller than the chain viewer pane, the chain viewer SHALL
make it vertically scrollable so any part of it, including the tail
answering surface, can be brought into view. Scrolling SHALL only
change the visible portion: the displayed content and the behavior of
visible members and the answering surface are unchanged. Loading and
error pages SHALL not become scroll regions.

#### Scenario: A long chain scrolls to its tail

- **WHEN** a chain renders taller than the chain viewer pane
- **THEN** the chain body scrolls vertically and the last member and the
  chain-tail answering surface can be brought into view

#### Scenario: A fitting chain displays in full

- **WHEN** the rendered chain fits within the pane height
- **THEN** the whole chain including the answering surface is visible
  without scrolling

#### Scenario: Scrolling changes only the visible portion

- **WHEN** the user scrolls a chain body whose content exceeds the pane
- **THEN** the displayed chain content is unchanged and visible members
  and the answering surface keep their existing interactions

#### Scenario: Loading and error pages stay fixed

- **WHEN** the chain entry is in the loading or failed state
- **THEN** that page fills the pane as before and offers no scroll region
