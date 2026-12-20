# Spec Delta

## MODIFIED Requirements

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
