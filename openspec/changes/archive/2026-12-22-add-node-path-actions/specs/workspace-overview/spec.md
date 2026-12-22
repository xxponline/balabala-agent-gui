# Spec Delta

## ADDED Requirements

### Requirement: Project and worktree row path actions

Right-clicking a project row or a worktree row SHALL list, after its existing
entries, a copy-path entry and a reveal-in-file-manager entry, both declared
view-executed. Activating copy-path SHALL write the row's absolute path to the
clipboard; activating reveal SHALL locate that path in the system file manager.
Neither entry SHALL send the service an invoke message. Solution and agent rows
SHALL NOT carry these entries.

#### Scenario: Menu lists both path entries

- **WHEN** the user right-clicks a project row or a worktree row
- **THEN** the menu lists its existing entries followed by 「复制路径」 and
  「在 Finder 显示」, built from the snapshot with no message sent to the service

#### Scenario: Copy path writes the row's absolute path

- **WHEN** the user activates 「复制路径」 on project row `foo` rooted at
  `/Users/me/code/foo`
- **THEN** the clipboard holds `/Users/me/code/foo`

#### Scenario: Copy path on a worktree writes the worktree path

- **WHEN** the user activates 「复制路径」 on worktree row `feat-x` at
  `/Users/me/ws/.balabala.worktrees/feat-x`
- **THEN** the clipboard holds `/Users/me/ws/.balabala.worktrees/feat-x`

#### Scenario: Reveal locates the row's path in the file manager

- **WHEN** the user activates 「在 Finder 显示」 on a project or worktree row
- **THEN** the system file manager opens with that row's directory selected,
  matching the behavior of the asset tree's entry of the same label

#### Scenario: Path entries send no invoke message

- **WHEN** the user activates either path entry on a project or worktree row
- **THEN** the workspace service receives no invoke message and no action
  notice is raised

#### Scenario: Solution and agent rows carry no path entries

- **WHEN** the user right-clicks a solution row or an agent row
- **THEN** its menu carries no copy-path or reveal entry
