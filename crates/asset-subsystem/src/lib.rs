//! `asset-subsystem` — 右槽资产数据的总线服务 + 面板（change asset-subsystem design D1）。
//!
//! **形态对齐 `agent-subsystem`**：同一 crate 内既装总线服务
//! （[`service`] 的资产域 actor）也装 GUI 面板
//! （[`view`] 的 `impl BasePanel for AssetOverview`），因此本 crate 依赖
//! `gpui-kit` —— 这是本项目既定先例（`agent-subsystem` 为 `AgentTerminal`
//! 渲染层同样预置了 `gpui-kit`）。
//!
//! 职责链（同构 `workspace-subsystem`）：
//!
//! ```text
//! GUI ── asset.register (ask, DTO) ──▶ AssetService
//! AssetService ── spawn_task ──▶ 后台枚举   ← 单 worker, 不得内联 (design D4)
//! AssetService ── asset.tree_changed (tell) ──▶ GUI 镜像
//! AssetOverview ◀── 读镜像 ── vm/mod.rs (Domains)
//! ```
//!
//! 模块划分（change asset-kameo-actor-pilot 定型模板：**一个域 = 三块**）：
//! - [`contract`] — 线合同（共享词汇, 不属于任何一块）：`AssetContract`、
//!   注册 DTO、`TreeSnapshot`/`TreeChanged`、typed 消息与 `VmHandle` 推口
//! - [`service`] — 与 service 相关：`AssetService` actor（注册集、三态
//!   视图、代数、supersede）、生命周期适配壳/工厂、`enumerate`（扫盘）、
//!   `filter`（规则）与各测试组
//! - [`vm`] — 与 vm 相关：`AssetVM` 域 actor（单写者、快照发布、效果消息）
//!   与 `AssetDomain` handle（GUI 唯一入口）
//! - [`view`] — 与 view 相关：`AssetOverview` 右槽面板与 `AssetHost` 窄缝
//!
//! 依赖方向：`src/`（二进制）→ 本 crate；`Project`/`Module` 留在
//! `src/project_model/`，经注册 DTO 转换后交给服务（design D3）——
//! 本 crate **不认识** `Project`，也不认识 GUI 实体（面板经
//! [`view::AssetHost`] 窄缝回访宿主）。
//!
//! ## 执行归属跟着状态走（design D5 —— 本 crate 的核心判据）
//!
//! 节点上的动作由**声明它的服务**决定谁来执行，判据是"状态在哪"：
//!
//! | 状态位置 | 归属 | 例子 | 结果 |
//! |---|---|---|---|
//! | **能力在视图**（剪贴板、OS 集成、开应用内 tab） | [`ExecutedBy::View`] | 复制路径、在 Finder 显示、solution 行「配置…」 | 视图本地执行，**不发 invoke** |
//! | **状态在服务**（配置、落盘） | [`ExecutedBy::Service`] | 拉取、推送、删除 worktree | 视图发 invoke，服务执行并回执 |
//!
//! [`ExecutedBy`] **必须显式标注、无缺省值** —— 缺省会让"忘标"静默降级：
//! 资产动作忘标会把剪贴板动作送进总线（服务在后台线程够不着 GPUI）；
//! solution 动作忘标会让开 tab 的「配置…」带上 invoke（change
//! solution-config-panel D3：服务无事可执行，发了就是空转消息）。
//!
//! 判据的落点：[`contract::view_row_actions`]（服务声明的两条 View 动作）、
//! [`view`]（菜单从 `node.actions` 派生、效果在面板内落地 —— 全程 0 条
//! 服务消息）。

/// 判据中的执行归属枚举 —— 重新导出便于文档链接。
pub use app_core::vocab::ExecutedBy;

/// 共享词汇（三方唯一交集）：DTO、版本化载荷、typed 消息与回执、握手推口。
pub mod assembly;
pub mod contract;
/// **service 块**：资产域服务 actor（状态机 + 工厂/生命周期适配壳）与其
/// 专属的枚举/过滤引擎、测试组。
pub mod service;
/// **vm 块**（change asset-kameo-actor-pilot 模板）：域 view-model actor —
/// 版本化快照发布 / 命令出口 / 效果消息 / 薄观测计数；`AssetDomain` 是
/// GUI 侧唯一入口。依赖方向 vm → service + contract（service 不认识 vm）。
pub mod vm;
/// **view 块**：`AssetOverview` 右槽面板（原 `panel/`；只读快照 + 命令
/// 出口经宿主窄缝 `AssetHost` 回访, 零服务触碰）。
pub mod view;
// T1 插件/内置统一注册入口：把本 crate 的 `assembly::subsystems()` 声明进宿主共享 `Skeleton`。
app_core::export_plugin!(asset_register, "asset");
