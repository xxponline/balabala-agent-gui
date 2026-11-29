# Spec Delta

## MODIFIED Requirements

### Requirement: Term-rate section mirrors the stderr metrics

The term-rate debug section SHALL display, refreshed at least once per second
while visible, the same metrics as the periodic report emitted through the
logging system: input-to-frame echo latency (average, max, sample count,
misses), frame-to-paint latency (average, max, sample count), feed and render
rates, frame size (average and max KB), time since last feed, and average
render cost.

#### Scenario: Section shows current metrics

- **WHEN** the user opens the term-rate section while the app is rendering frames
- **THEN** the section shows non-zero feed and render rates matching the periodic log report

### Requirement: Term-rate section reads without consuming

The section SHALL read a snapshot produced by the reporting path; it SHALL
NOT consume or reset the underlying counters, and the periodic report
through the logging system SHALL continue unchanged while the section is open.

#### Scenario: Opening the section does not disturb counting

- **WHEN** the user opens and closes the term-rate section repeatedly
- **THEN** the periodic log report continues with uninterrupted sample windows
