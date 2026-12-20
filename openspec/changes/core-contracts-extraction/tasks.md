# Tasks

## 1. `core` / `core-ui` 脚手架与依赖门禁

- [x] 1.1 新建 `crates/core`（模块 `vocab` / `schema` / `config` / `contract`，`Cargo.toml` 依赖仅 `serde`、`serde_json`、`tokio`（仅 `runtime::Handle`），继承 workspace metadata + `description`）与 `crates/core-ui`（模块 `panel`，依赖 `core` + `gpui-kit`，无 `-subsystem` 后缀）；验证 `cargo build -p core -p core-ui` 通过、`openspec` 的 `crate-naming` 检查项成立。
- [x] 1.2 加依赖门禁：`#[cfg(test)]` 检查断言 `core/src/contract/**` 源文件不出现 `kameo`、`oneshot`、`tokio::`（端口签名只用 std Future + serde 数据）；`core` 依赖不许有 `gpui-kit` / `logging` / `pi-shell-rs`（**注**：T1 spike 通过后，`core` 折叠 facade 依赖 `tokio/kameo/log/serde/serde_json` 由 3.4 修订，原「core 不含 kameo/log」的表述作废）。

## 2. 基建 crate 并入 `core`

- [x] 2.1 `shared-vocab` → `core::vocab`：搬 `crates/shared-vocab/src/*`（`SessionId`/`ActionDesc`/`ExecutedBy`/payload 等）为 `core/src/vocab/`，`core::vocab` 先 re-export，随后把全部 `use shared_vocab::` 改 `use core::vocab::`；验证 `cargo test -p core --lib`（vocab 现有测试全过）与 `cargo test --workspace` 编译通过后删除 `crates/shared-vocab` 并确认 `cargo build --workspace` 绿。
- [x] 2.2 `op-schema` → `core::schema`、`service-config` → `core::config`：原文件与测试迁入，调用点改 `core::schema::` / `core::config::`；验证 `cargo test -p core` 覆盖原 `op-schema`/`service-config` 测试，`cargo build --workspace` 后删除两旧 crate，`cargo test --workspace` 绿。
- [x] 2.3 `src/vm/settings.rs` 的 `AppSettings` / `SettingsHandle` / `resolve_agent_bin` 迁 `core::config::settings`（宿主侧保留薄 re-export 或直接改 use；行为不变）；验证 `resolve_agent_bin` 优先序单测随迁通过、`cargo test --workspace` 绿（宿主 `src/vm/settings.rs` 许可缩减为薄壳或删除）。
- [x] 2.4 跨域纯数据归位 `core::vocab`：`PanelKind`（原 `TabKind`）、`PanelKey`（原 `TabKey`）、`Slot`、`OpenObject`（原 `src/view/center/mod.rs`）、`AssetKind`（原 `asset-subsystem::contract`），全部 serde owned；宿主 `src/vm/tabs.rs` / `src/view/center/mod.rs` 留 re-export 缝；验证 `cargo test --workspace` 中 `tabs`/`center` 及 asset 测试零语义改写通过。

## 3. 端口四形态基件

- [x] 3.1 在 `core::contract` 定义 `pub type PortFuture<T> = Pin<Box<dyn Future<Output = T> + Send + 'static>>;` 与模块骨架（`agent`/`workspace`/`asset`/`lua`/`cpp`/`missive`/`file`/`detail`/`dialog`/`notice`/`tabs`/`host_ui`/`answers`/`settings`）；验证 `cargo build -p core` 且 `contract` 面无三方类型（净测/门禁 1.2）。
- [x] 3.2 迁移 `agent::inject::{AnswerOutbox, FeedbackSink}` → `core::contract::answers`，`HostAnswerPort`（`src/vm/answer.rs`）改为实现 `core::contract::answers::AnswerDeliveryPort`；`detail-subsystem` 的 `AnswerPort` 迁 core 化并保留 `inert`/宿主实现；验证 answer/ask-tool 相关测试（`cargo test -p detail-content-subsystem`、宿主 `answer`/`ask_tool` 测试）通过。
- [x] 3.3 三方类型收窄：在 `core::contract::agent` 定义 `QuitOutcome` / `Liveness` / `SessionStatus` 等 core 词汇与 `SessionIoPort` / `SessionFactoryPort`（`LaunchOpts`/`SessionLocation` 一并迁入）；`RpcSessionIo`（宿主 `src/vm/mod.rs`）做 pi 类型 ↔ core 词汇映射；验证 `agent-subsystem` 测试与宿主 `spawn_pi_session`/生命周期测试全绿，且 `core` 依赖不含 `pi-shell-rs`。
- [x] 3.4 T1 facade 落地（`Docs/core-skeleton-design.md` §1.2 / spike 报告 §S1）：`core` 折叠 `tokio`/`kameo`/`log`/`serde`/`serde_json` 并 `pub use` re-export（`app_core::{tokio,kameo,log,serde,serde_json}`）；`core-ui` 折叠 `gpui-kit` 并 `pub use gpui_kit; pub use app_core;`；`crates/core/src/gates.rs` 门禁改写为「contract 签名无三方类型」+「core 折叠 facade 依赖、禁 gpui-kit/logging/pi-shell-rs」+「facade re-export 可达」；验证 `cargo test -p core -p core-ui` 与 `cargo build --workspace` 绿。

## 4. 契约按域 trait 化（数据 + 端口 + Effect）

- [x] 4.1 `dialog` + `notice`：数据（`DialogSpec`/`Answer`/`Feedback`/`DialogId`/`NoticeSpec`/`NoticeLevel`/`NoticeFeedback`…）迁 `core::contract::{dialog,notice}`；`ReplyPort` → `DialogReplySink`、`NoticePort` → `NoticeReplySink` 命名 trait；`Show` 的 reply 改方法参数；每域 `Effect` 枚举迁 core；`DialogClient`/`NoticeClient` 退为子系统内部适配器；验证两 crate 测试与 `missive`/`agent` 中 dialog/notice 调用测试通过。同时把该域 crate 的 `use gpui_kit::`/`use kameo::`/`use tokio::`/`use log::`/`use serde::`/`use serde_json::` 改走 `app_core::…` / `core_ui::gpui_kit::…`，并从其 `Cargo.toml` 去掉这些第三方直接依赖（T1 facade 约束）。
- [x] 4.2 `file` + `detail`：`file` 数据/`OpenReply`/`FileEvent`/`Open`/`Cancel`/`Unwatch` 迁 `core::contract::file`，`PushPort`/`VmHandle` → `FileEvents`，`Open/Cancel/Watch/Unwatch` 走 `FileServicePort`（`open` 返回 `PortFuture`，`FileServiceAdapter` 实现）；`detail` 数据（`FileViewKind`/`ObjectKey`/`EntryState`/`AnswerFlow`/`EntryBody`/`EntryView`/`DetailSnapshot`/`DetailCounters`）+ `Effect::OpenTab(PanelKey)` + `DetailVm` 端口迁 `core::contract::detail`（`QueueOpener` 行为暂留）；**并前移 4.6 的 missive 数据**（`Status`/`Actor`/`ActorType`/`MissiveType`/`MissiveInfo`/`MissiveSnapshot`/`MissivesChanged`/`OpError`/`OpResult`/`ChainResult`/请求 DTO/操作 id 与 `missive_actions` 迁 `core::contract::missive`，core 追加 schemars facade）；两 crate 去第三方直接依赖（`app_core` + `gpui`(=core-ui) 别名）；验证 file 21 / detail 55 / missive 107 / core 42 测试绿。
- [x] 4.3 `asset` + `lua` + `cpp`：数据迁 `core::contract::{asset,lua,cpp}`；`WatchReq{VmHandle}`/`PushPort` → `AssetEvents`/`LuaEvents`/`CppEvents`；`AssetVm`/`AssetService`、`LuaVm`/`LuaServicePort`、`CppVm`/`CppServicePort`（含 `SearchCall` 改 `PortFuture`）trait 化；每域 `Effect` 迁 core；验证三 crate 测试与宿主对应测试通过。同时把该域 crate 的 `use gpui_kit::`/`use kameo::`/`use tokio::`/`use log::`/`use serde::`/`use serde_json::` 改走 `app_core::…` / `core_ui::gpui_kit::…`，并从其 `Cargo.toml` 去掉这些第三方直接依赖（T1 facade 约束）。
- [ ] 4.4 `workspace`：`TreeSnapshot`/`ActionInvoke`/`OpError`/`TreeChanged`/`GitOpFinished` 等数据迁 `core::contract::workspace`；`GetTree`/`OpCall{oneshot}` → `WorkspaceService::call -> PortFuture<Result<TreeSnapshot, OpError>>`；`PushPort`/`VmHandle` → `WorkspaceEvents::{push_tree, push_git}`；`ClosePort` → `core::contract::agent::SessionLifecyclePort`；`WorkspaceVm` 端口（含 `collapse_project`/`collapse_solution`）+ `Effect`；`blanket impl` 退子系统内部；验证 `workspace-subsystem` 与宿主 workspace/action 测试绿。同时把该域 crate 的 `use gpui_kit::`/`use kameo::`/`use tokio::`/`use log::`/`use serde::`/`use serde_json::` 改走 `app_core::…` / `core_ui::gpui_kit::…`，并从其 `Cargo.toml` 去掉这些第三方直接依赖（T1 facade 约束）。
- [ ] 4.5 `agent`：数据（`SessionView`/`SessionInfo`/`Template*`/`AttachOk`/`CtrlOp`/`AgentFilter`/`AgentInfo`…）迁 `core::contract::agent`；`Watch{deliver}`/`WatchTemplates{deliver}` → `AgentEvents::{on_sessions, on_templates}`；`AgentServicePort`（`create/select/close/quit/attach/query_agents/is_idle/bind_workspace/save_template/delete_template/query_templates` 返回 `PortFuture`）；`SessionsVm` 端口（tell）+ `Effect`；验证 `agent-subsystem` 与宿主 sessions/quit-intent/模板测试绿。同时把该域 crate 的 `use gpui_kit::`/`use kameo::`/`use tokio::`/`use log::`/`use serde::`/`use serde_json::` 改走 `app_core::…` / `core_ui::gpui_kit::…`，并从其 `Cargo.toml` 去掉这些第三方直接依赖（T1 facade 约束）。
- [ ] 4.6 `missive`：数据已随 4.2 前移（`MissiveSnapshot`/`OpResult`/`MissiveInfo`/状态/请求 DTO 已在 `core::contract::missive`）；本任务做 `ParsedRequest`/`WatchReq` 消息端口化 + `WatchReq`/`PushPort` → `MissiveEvents`；`OpCall{oneshot}`/`get_chain` → `MissiveServicePort`（`PortFuture`）；`MissiveVm` 端口 + `Effect`；验证 `missive-subsystem`（含 forward/dialog/notice 联调）与宿主 missive 测试绿。同时把该域 crate 的 `use gpui_kit::`/`use kameo::`/`use tokio::`/`use log::`/`use serde::`/`use serde_json::` 改走 `app_core::…` / `core_ui::gpui_kit::…`，并从其 `Cargo.toml` 去掉这些第三方直接依赖（T1 facade 约束）。

## 5. 调用点与宿主迁移

- [ ] 5.1 `src/vm/mod.rs` `Domains::bootstrap` 与各 `*Domain` 句柄：句柄改为实现/转发 core 端口 trait（`Arc<dyn XxxVm>` 可注入），构造参数与 `Watch`/`WatchReq` 接线改命名 trait 注册；保持服务直起顺序与 on_crash 行为不变；验证 `cargo test --workspace` 中生命周期/隔离/启动测试全绿。宿主侧同样把 `gpui_kit`/`kameo`/`tokio`/`log`/`serde`/`serde_json` 的 `use` 改走 `app_core::…` / `core_ui::gpui_kit::…` 并去掉根 `Cargo.toml` 对这些第三方 crate 的直接依赖。
- [ ] 5.2 宿主 `src/app.rs` 与 `src/view/**` 的契约类型路径、闭包调用（dialog/notice client 用法）改 core 端口；`TerminalApp` 字段类型不变（阶段 C 才瘦身）；验证宿主全量测试 `cargo test --bin balabala-agent-gui`（或 `cargo test --workspace`）绿。宿主侧同样把 `gpui_kit`/`kameo`/`tokio`/`log`/`serde`/`serde_json` 的 `use` 改走 `app_core::…` / `core_ui::gpui_kit::…` 并去掉根 `Cargo.toml` 对这些第三方 crate 的直接依赖。
- [ ] 5.3 `core-ui` 落 `PanelFactory` / `PanelDecl` / `PanelBuildCtx` / `BuiltPanel` 定义（依赖 `core::vocab::{PanelKind, PanelKey, Slot, OpenObject}` 与 `core::contract::host_ui::HostUiPort` 占位签名）；验证 `cargo build -p core-ui`、现有宿主 `TabRegistry` 不引用它也能编译（纯新增）。

## 6. 集成与回归验收

- [ ] 6.1 全量回归与门禁：`cargo test --workspace` 绿；`core/src/contract/**` 无 kameo/oneshot/tokio 类型出现在签名；**第三方 facade 门禁**（新增测试/脚本）：除 `core`/`core-ui` 外任何 crate 的 `Cargo.toml` 不得直接依赖 `gpui-kit`/`kameo`/`tokio`/`log`/`serde`/`serde_json`（`core` 折叠 facade 允许清单见 `gates.rs`）；每个子系统 Cargo.toml 不再依赖任何 `crates/*`（除 `core`/`core-ui`，注：本 change 仅核心契约迁完，**依赖边清零归阶段 B**，此处只确认不再依赖 `shared-vocab`/`op-schema`/`service-config`）；`openspec validate core-contracts-extraction --strict` 通过。

## Workflow follow-up

- 归档本 change 后，按 `Docs/core-skeleton-design.md` §10 阶段 B/C 分别开
  `skeleton-registration-assembly` 与 `panel-factory-view-registration`（若尚未开）。
