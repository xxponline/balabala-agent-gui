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

### Requirement: A visible scrollbar shows the chain's scroll range

When the chain body overflows the pane, the chain viewer SHALL show a
vertical scrollbar along the right edge of the pane, following the
scroll-hint presentation used by the text and markdown viewers. When
the rendered chain fits the pane, no scrollbar SHALL be shown.
Dragging the thumb SHALL scroll the chain body only.

#### Scenario: An overflowing chain shows its scrollbar

- **WHEN** the chain body is taller than the chain viewer pane and the
  user scrolls it
- **THEN** a vertical scrollbar appears at the pane's right edge and
  its thumb represents and tracks the visible portion of the chain

#### Scenario: A fitting chain shows no scrollbar

- **WHEN** the rendered chain fits within the pane height
- **THEN** no scrollbar is shown

#### Scenario: The scrollbar moves only the chain body

- **WHEN** the user drags the scrollbar thumb of an overflowing chain
- **THEN** only the chain body's visible portion moves and the
  displayed chain content and its interactions are unchanged
