# Spec Delta

## MODIFIED Requirements

### Requirement: Injected tool names never collide with reserved names

An injected tool name that equals a pi built-in tool name SHALL be rejected
before the session starts, SHALL NOT reach the model, and SHALL be logged with
the rejection reason; the session SHALL start without that tool. The `mcp__`
prefix SHALL be reserved to the MCP subsystem: an `mcp__<server>__<tool>` name
contributed by the MCP subsystem SHALL be accepted, while any other injected
tool carrying that prefix SHALL be rejected on the same terms.

#### Scenario: A reserved name never reaches the model

- **WHEN** a non-MCP injected tool name collides with a built-in name or
  carries the `mcp__` prefix
- **THEN** the host rejects that entry with a named reason, the session
  starts without it, and the rejection is logged

#### Scenario: MCP subsystem names are accepted

- **WHEN** the MCP subsystem contributes a tool named
  `mcp__blender__get_scene_info`
- **THEN** the name is accepted into the injected manifest and reaches the
  model
