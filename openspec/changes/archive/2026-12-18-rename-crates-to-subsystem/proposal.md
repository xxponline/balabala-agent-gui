# Proposal

## Why

7 个 crate 顶着 `-service` 后缀，但这个后缀描述的是**当前实现形态**（有没有
`service` 块）而不是稳定的业务切分：`file-service` 只有 service 块、
`dialog` / `notice` / `detail-content` 只有 vm+view 所以裸名、
`asset-service` 三块全有。块会随时间增删（dialog 以后加 service、
file-service 以后去掉 service 都合理），名字不该跟着实现形态改。

同一次清理里还有两处名不副实：`contracts` crate 只剩跨域共享词汇 + `Payload`，
文档却仍写「按服务分目录（agent、asset…）」，且各 crate 自带的 `contract`
块与它构成近名碰撞；测试脚手架存在 `testkit` / `test_support` /
`test_fixtures` 三种叫法。先把命名规范钉死，后续结构动作才有参照。

## What Changes

- **BREAKING**：10 个域 crate 统一改为 `-subsystem` 后缀 — 7 个改名
  （`agent-subsystem`、`asset-subsystem`、`workspace-subsystem`、
  `missive-subsystem`、`file-subsystem`、`lua-language-subsystem`、
  `cpp-language-subsystem`）+ 3 个原本裸名的补后缀
  （`detail-content-subsystem`、`dialog-subsystem`、`notice-subsystem`）。
- **BREAKING**：`contracts` → `shared-vocab`，`contracts::shared::*`
  拍平为 `shared_vocab::*`（`payload` 保留子模块位）。
- **BREAKING**：7 个 openspec capability id 同步改名
  （`agent-service` → `agent-subsystem` 等），与 crate 名继续一对一。
- 确立命名规范 v1（crate 名规则、内部块名白名单、测试脚手架命名、
  Cargo 元数据、注释不引已退役 crate）。
- 机械项：7 个 crate 补 `description`；14 处 `version = "0.1.0"` 改
  `version.workspace = true`；`detail-content` 的 `test_fixtures` 改名
  `testkit`；清理 21 处化石 crate 名注释（`service-core` 等）与 1 处
  `lua-service` 残名。
- **明确不在范围**：root `src/` 内部目录名（`src/view/shell` 等）、
  `<X>Domain` 句柄改名、crate 内部块的增删、任何运行时行为。

## Capabilities

### New Capabilities

- `crate-naming`: workspace crate 与 crate 内块的命名规范 — 域/基建二分、
  `-subsystem` 后缀判据、块名白名单、测试脚手架命名、Cargo 元数据完整性。

### Modified Capabilities

- `logging`: 「Tag identifies the emitting crate」的场景里示例 crate 名
  `agent-service` → `agent-subsystem`（tag 由 module path 首段派生，随
  crate 改名自动变成 `agent-subsystem`）。
- `project-model`: 「Solution creation via the SolutionConfig tab」场景正文
  里 `asset-service` 引用改为 `asset-subsystem`。
- `workspace-overview`: 「Project session creation」需求正文里
  `agent-service` 引用改为 `agent-subsystem`。

> 7 个 capability id 的目录改名（`openspec/specs/<old>` → `<new>`）是结构性
> 维护动作，不改变任何 requirement 文本，因此不进 delta spec，落在 tasks。

## Impact

- **代码**：`crates/` 下 10 个目录改名 + `contracts` 名；`Cargo.toml`
  （root + 各 crate 的 path 依赖）、约 270 处 `use` / 路径引用、大量注释。
- **openspec**：`openspec/specs/` 下 7 个 capability 目录改名；新增
  `openspec/specs/crate-naming/spec.md`。`Docs/` 与各 `lib.rs` 的引用同步。
- **依赖图**：无变化（改的只有名字，边一条不动）。
- **行为**：零变化。唯一可观测差异是日志 `tag` 从 `agent-service` 变成
  `agent-subsystem`（由 module path 派生，已在 `logging` delta 里记账）。
