# Tasks

## 1. crate 目录与包名改名

- [x] 1.1 `git mv crates/tickets-service crates/missive-service`；改 workspace
      `Cargo.toml`（member 路径、依赖名、change 注释）与 crate 内
      `Cargo.toml`（`name = "missive-service"`、description）；全量
      `tickets_service::` → `missive_service::`（src 14 处 + crate 内）。
      验证：`cargo check --workspace` 通过且
      `grep -rn "tickets_service" src crates Cargo.toml` 零命中。
- [x] 1.2 测试文件改名 `src/shell/tickets_tests.rs` → `missives_tests.rs`
      及 `#[path]` 声明。验证：`cargo check --workspace --all-targets`
      通过。

## 2. 契约与总线层改名

- [x] 2.1 `contract.rs` 内 14 个 kind 常量值 `"ticket.*"` → `"missive.*"`
      （create/update/claim/complete/finalize/delete/op_reply/watch/
      changed/get_state/set_workspace/store_done/workspace_opened/unknown），
      注释同步。验证：`cargo test -p missive-service contract` 相关用例
      （原 `ticket.*` 字面量断言全部改为 `missive.*` 后通过）。
- [x] 2.2 实例名改名：`register_contract("tickets", …)` / `load("tickets")`
      等处 → `"missive"`（`src/service_layer.rs` 注册、加载、订阅、镜像
      字段注释），debug section id/title `"tickets"` → `"missives"`
      （`src/debug/mod.rs`）。验证：`cargo test --lib service_layer` 通过
      （instance 相关断言同步改名）。

## 3. 存储层改名与孤儿文件清理

- [x] 3.1 `store/mod.rs` 的 `db_path` → `.balabala.missive.db`；`sqlite.rs`
      `SCHEMA_V1` 表 `tickets` → `missives`、索引 `idx_tickets_prev` →
      `idx_missives_prev`（`SCHEMA_VERSION` 保持 1）；`lib.rs`/`contract.rs`
      注释中的文件名同步。验证：`cargo test -p missive-service store` 通过
      （库路径、表名断言同步改名）。
- [x] 3.2 孤儿空壳清理：对
      `/Users/b.f.peng/Documents/Projects/balabala/.balabala.tickets.db`
      执行 `SELECT COUNT(*) FROM tickets`，**确认 0 行后**删除该文件；
      非 0 行则停下报告（D2 需回退为迁移方案）。验证：文件不存在，
      `ls` 确认。

## 4. 标识符全量改名（crate + src）

- [x] 4.1 crate 内 `Ticket*` → `Missive*`（`TicketService`、
      `TicketSnapshot`、`TicketInfo`、`TicketStore`、`TicketContract`、
      `TicketHost`、`TicketsPanel`、`TicketsDebugView`、`TicketsDebugHost`、
      `NewTicket`、`TicketPatch`…）与 `ticket_*`/`tickets_*` 字段、函数、
      测试名。验证：`cargo test -p missive-service` 全绿（原 42 用例，
      测试函数名同步改）。
- [x] 4.2 src 接线改名：`src/{app,menu,service_layer,shell/mod,shell/
      missives_tests,debug/mod,debug/panel_tests,menu_tests}.rs` 中
      `Ticket*` 标识符、`ShowTicketsPanel` → `ShowMissivesPanel`、
      `AppTicketHost` → `AppMissiveHost`、`AppTicketsDebugHost` →
      `AppMissivesDebugHost`、`submit_ticket_*` → `submit_missive_*`。
      验证：`cargo check --workspace --all-targets` 通过且
      `grep -rn "Ticket" src crates/missive-service` 零命中。

## 5. UI 文案改名（中文与英文分批）

- [x] 5.1 中文批次：`票券` → `书信` 全量（crate panel/view 及 src 注释，
      93 处/17 文件；含空态文案「新建的书信会出现在这里」）。
      验证：`grep -rn "票券" src crates` 零命中，且
      `cargo test -p missive-service panel view` 通过（`test_text`
      断言同步改为「书信」）。
- [x] 5.2 英文批次：菜单项 `"Tickets"` → `"Missives"`（`src/menu.rs`）、
      面板/元素 id `tickets-*` → `missives-*`（panel.rs 的
      `tickets-empty/tickets-list/tickets-header/tickets-title/tickets-count/
      tickets-root/tickets-finished-header`）、`BasePanel::id`
      `"ticket-view"` → `"missive-view"`、debug 节标题。
      验证：`cargo test --lib menu` 中 `["Assets", "Missives"]` 断言通过，
      `grep -rn '"Tickets"\|tickets-' src crates/missive-service` 零命中。

## 6. 注释引用与历史归档改名

- [x] 6.1 代码注释中 `change add-tickets-service` → `change add-missive-service`
      （Cargo.toml、crate 全模块头注释、src 各接线注释）。
      验证：`grep -rn "add-tickets-service" src crates Cargo.toml` 零命中。
- [x] 6.2 archive 改名（口径 B）：`git mv openspec/changes/archive/
      2026-12-01-add-tickets-service openspec/changes/archive/
      2026-12-01-add-missive-service`，目录内 9 文件 ticket→missive
      （含 `add-tickets-service` → `add-missive-service`）全量替换。
      验证：`grep -ri "ticket" openspec/changes/archive/2026-12-01-*`
      零命中且 `openspec validate --archived` 通过。

## 7. 全量验证

- [x] 7.1 `cargo fmt`（仅本改动涉及的文件）+ clippy — **evidence**: 本改动
      涉及的 21 个 .rs 文件 `rustfmt --edition 2024 --check --config
      skip_children=true` 全绿（HEAD 自身在 rustfmt 1.10.0 下即非
      fmt-clean，故按任务口径只查改动文件）；`cargo clippy -p
      missive-service -p op-schema --all-targets` 零告警 exit 0
      （`print_stdout`/`print_stderr` deny 配置 diff 为 0，保持不动）；
      `cargo clippy --workspace --all-targets` exit 101（service-plugin
      两处 print 撞 deny + 其余既有告警）已在纯 HEAD `git stash` 后复现，
      属基线问题非本 change 引入，已挂帐 `Docs/pending-decisions.md`
      「生产运行时散落的 println!/print! 清理」。
- [x] 7.2 `cargo test --workspace`：210/213 基线不退（3 个为 HEAD 已复现
      的既有失败：`embed_attach_mounts_component`、
      `unrelated_output_keeps_selection`、`worktree_button_click_...`）。
      验证：失败集合与基线完全一致。
- [x] 7.3 `openspec validate rename-tickets-to-missive --strict` +
      `openspec validate --specs` 全绿。
      验证：两条命令 exit 0。
- [x] 7.4 残留清零：`grep -ri ticket` 排除 `target/`、`.git/`、`ref/`
      （符号链接外部仓库）、`openspec/specs/`（归档 sync 时随 delta
      更新）、本 change 目录 → 0 命中。验证：命令输出为空并记录排除项。

## Workflow follow-up

- Archive the change after the project's review requirements are satisfied
  (`/opsx-archive`：sync 六个 delta 含两能力退役 → 归档目录
  `archive/2026-12-02-rename-tickets-to-missive/`）。
- Sync 后复跑 `openspec validate --specs --strict`，并对全仓库（此时
  `openspec/specs/` 也已改名）做一次无排除的 `grep -ri ticket` 终检。
- Verify the archived result.
