# Design

## Context

`add-tickets-service` 已落地（crate `tickets-service`、kind 族 `ticket.*`、
存储 `<ws>/.balabala.tickets.db`、右槽票券签、debug `tickets` 节、主 spec
`ticket-service`/`ticket-view`）。本 change 是一次**全层纯改名**：行为零
变化，`ticket` → `missive`（中文 UI 票券 → 书信）。动机见 proposal.md - Why。

已核实的约束：

- 总线为进程内，`ticket.*` kind 与实例名 `"tickets"` 均不落盘、无外部
  wire 兼容面；实例名不持久化（service-config 的 `.balabala.<id>.json`
  票券服务没有配置节）。
- 全机器唯一现存 DB `/Users/b.f.peng/Documents/Projects/balabala/
  .balabala.tickets.db`：`user_version=1`、`tickets` 表 **0 行**（16KB 空壳）。
- `ref/` 下为符号链接指向外部仓库（git/pi-shell-rs/zed），`grep -r` 默认
  不跟随，且不属于本工程；README、`Docs/`、`plugins/`、`tests/`、`.pi/`
  零命中。
- OpenSpec 校验器约束（本次实测发现）：**MODIFIED 不允许改场景标题** ——
  改名会被判为"丢失场景"直接 ERROR；`RENAMED` 只改需求头，场景名仍须与
  主 spec 一致。跨节规则：ADDED+REMOVED 同名 → ERROR，不同名 → 合法。

## Goals / Non-Goals

**Goals:**

- 仓库内（含 archive 与注释中的 change 引用）`ticket` 术语清零，命名全层
  统一为 `missive` / `Missive` / `missives` / 书信。
- DB 文件、表、索引硬改名，零迁移（数据面已被证实为空）。
- 改名后 `cargo test --workspace`、`clippy`、`openspec validate --strict`
  全绿，且 `grep -ri ticket` 在约定范围内零残留。

**Non-Goals:**

- 不改任何行为：状态机、因果链、四态、视图双面语义、菜单/面板交互均不变。
- 不动 `ref/` 外部仓库与 git 历史中的既有提交（原文由 `336adc3` 保留）。
- 不迁移旧 DB 文件名下的数据（0 行，无数据可迁）。
- 不改状态枚举值（`new/processing/PhaseDone/Done`）与 `from.id`/`to.id`
  的 opaque 语义。

## Decisions

### D1 分层改名映射（六层全改，逐层口径一致）

| 层 | 从 | 到 |
|---|---|---|
| crate | `crates/tickets-service`、包名 `tickets-service`、`tickets_service::` | `crates/missive-service`、`missive-service`、`missive_service::` |
| 标识符 | `Ticket*`（40× `TicketSnapshot` 等）、`tickets_*`/`ticket_*` 字段 | `Missive*`、`missives_*`/`missive_*` |
| 总线 | 14 个 kind `ticket.*`、实例名 `"tickets"` | `missive.*`、`"missive"` |
| 存储 | `.balabala.tickets.db`、表 `tickets`、`idx_tickets_prev` | `.balabala.missive.db`、表 `missives`、`idx_missives_prev` |
| UI | 菜单 `Tickets`、面板 `票券`（93 处/17 文件）、debug id/title `tickets`、element ids `tickets-*` | `Missives`、`书信`、`missives`、`missives-*` |
| 规格/历史 | spec 能力 `ticket-service`/`ticket-view`、archive 目录与内容、注释 `change add-tickets-service` | `missive-service`/`missive-view`、`2026-12-01-add-missive-service`、`change add-missive-service` |

复数标识保留列表语义（`MissivesPanel`、`MissivesDebugView`、
`ShowMissivesPanel`），与"一屏多条"一致；单数用于 crate/实例/kind 前缀，
对齐 `asset-service` / `register_contract("asset")` 惯例。英文菜单标签取
`Missives`（对齐中文书信的复数列表感）。

备选：曾考虑只改用户可见层、保留内部标识 `Ticket*` —— 否决，两套术语并存
正是本次要消除的混淆源。

### D2 DB 硬改名、零迁移

改 `store/mod.rs` 的 `db_path` 拼接与 `sqlite.rs` 的 `SCHEMA_V1`
（`CREATE TABLE missives` + `idx_missives_prev`），`SCHEMA_VERSION` 保持 1
—— 文件名即命名空间，新文件从 v1 起建，无旧 schema 需升级。唯一现存空壳
文件在实施任务中**显式确认 0 行后删除**（不静默处理用户文件）。

备选：写 `user_version=2` 迁移（RENAME TABLE + 文件改名）—— 否决，为 0 行
数据引入迁移分支违背"迁移只增不改"的 schema 纪律的本意（那是为真实数据
准备的）。

### D3 spec 能力改名 = 退役旧能力 + 新建能力（`retire_capabilities`）

OpenSpec 没有"能力目录改名"操作，采用与 `file-tree` → `asset-overview`
一致的先例：

- `specs/missive-service|missive-view/spec.md`：`## Purpose` + 全量 ADDED
  （内容为原需求的逐字改名版，场景随之改名）。
- `specs/ticket-service|ticket-view/spec.md`：全量 REMOVED，每条
  Reason（能力整体更名，行为不变）+ Migration 指向新能力同名需求。
- `.openspec.yaml` 置 `retire_capabilities: true` —— 否则 sync 会把
  REMOVED-only delta 判为 sync-blocked（`asset-service` change 有同款
  注释先例）。

### D4 场景标题改名必须走 REMOVED+ADDED（校验器硬约束）

实测 `openspec validate --strict` 拒绝在 MODIFIED 中改场景标题（判为
丢场景）。两处受影响：

- `debug-console` "Created ticket appears in the published view" —— 所属
  需求头本身也要改名 → 该需求整体 REMOVED + ADDED（其余 3 条走
  RENAMED×2 + MODIFIED×3，场景名不含 ticket 可保留）。
- `op-schema` "Ticket operations have specs" —— 所属需求头不变 → 该需求
  REMOVED + ADDED，新头顺带改为 `Each operation has a published spec`
  （ADDED 与 REMOVED 不同名，跨节合法；内容逐字保留）。

备选：MODIFIED 里同时保留新旧两个场景名以绕过校验 —— 否决，会在主 spec
落下重复场景，校验通过但语义脏。

### D5 archive 整体改名（已确认口径 B）

`openspec/changes/archive/2026-12-01-add-tickets-service` →
`2026-12-01-add-missive-service`，目录内 9 文件 ticket→missive 全量替换；
代码注释中的 `change add-tickets-service` 引用同步改为
`change add-missive-service`。历史原文不丢：git 提交 `336adc3` 仍可查到
改名前状态。

### D6 验证策略：grep 清零 + 三层测试

- 残留检查：`grep -ri ticket` 排除 `target/`、`.git/`、`ref/`（外部符号
  链接仓库）与本 change 目录自身 → 0 命中。
- `cargo fmt`（仅限本改动文件）、`cargo clippy`（新 crate 零告警，
  `print_stdout`/`print_stderr` deny 保持）、`cargo test --workspace`
  （基线 210/213，3 个为 HEAD 上已复现的既有失败）。
- `openspec validate rename-tickets-to-missive --strict` +
  `openspec validate --specs` 全绿。

## Risks / Trade-offs

- [改名幅度大（~708 处标识符 + 17 文件中文文案），机械替换可能误伤] →
  按 D1 分层逐层替换并逐层跑测试；中文 `票券`→`书信` 单独一批，避免与
  标识符替换交叉。
- [`grep -ri ticket` 残留检查可能被注释里的历史 change 名干扰] →
  注释引用随 D5 一并改名；`ref/`（符号链接外部仓库）明确排除并在任务里
  写明排除理由。
- [空壳 DB 删除是唯一触碰用户文件的动作] → 任务中先 `SELECT COUNT(*)`
  确认 0 行再删，非 0 则停下报告（此时 D2 需回退为迁移方案）。
- [REMOVED+ADDED 重签发使需求在 delta 里"换了头"] → Reason/Migration
  逐条写明"行为不变、仅场景/需求头更名"，同步后主 spec 阅读连续。
- [归档改名使历史 commit 里的路径失效] → 接受（口径 B 的既定代价）；
  `git log --follow` 与原 commit `336adc3` 提供追溯。

## Migration Plan

1. 本 change 为纯改名，无部署/回滚概念；回滚 = `git revert` 单提交。
2. 开发机上的孤儿空壳 `.balabala.tickets.db` 按 D2 显式清理。
3. 实施完成后 `/opsx-archive`：sync 六个 delta（含两个能力退役）→ 归档
   目录 `archive/2026-12-02-rename-tickets-to-missive/`。

## Open Questions

- 无（英文标签 `Missives`、复数标识、archive 口径 B 均已在探索阶段确认）。
