# Proposal

## Why

子系统之间现在有 13 条内部 crate 依赖边（`missive→agent/dialog/notice`、
`agent→dialog`、`detail→file/missive` 等），且跨域边界直接携带 kameo 消息
类型、`oneshot` 与 `Arc<dyn Fn>` 闭包。结果：域间契约被绑在 actor 框架的
实现细节上、依赖方向靠 Cargo.toml 手工维持、契约数据在多个 crate 重复定义，
任何形态的隔离（dylib 化 / 进程化）都无从谈起。

阶段 A（本 change）先把「契约」抽出来：建一个不含 gpui 的 `core` 包（并入
`shared-vocab` / `op-schema` / `service-config` 三个基建 crate），把各域
契约统一成「serde owned 数据 + 框架无关端口 trait + 每域 Effect」，并落地
`core-ui` 的面板类型定义。**行为保持不变**（wake 节拍、版本门、on_crash
不拉起、overlay、开签唯一实现、宿主动词语义全部不动）；装配方式仍是现有
`Domains::bootstrap`（留待阶段 B 换 Skeleton）。

设计依据：`Docs/core-skeleton-design.md`（v2，§1/§2/§9/§10 阶段 A）。

## What Changes

- 新增 `crates/core`（无 gpui 依赖）：
  - `vocab`：并入 `crates/shared-vocab`（`SessionId`/`ActionDesc`/`ExecutedBy`/
    payload…），并收拢跨域纯数据 `PanelKind` / `PanelKey` / `Slot` /
    `OpenObject` / `AssetKind`（serde、owned）；
  - `schema`：并入 `crates/op-schema`（`OpSpec`/校验器，行为不变）；
  - `config`：并入 `crates/service-config`（每服务一文件约定），并收拢全局
    设置词汇（`AppSettings` / `SettingsHandle` / `resolve_agent_bin`，从
    `src/vm/settings.rs` 迁入）；
  - `contract/<域>`：十个域（agent/workspace/asset/lua/cpp/missive/file/
    detail/dialog/notice）+ 宿主端口（`tabs` / `host_ui` / `answers` /
    `settings`）的 serde 数据、端口 trait 与 `Effect` 枚举。
- 契约 trait 化（四种端口形态）：
  - VM 端口 = tell 形（`&self -> bool`/`()` 仅表受理）+ 快照读口
    （`snapshot() -> Arc<…>` / `version() -> u64`）+ `take_effects()`；
  - Service / 域间请求-响应端口 = 返回 `PortFuture<T>`（`Pin<Box<dyn
    Future<Output = T> + Send + 'static>>`，std Future），只在后台任务 await；
  - 推口 / 回执口 = 命名 trait（`WorkspaceEvents` / `AssetEvents` /
    `AgentEvents` / `FileEvents` / `DialogReplySink` / `NoticeReplySink` /
    `SessionLifecyclePort` …），`Arc<dyn Fn>`、`oneshot`、`VmHandle` 不再
    出现在数据里；
  - 数据 = serde owned struct；kameo 类型从契约签名消失（适配器退到子系统
    内部）。
- Effect 分层：每个域一个 `Effect` 枚举住 `core::contract::<域>`（业务意图类
  + dialog/notice overlay 生命周期类各自保留，不合并 god enum）。
- 三方类型收窄：`agent-subsystem::session::{SessionFactory, SessionIo}` 的
  签名含 `pi_shell_rs::rpc::QuitOutcome` 等三方类型，先把结果/活性词汇收窄为
  core 词汇（宿主适配器映射），再迁入 `core::contract::agent`。
- 新增 `crates/core-ui`（依赖 `core` + `gpui-kit`）：落 `PanelFactory` /
  `PanelDecl` / `PanelBuildCtx` / `BuiltPanel` 类型定义；**本 change 不切换
  注册**（`TabRegistry::builtin()` 静态表与 `App*Host` 原样运行，切换留
  阶段 C）。
- **第三方 facade 折叠**（T1 spike 通过后的实施细化，§1.2）：`core` 折叠并
  `pub use` re-export `tokio`/`kameo`/`log`/`serde`/`serde_json`，`core-ui`
  折叠并 re-export `gpui-kit`（与 `app_core`）；宿主与各子系统 crate 只依赖
  `core`（带 view 的加 `core-ui`），迁移时把第三方 `use` 走 re-export 并从
  `Cargo.toml` 去掉直接依赖。契约签名仍不出现 kameo/oneshot/tokio 类型。
- 三个基建 crate `shared-vocab` / `op-schema` / `service-config` 退役，宿主
  与各子系统改依赖 `core`（view 侧加 `core-ui`）。
- 行为保持：不改 wake 节拍、版本门快照、on_crash 只上报不拉起、overlay、
  `TabsVM` 账本、九族槽位/pinned、宿主动词（`collapse_*` 仍是 WorkspaceVM
  命令）。

## Capabilities

### New Capabilities

（无：本 change 是结构重构，不引入新的系统行为。）

### Modified Capabilities

- `crate-naming`: 基础设施 crate 清单变化——`op-schema` / `service-config` /
  `shared-vocab` 合并进 `core`（不再作为独立 crate 存在）；`crates/core` 与
  `crates/core-ui` 作为不带 `-subsystem` 后缀的基础设施 crate 加入；域 crate
  的命名与「crate 名 = capability id」规则不变。

## Impact

- 新增：`crates/core`、`crates/core-ui`。
- 退役：`crates/shared-vocab`、`crates/op-schema`、`crates/service-config`。
- 修改：十个子系统 crate 的 `src/contract.rs`（数据迁 core、签名 trait 化、
  闭包/oneshot 通道替换、适配器内部化）、`src/vm/mod.rs`（`Domains` /
  各 `*Domain` 句柄改为实现/转发 core 端口 trait 的薄壳）、`src/view/center`
  与 `src/vm/tabs.rs`（`PanelKind`/`PanelKey`/`Slot`/`OpenObject` 类型来源
  改 `core::vocab`）、`src/vm/settings.rs`（类型迁 core）、
  `src/vm/answer.rs`（`HostAnswerPort` 实现 core 的 `AnswerDeliveryPort`）、
  `Cargo.toml`（根与各 crate 依赖改指 `core`；`core` 依赖
  `serde/serde_json/tokio`（仅 `Handle`）不可引 gpui-kit/kameo/logging）。
- 测试：现有行为测试全绿；契约相关测试随数据迁入 core（core 内 `cargo test`）。
- 依赖门禁（新增验收）：`core/src/contract/**` 签名不出现 kameo/oneshot/tokio
  类型；`core` 折叠 facade 依赖且不引 gpui-kit/logging/pi-shell-rs；除
  core/core-ui 外任何 crate 不直接依赖 gpui-kit/kameo/tokio/log/serde/serde_json。
