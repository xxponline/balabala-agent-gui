# Tasks

## 1. 目录与包元数据

- [x] 1.1 用 `git mv` 改 11 个目录：`agent-service→agent-subsystem`、`asset-service→asset-subsystem`、`workspace-service→workspace-subsystem`、`missive-service→missive-subsystem`、`file-service→file-subsystem`、`lua-language-service→lua-language-subsystem`、`cpp-language-service→cpp-language-subsystem`、`detail-content→detail-content-subsystem`、`dialog→dialog-subsystem`、`notice→notice-subsystem`、`contracts→shared-vocab`；验证 `ls crates` 为 14 项新名、`git status` 显示全是 rename
- [x] 1.2 改 14 个 `crates/*/Cargo.toml` 的 `package.name`、根 `Cargo.toml` 与各 crate 的 path 依赖行（含 `contracts` → `shared-vocab`）；验证 `grep -rn '= { path' Cargo.toml crates/*/Cargo.toml` 中不再出现旧名
- [x] 1.3 在根 `Cargo.toml` 的 `[workspace.package]` 加 `version = "0.1.0"`，14 处改 `version.workspace = true`；给 7 个缺 `description` 的 crate（agent/asset/detail-content/dialog/file/notice/workspace，均用新名）各补一行中文描述；验证 `grep -c 'version.workspace = true' crates/*/Cargo.toml` 全部为 1、`grep -L '^description' crates/*/Cargo.toml` 为空
- [x] 1.4 跑 `cargo check --workspace` 让 `Cargo.lock` 重写 workspace 成员条目；验证 `cargo metadata --no-deps --format-version 1 | python3 -c "import json,sys; print(sorted(p['name'] for p in json.load(sys.stdin)['packages']))"` 输出 14 个新名

## 2. 源码路径机械替换

- [x] 2.1 替换 7 个 `-service` crate 的两种形态：连字符（`agent-service` … `cpp-language-service`）与下划线（`agent_service` … `cpp_language_service`）→ `*-subsystem` / `*_subsystem`（`crates/`、`src/`、`tests/`、根 `Cargo.toml` 与各 `Cargo.toml` 注释）；验证 `cargo check --workspace --tests` 通过
- [x] 2.2 替换三个裸名 crate 只在路径位：`dialog::`、`use dialog`、`dialog_subsystem`、`Cargo.toml` 的 `dialog = { path`（同法处理 `notice`、`detail_content`），不做全词替换；验证 `cargo check --workspace --tests` 通过且 `git diff --stat` 无大面积无关文本改动
- [x] 2.3 拍平 `contracts::shared::*` → `shared_vocab::*`、`contracts::payload::*` → `shared_vocab::payload::*`，并改 `crates/shared-vocab/src/lib.rs` 去掉 `shared` 一层导出与过时的「按服务分目录（agent、asset…）」描述；验证 `cargo check --workspace --tests` 通过且 `grep -rn 'contracts::' --include='*.rs' crates src tests` 为空
- [x] 2.4 更新 `crates/logging/src/entry.rs` 的 tag 断言（`agent_service::shell` → `agent_subsystem::shell`，期望 tag `agent-service` → `agent-subsystem`）与 `funnel.rs` 里同源的 target 字面量；验证 `cargo test -p logging` 通过

## 3. 机械清理项

- [x] 3.1 `crates/detail-content-subsystem/src/test_fixtures.rs` 改名 `testkit.rs`，同步 `lib.rs` 的 `mod testkit;` 与内部文档引用；验证 `cargo test -p detail-content-subsystem` 通过且 `find crates -name 'test_fixtures.rs'` 为空
- [x] 3.2 清理 21 处化石 crate 名注释（`service-core` / `service-manager` / `service-plugin` / `example-plugin` / `view-model-layer`）与 `lua-service` 残名，改写成现行 crate 名或显式标注为历史；验证 `grep -rn 'service-core\|service-manager\|service-plugin\|example-plugin\|view-model-layer\|lua-service\b' --include='*.rs' --include='Cargo.toml' crates src tests` 无「当现存 crate 写」的命中
- [x] 3.3 检查各 crate `lib.rs` 顶部「形态对齐 `agent-service` / 同构 `workspace-service`」类文档句已随 2.1 更新且无残旧名；验证 `grep -rn 'service` *::\|`asset-service`\|`missive-service`' crates/*/src/lib.rs` 为空

## 4. openspec 与 Docs 同步

- [x] 4.1 `git mv` 7 个 capability 目录（`openspec/specs/agent-service` → `agent-subsystem` 等 7 个 `*-service`），并改每个 `spec.md` 首行 `# <id> Specification`；验证 `ls openspec/specs | grep -- '-service$'` 为空且 `openspec list --specs` 显示新 id
- [x] 4.2 `Docs/` 与 `README.md` 中 7 处 `agent-service` 等引用同步为新名；验证 `grep -rn 'agent-service\|asset-service\|workspace-service\|missive-service\|file-service\|lua-language-service\|cpp-language-service' Docs README.md` 无现存引用残留（历史叙述显式标注）

## 5. 集成验证

- [x] 5.1 `cargo test --workspace` 全绿（含 logging tag、agent/dialog/notice/detail-content 的 view 与 vm 测试）
- [x] 5.2 `openspec validate rename-crates-to-subsystem --strict` 通过
- [x] 5.3 终检：`grep -rn 'agent_service\|asset_service\|workspace_service\|missive_service\|file_service\|lua_language_service\|cpp_language_service\|detail_content::' --include='*.rs' crates src tests` 为空；`ls crates` 14 项符合规范（10 个 `-subsystem` + 4 个基建）

## Workflow follow-up

- 归档本 change（`openspec archive rename-crates-to-subsystem`）后，delta 合并
  产生 `openspec/specs/crate-naming/spec.md` 并更新 `logging` / `project-model`
  / `workspace-overview` 三个 spec 的引用文本。
