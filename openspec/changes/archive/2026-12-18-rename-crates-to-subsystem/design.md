# Design

## Context

动机见 `proposal.md - Why`。影响方案的结构事实：

- **crate 是垂直切片，四区是横向分层**：`asset-service` 同时含服务区的
  `service` 块、模型区的 `vm` 块、界面区的 `view` 块；`Docs/glossary.md`
  的「界面区 / 模型区 / 宿主能力 / Service 区」切的是横轴。任何后缀词都不能
  与「区/层」混同。
- **依赖图无环且浅**：最深层 `detail-content → missive-service →
  agent-service → dialog`。改名不改边。
- **13/14 crate 名 = openspec capability id**（唯一例外 `contracts`，无对应
  capability）。`openspec/specs/` 下有 7 个 `*-service` capability 目录，内文
  另有 4 处 requirement 文本引用 crate 名（`logging` 2 处、`project-model`
  1 处、`workspace-overview` 1 处）。
- **已占用词汇（不可用作后缀）**：`component`（UI 组件，rs 注释 174 次，
  `gpui-component` / `gpui_component as component`）、`context`（`kameo::
  message::Context` / gpui `AppContext`）、`feature`（Cargo features）、
  `zone`（glossary 四区）、`core`（退役的 `service-core`）、`module`/
  「模块」（每个 `lib.rs` 的「模块划分（一个域 = 三块）」已用指块）。
- **日志 tag 由 module path 首段派生**（`crates/logging/src/entry.rs`
  `tag_for`）：crate 改名会自动把 tag 从 `agent-service` 变成
  `agent-subsystem`。

## Goals / Non-Goals

**Goals:**
- crate 名描述稳定的业务切分，块增删不改名
- crate 名与 capability id 保持一对一
- 块名、测试脚手架、Cargo 元数据各自一条可 grep 校验的规则

**Non-Goals:**
- 不改 root `src/` 的内部目录名（`src/view/shell`、`src/host` 等）
- 不改 `<X>Domain` 句柄名（`AssetDomain`、`DialogDomain` …）
- 不增删任何块、不动依赖边、零运行时行为变化
- 不重写归档 change 里的历史引用

## Decisions

### D1 后缀选 `-subsystem`

| 候选 | 结论 |
|---|---|
| `-subsystem` | **采用**：与「四区」正交（子系统 = 纵切），仓内零撞词（spec 3 处均指「其他子系统」），block 增删无关 |
| `-domain` | 备选：复用 glossary「域」；与 9 个句柄 `<X>Domain` 同义反复（`asset_domain::AssetDomain`） |
| `-service` | 现状，弃：把实现形态写进名字 |
| `-module` | 弃：撞 Rust `mod` 与「模块划分」的块级用法 |
| `-component` | 弃：撞 gpui-component / UI 组件语义，且这些 crate 并非 UI 组件 |
| `-context` / `-feature` / `-zone` / `-layer` / `-core` | 弃：撞词或语义错（crate 横跨三区） |
| 去后缀 + `crates/domains/` 目录分组 | 备选：零新词但 `file`/`agent` 辨识度低 |

唯一代价是长度（`detail-content-subsystem` 24 字符），接受。

### D2 10 个域 crate 全部带后缀，不设例外

原本裸名的三个（`detail-content` / `dialog` / `notice`）本来就是域 crate
（有 vm 与 view），一并加后缀，否则「裸名 = 无 service 块」的旧二分残留。
基建 crate（`logging` / `op-schema` / `service-config` / `shared-vocab`）
不带后缀。`lua-language-subsystem` / `cpp-language-subsystem` 保留
`language`（表达「语言索引」类别，且与 spec id 同词）。

### D3 `contracts` → `shared-vocab` 并拍平

`contracts` 只剩跨域共享词汇（`ActionDesc` / `ActionChild` / `ExecutedBy`
+ session 词汇 + id 约定，`shared.rs`）与类型擦除载荷（`payload.rs`）。
各 crate 现自带 `contract` 块，`contracts::shared::X` 与
`workspace_subsystem::contract::X` 构近名碰撞。改为 `crates/shared-vocab`，
`contracts::shared::X` → `shared_vocab::X`，`payload` 留为子模块
（`shared_vocab::payload::Payload`）。消费方 5 个（agent / asset /
workspace / missive / root），约 38 处 use。

### D4 capability id 同步改名

7 个 `*-service` capability 目录 `git mv` 成 `*-subsystem`，spec 首行标题
跟着改。这属于 `openspec/specs/` 维护动作，**不以 delta spec 表达**（delta
无法表达能力改名，且工具明确要求不移动/改名 capability）。requirement 文本
里引用 crate 名的 3 个 capability 走 delta：

| capability | requirement | 改动 |
|---|---|---|
| `logging` | Tag identifies the emitting crate | 示例 crate 名 → `agent-subsystem` |
| `project-model` | Solution creation via the SolutionConfig tab | 场景正文 `asset-service` → `asset-subsystem` |
| `workspace-overview` | Project session creation | 需求正文 `agent-service` → `agent-subsystem` |

新 capability `crate-naming` 承载规范本身。

### D5 块名词表与例外清单

块名白名单：`contract` / `service` / `vm` / `view` / `types`。其余模块登记为
名词例外：`agent-subsystem`（`inject`、`launch_env`、`pairing`、`rpc_io`、
`session`）、`file-subsystem`（`local_file`）、`missive-subsystem`
（`content`、`forward`、`ops`、`store`）、`workspace-subsystem`（`git`、
`lifecycle`、`loader`、`valid_checker`）、`dialog-subsystem` 与
`notice-subsystem`（`client`），以及测试模块 `testkit` / `test_support`。
不强制把这些散模块塞进五块——它们不改变「crate 是子系统」的判据。

### D6 测试脚手架与测试文件

私有替身 `testkit`（`#[cfg(test)]`，现有 agent/dialog/notice/workspace 四处
已如此）；跨 crate 复用 `test_support` + feature `test-support`（cpp 现状）。
`detail-content` 的 `test_fixtures` 是孤立第三种叫法 → 改名 `testkit`。
测试文件保持现状：块级入口 `tests.rs`，专项 `<主题>_tests.rs`。

### D7 Cargo 元数据

`workspace.package` 增 `version = "0.1.0"`，14 个 crate 改
`version.workspace = true`；补 7 条 `description`（agent/asset/detail-content/
dialog/file/notice/workspace）。`[lints]` 与 `edition` 已统一，不动。

### D8 迁移方式：机械替换 + 编译兜底

Rust 侧每个 crate 有两种形态都要换：包名连字符形态
（`agent-service` → `agent-subsystem`，出现在 `Cargo.toml`、注释、文档）与
路径下划线形态（`agent_service` → `agent_subsystem`，出现在 `use` 与
`::` 路径）。`dialog` / `notice` 是常用词，**只替换下划线形态 + `::` 路径 +
`Cargo.toml` 依赖行**，不做全词替换。目录用 `git mv` 保历史。
`Cargo.lock` 由 `cargo check` 重写 workspace 成员条目。

## Risks / Trade-offs

- [误替换常用词 `dialog`/`notice`] → 限定为 `dialog::`、`notice::`、
  `use dialog`、`Cargo.toml` 的 `dialog = { path` 等路径位；替换后
  `git diff --stat` 与 `cargo check` 兜底。
- [日志 tag 从 `agent-service` 变 `agent-subsystem`，旧日志文件里 tag 不同]
  → tag 仅作分组显示，历史文件照常可读；`logging` delta 已记账。
- [capability id 改名后历史 change/文档引用旧名] → 接受为历史，只改活跃
  `openspec/specs/` 与 `Docs/`；归档 change 不改。
- [大规模机械替换与在飞工作冲突] → 当前无 in-flight change（`openspec list`
  为空）；整次改名一次落完，单 commit 可回滚。
- [`contracts` 拍平影响 5 个消费方] → 机械，`cargo check` 全覆盖。

## Migration Plan

1. `git mv crates/<old> crates/<new>`（10 域 + `contracts` → `shared-vocab`）
2. `Cargo.toml`：根 `members` 无需改（`crates/*`）、根依赖 path、各 crate
   的 path 依赖、包 `name`、`workspace.package.version`、7 条 `description`
3. 源码机械替换（连字符 + 下划线两种形态；`shared_vocab` 拍平 + `payload`
   子模块路径），`cargo check` 通过
4. 机械项：`detail-content` `test_fixtures` → `testkit`；清理化石 crate 名
   注释（21 处）+ `lua-service` 残名；`crates/logging/src/entry.rs` 的
   tag 断言跟随
5. `openspec/specs/` 7 个目录 `git mv` + 首行标题；`Docs/` 引用同步
6. `cargo test` + `openspec validate rename-crates-to-subsystem`

回滚：逐条可逆（无持久化数据、无协议变化）；整次单 commit revert 即可。

## Open Questions

- 日志查看器是否需要把旧 tag `agent-service` 显示映射到
  `agent-subsystem`？可延后，不影响本次改名与规范落地。
