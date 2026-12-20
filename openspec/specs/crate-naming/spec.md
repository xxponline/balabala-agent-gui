# crate-naming Specification

## Purpose

workspace 内 crate 与 crate 内部块、测试脚手架、Cargo 元数据的命名规范：
让 crate 名描述稳定的业务切分而不是易变的实现形态，并让 openspec
capability id 与 crate 名保持一对一。

## Requirements

### Requirement: Domain crates carry the subsystem suffix

`crates/` 下承载业务域的 crate SHALL 命名为 `<domain>-subsystem`；基础设施
crate SHALL 不带该后缀。判据只看「是不是业务域」，不看它当前含哪几个块：
`service` / `vm` / `view` / `contract` 块的增删 SHALL NOT 触发 crate 改名。

#### Scenario: A domain crate is named with the suffix

- **WHEN** 一个新的业务域 crate 加入 `crates/`
- **THEN** 它的 package 名为 `<domain>-subsystem`

#### Scenario: Block composition changes do not rename the crate

- **WHEN** `dialog-subsystem` 新增一个 `service` 块，或 `file-subsystem`
  删除它的 `service` 块
- **THEN** 两者 crate 名保持不变

#### Scenario: Infrastructure crates stay bare

- **WHEN** 查看基础设施 crate（`logging`、`core`、`core-ui`）
- **THEN** 它们的名字不带 `-subsystem` 后缀；原 `op-schema` /
  `service-config` / `shared-vocab` 已并入 `core`，不再作为独立 crate 存在

### Requirement: Crate name matches its capability id

每个域 crate 的 package 名 SHALL 等于它在 `openspec/specs/` 下对应的
capability id（同一 kebab 字符串），二者一一对应、同步改名。

#### Scenario: Spec directory mirrors the crate name

- **WHEN** 列出 `crates/` 下所有 `-subsystem` 目录名与 `openspec/specs/`
  下的 capability id
- **THEN** 每个域 crate 名在 capability id 里有同名条目，反之亦然

### Requirement: Block names come from a fixed vocabulary

crate 内表示「块」的模块 SHALL 取名自固定词表：`contract`、`service`、
`vm`、`view`、`types`。块之外的模块 SHALL 用描述其职责的名词，并登记在
规范例外清单里。

#### Scenario: A new block uses a vocabulary name

- **WHEN** crate 内新增一个块
- **THEN** 其模块名取自 `contract` / `service` / `vm` / `view` / `types`

#### Scenario: Non-block modules are nouns

- **WHEN** crate 内需要块之外的模块（如 `store`、`git`、`forward`、
  `local_file`）
- **THEN** 模块名是描述职责的名词，且已列入例外清单

#### Scenario: Infrastructure crates name their parts by responsibility

- **WHEN** 查看基础设施 crate `core` 与 `core-ui` 的模块
- **THEN** 它们用描述职责的名词（`vocab`、`schema`、`config`、`contract`、
  `skeleton`；`panel`），不是业务域的块词表，且已列入例外清单

### Requirement: Test scaffolding names are fixed

crate 内私有、只在 `cfg(test)` 下编译的测试替身 SHALL 住在名为 `testkit`
的模块；需要被下游 crate 测试复用的测试支撑 SHALL 住在名为 `test_support`
的模块，并由名为 `test-support` 的 Cargo feature 门控。

#### Scenario: Private test doubles use testkit

- **WHEN** crate 内测试需要私有替身（探针、桩、fixture）
- **THEN** 它们放在 `testkit` 模块且以 `#[cfg(test)]` 门控

#### Scenario: Cross-crate test support uses the feature

- **WHEN** 下游 crate 的测试需要复用某 crate 的测试支撑
- **THEN** 支撑代码在 `test_support` 模块，由 `test-support` feature 开启

### Requirement: Cargo metadata is complete

每个 crate 的 `Cargo.toml` SHALL 继承 `version.workspace = true`、
`edition.workspace = true` 与 `[lints] workspace = true`，并 SHALL 带一行
`description` 说明该 crate 的角色。

#### Scenario: Every crate inherits workspace metadata

- **WHEN** 检查任一 `crates/*/Cargo.toml`
- **THEN** 它含 `version.workspace = true`、`edition.workspace = true`、
  `[lints] workspace = true` 与 `description`

### Requirement: Comments do not cite retired crates

活跃代码与 `Cargo.toml` 注释 SHALL NOT 再把已不在 workspace 内的 crate 名
写作现存实体（历史沿革若必须提及，须显式标注为历史）。

#### Scenario: No fossil crate names remain

- **WHEN** 在 `crates/`、`src/` 与各 `Cargo.toml` 注释中搜索
  `service-core`、`service-manager`、`service-plugin`、`example-plugin`、
  `view-model-layer`
- **THEN** 不再出现把上述名字当现存 crate 的引用
