# Proposal

## Why

`ticket` 是工单/issue 系统的通用词，出现在本工程系统文档中时容易被误读为
"工单系统"；而该域记录的真实语义是"信件"——发件人 → 收件人、正文、链式
前驱。改称 `missive`（书信）与语义一致，且全仓库零撞名（`missive` 此前
从未在仓库任何位置出现过）。

## What Changes

- **BREAKING** 总线 kind 族 `ticket.*` → `missive.*`（14 个常量），服务
  实例名 `"tickets"` → `"missive"`（进程内总线，无外部 wire 兼容面）
- **BREAKING** 存储文件 `<workspace>/.balabala.tickets.db` →
  `.balabala.missive.db`，表 `tickets` → `missives`，索引
  `idx_tickets_prev` → `idx_missives_prev`；不做数据迁移（全机器唯一
  现存库 0 行，硬改名 + 显式清理孤儿文件）
- crate `tickets-service` → `missive-service`（目录、包名、
  `tickets_service::` 导入全量），全部 `Ticket*` / `tickets_*` 标识符 →
  `Missive*` / `missives_*`
- UI 文案：View 菜单 `Tickets` → `Missives`；右槽面板标题 `票券` →
  `书信`；debug 节 id/title `tickets` → `missives`；面板与元素 id 同步
- 规格：能力 `ticket-service` → `missive-service`、`ticket-view` →
  `missive-view`（旧能力需求全量退役迁入）；`app-menu-bar`、
  `debug-console`、`dock-layout`、`op-schema` 中的 ticket 表述同步修订
- 历史：归档目录 `2026-12-01-add-tickets-service` →
  `2026-12-01-add-missive-service`，其内 9 个文件与代码注释中的 change
  引用一并改名（原文由既有 git 提交完整保留）

## Capabilities

### New Capabilities

- `missive-service`: 书信域的总线服务：记录形态、四态生命周期与
  服务端因果链不变量、契约动词、发布视图快照、可替换存储抽象后的
  持久化（原 `ticket-service` 全量改名迁入）
- `missive-view`: 右槽书信面板：默认显示活跃书信、按需展开已完成、
  工作区内作用域与空态（原 `ticket-view` 全量改名迁入）

### Modified Capabilities

- `ticket-service`: 全部 8 条需求退役 —— 能力改名为 `missive-service`，
  需求随迁，行为不变
- `ticket-view`: 全部 4 条需求退役 —— 能力改名为 `missive-view`，
  需求随迁，行为不变
- `app-menu-bar`: `View menu carries right-slot panel items` 中
  `Tickets` 菜单项 → `Missives`，`ticket-view` 签 → `missive-view` 签
- `debug-console`: 4 条 ticket section 需求改名/改述为 missive section
  （2 条 RENAMED + 3 条 MODIFIED；另 1 条因需求头与场景标题同时更名，
  按 REMOVED+ADDED 重新签发，行为不变）
- `dock-layout`: `Right dock renders by default` 中 `ticket-view` 面板
  → `missive-view` 面板
- `op-schema`: 场景标题 "Ticket operations have specs" → "Missive
  operations have specs"（该需求按 REMOVED+ADDED 重新签发为 "Each
  operation has a published spec"，内容不变）；`Schema validation is
  shape-only` 中 "no ticket is stored" → "no missive is stored"

## Impact

- 代码：`crates/tickets-service`（→ `crates/missive-service`）、
  `crates/op-schema`（注释与示例）、`src/{app,menu,service_layer,
  shell/mod,shell/tickets_tests,debug/mod,debug/panel_tests,menu_tests}.rs`、
  `Cargo.toml` / `Cargo.lock`
- 存储：工作区 DB 文件名与表名（无迁移；孤儿
  `.balabala.tickets.db` 显式确认 0 行后清理）
- 规格：`openspec/specs/` 6 个能力文件 —— 本 change 以 delta 表达，
  归档 sync 时落地
- 历史：`openspec/changes/archive/2026-12-01-*` 目录名与内容
- 不在范围：`ref/` 下的外部仓库、git 历史中的既有提交、状态枚举值
  （`new / processing / PhaseDone / Done` 不变）、`from.id` / `to.id`
  的 opaque 语义（不变）、右槽布局与生命周期行为（不变）
