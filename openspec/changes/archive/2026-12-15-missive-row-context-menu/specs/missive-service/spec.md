# Spec Delta

## ADDED Requirements

### Requirement: Published missive rows declare an open action

The service SHALL attach to every missive row it publishes a single action
descriptor offering `打开`, marked as executed by the view, with the
display label owned by the service. The descriptor SHALL ride the published
snapshot the view already reads, so building a row's menu requires no
round trip to the service. Activating it SHALL send the service no invoke
message.

#### Scenario: Every published row carries the descriptor

- **WHEN** the service publishes a snapshot containing active and finished
  missives
- **THEN** each row in both sides carries exactly one action descriptor
  labelled `打开` and declared as view-executed

#### Scenario: Menu builds from the snapshot without a round trip

- **WHEN** the view reads the published snapshot to build a row's context
  menu
- **THEN** the descriptor is already present in that snapshot and no
  message is sent to the service to obtain it

#### Scenario: Activating the action sends no invoke

- **WHEN** the view carries out the descriptor's action
- **THEN** no invoke message reaches the missive service
