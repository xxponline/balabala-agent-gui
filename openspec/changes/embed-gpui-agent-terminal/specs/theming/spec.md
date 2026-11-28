# Spec Delta

## REMOVED Requirements

### Requirement: Terminal default colors follow the theme

**Reason:** cell 网格消亡——"默认前景/背景 = 空格子与未着色文本"
的语义只存在于 vt100 屏幕模型；控制台换代为原生组件渲染（agent-shell
ADDED "原生控制台渲染"），无网格、无空格子、无会话字节色透传通路。

**Migration:** 控制台底色与文字色由框架全局主题驱动（组件随
gpui_kit 全局 Theme 取色，见 MODIFIED "Session content colors follow the
active theme"）；面板 chrome 底色/边框仍由 "Chrome surfaces are
theme-consistent" 覆盖；会话事件流中的语义色（工具卡状态色、通知色）
由上游 `gpui-agent-terminal` 按主题调色板解析，不经过 ANSI 索引。

### Requirement: ANSI palette is theme-appropriate

**Reason:** ANSI 0-15 调色板与 xterm 256 色立方映射是 vt100 解析层的
专属概念——组件不再解析 ANSI 序列，该映射层随渲染管线一并删除。

**Migration:** 上游 `gpui-agent-terminal` "独立窗口主题三模式"以
pi 同源语义 token（light/dark 双调色板）驱动工具卡/通知/bash/滚动条
配色；宿主嵌入形态以框架全局主题注入为准（上游规格已含此口径）。
主题切换后已渲染内容随全局主题重绘的可观察行为，由该上游需求覆盖。

## RENAMED Requirements

- FROM: `### Requirement: Session content colors follow the injected theme`
- TO: `### Requirement: Session content colors follow the active theme`

## MODIFIED Requirements

### Requirement: Session content colors follow the active theme

Session-rendered content whose colors are designed by the session interface
(tool-card panel backgrounds, scrollbar track/thumb, code-block syntax
highlighting) SHALL render legibly in the active theme: the console
component reads the application's framework-global theme, so this content
follows every theme switch automatically. There SHALL be no separate
injection channel — spawning a session or changing the theme SHALL NOT
require re-providing a color set. Session-emitted semantic colors (status,
errors, diffs) SHALL resolve against the active theme's palette.

#### Scenario: Light theme receives light color set

- **WHEN** the application runs in the light theme and a session shows
  tool-card panels and syntax-highlighted code
- **THEN** those panels and highlights render in theme-matching colors,
  legible on the light console background

#### Scenario: Theme change updates live sessions

- **WHEN** the theme switches (system appearance change or user preference)
  while sessions are running
- **THEN** all resident consoles and their tool cards, scrollbars, and
  syntax highlighting re-render in the new theme without restarting any
  session or losing scroll position

#### Scenario: No injection on spawn

- **WHEN** a new session is spawned under the active theme
- **THEN** its content renders in the active theme immediately, with no
  host color-set provisioning step
