//! GUI 侧服务接入（change `retire-router-vml` 阶段 4：直起装配）。
//!
//! **view-model 角色 = 六服务的唯一直起方与句柄持有方**（spec
//! `view-model` ADDED *Service access is exclusive to the view-model
//! role*）：
//! - 启动接线 [`Domains::bootstrap`]：`ActorRuntime` + 六服务
//!   `spawn_service` 直起（登记 available / on_crash 落 error，只上报
//!   不拉起）→ 域 VM 句柄直注 → agent PushPort 双直订；
//! - 50ms 拍（`poll_sessions`）只剩 typed 效果取件 + sessions 版本门
//!   —— 无 listener、无 drain、无订阅时序补给；
//! - 用户触发的操作一律经域 VM 命令/typed ask（嵌入式回执）。
//!
//! 不含服务状态页 UX（6.2 验收边界：留给后续 GUI spec change）。

// 域模型区落位 (change vm-view-restructure D1)：原 `src/` 根散居的装配件
// 归位本区；装配 struct = `Domains`（批次③改名，原 `ServiceLayer`
// 总线遗孤出清）。
pub mod handles; // 构造期域句柄 (spec R2 注入口)
pub mod tabs; // 签账本域 (change retire-router-vml 3.4 归位)
pub mod registry; // 服务登记件 (change retire-router-vml 3.1, design D4)
pub mod runtime; // 直起运行时 (change retire-router-vml 3.1, design D3)
// `Workspace` 类型再导出缝 (merge-workspace-domain 2.1): 模型区类型路径兼容
pub mod workspace;
// VM 生命周期 spec 无头钉 (retire-router-vml 3.4)
#[cfg(test)]
mod vm_lifecycle_tests;
// actor 隔离 + 版本门钉 (原 `domain_shells.rs` 退役陈列, change
// vm-view-restructure 4.1 并入本区测试面)
#[cfg(test)]
mod isolation_tests;

use agent_subsystem::contract::{
    AttachOk, SessionId, SessionView,
};
// change solution-service task 2.2: Solution/Project 域服务接入（design D1）。
use workspace_subsystem::contract::TreeSnapshot;
// test-only: repo_badge 门面已随 3.3 join 迁 VM 退役 (渲染断言走
// `repo-badge-{key}-{state}` 锚点) —— `RepoState` 导入随之退役。
// change asset-kameo-actor-pilot (task 2.4): asset 面板镜像读 VM actor
// 快照口。
use asset_subsystem::contract::AssetRegistration;
#[cfg(test)]
use asset_subsystem::contract::TreeSnapshot as AstTreeSnapshot;
// change lua-language-subsystem-bus task 2.1–2.4（clean-batch 改 actor 通路）。
// test-only: lua_hits / lua_view 读口 (task 5.3 起生产走 DomainHandles)。
#[cfg(test)]
use lua_language_subsystem::SymbolHit;
#[cfg(test)]
use lua_language_subsystem::contract::IndexSnapshot;
// change cpp-language-subsystem task 4.1（clean-batch 改 actor 通路）。
use cpp_language_subsystem::SymbolHit as CppSymbolHit;
use cpp_language_subsystem::contract::IndexSnapshot as CppIndexSnapshot;
// test-only: missive_view / missive_debug_result 读口 (clean-batch 后读
// MissiveDomain 快照口, 返回 owned)。
#[cfg(test)]
use missive_subsystem::contract::{MissiveSnapshot, OpResult as MissiveOpResult};
use asset_subsystem::vm::AssetDomain;
use cpp_language_subsystem::vm::CppDomain;
use lua_language_subsystem::vm::LuaDomain;
use missive_subsystem::vm::MissiveDomain;
use agent_subsystem::vm::SessionsDomain;
use agent_subsystem::pairing::SinkRef;
use workspace_subsystem::vm::{WorkspaceDomain, WorkspaceSnapshot};
use crate::vm::theme_pref::ThemePrefVM;
use agent_subsystem::contract::Watch;
use workspace_subsystem::contract::ClosePort;
// change retire-router-vml 3.2 (design D3/D4): 直起运行时 + 登记件。
use crate::vm::runtime::ActorRuntime;
use crate::vm::registry::{ServiceRegistry, on_crash_hook};
// 消费方全在 debug 门内 (状态拍 / metrics 域整体) —— release 无用点。
#[cfg(debug_assertions)]
use crate::vm::registry::RegistryState;
#[cfg(debug_assertions)]
use metrics::MetricsVM;
use gpui::gpui_kit::App;
#[cfg(not(test))]
use gpui::gpui_kit::{AppContext, Entity};
// 旧 API 面保留: `crate::vm::CtrlOp` 路径不变 (app.rs 等现读点)
// —— change retire-router-vml 3.2: re-export 改直取。
pub use agent_subsystem::contract::CtrlOp;

/// 生产会话工厂: `RpcSession` 后端 (embed change task 2.4, design D2 ——
/// 服务侧持有 RpcSession 生死, attach 三件来源)。原 PiAgentShell/EmbeddedApp
/// ansi 包装随 group4 删除。
/// 测试构建不编译本函数 — 测试工厂由 task 3.3 接入 (cfg 选择见 bootstrap)。
///
/// change add-agent-ask-tool design D4/D5/D6：每会话注入 `ask_user`（入参
/// 即身份与执行器依赖）并在 spawn 后**纯读**登记注入通道到 outbox
/// （Attach 是挂载期一次性，活配对拒二次 —— 查询拿不到句柄）；
/// 桥装配失败 = 建会话失败 (spec: every session has ask_user, 不降级)。
///
/// change add-global-settings design D3/D4：**每次 spawn 读共享句柄**
/// （晚绑定 —— 面板保存后的下一个会话即用新值, 无需重启）并按
/// `settings::resolve_agent_bin` 解析二进制：
/// 1. 配置路径非空 → 必须指名已存在文件，否则 `Err` 点名该路径 ——
///    **不回退** `PI_BIN`/PATH（spec: Invalid configured path fails session
///    creation visibly）。与 clangd「目录存在才用、否则 PATH」的回落先例
///    刻意不同：clangd 配的是*目录*且语义就是「有则用之」，这里配的是
///    用户手输的*文件*路径，其全部意义就是被 honored —— 静默换一个 pi
///    比失败更难查。
/// 2. 配置为空 → 非空 `PI_BIN` → 用它；
/// 3. 否则 `pi_shell_rs::rpc::resolve_binary()`（今日行为逐字节）。
#[cfg(not(test))]
fn spawn_pi_session(
    missive: app_core::kameo::actor::ActorRef<missive_subsystem::service::MissiveService>,
    runtime: app_core::tokio::runtime::Handle,
    outbox: agent_subsystem::inject::AnswerOutbox,
    settings: settings::SettingsHandle,
    name: String,
    opts: agent_subsystem::session::LaunchOpts,
) -> Result<Box<dyn agent_subsystem::session::SessionIo>, String> {
    let root = opts.root;
    let recipe = opts.recipe;
    let project = opts.location.project;
    // 每 spawn 重读共享句柄 (D4 晚绑定) → 解析 (D3 优先序 + 硬失败)。
    let bin = {
        let s = settings.read().expect("settings handle poisoned");
        settings::resolve_agent_bin(
            &s.pi_agent_path,
            std::env::var("PI_BIN").ok().as_deref(),
        )?
    };
    let composite = ask_tool::composite_id(&root, &name);
    let ctx = ask_tool::AskContext {
        root: root.clone(),
        name,
        missive,
        ask_timeout: missive_subsystem::vm::VM_ASK_TIMEOUT,
        runtime,
        project,
    };
    // change `add-agent-templates` task 3.3: 注入工具清单按模板开关过滤；
    // change add-common-missive 4.2 加 common_missive 候选。
    let candidates = vec![
        ask_tool::ask_user_spec(),
        ask_tool::handoff_spec(),
        ask_tool::common_spec(),
    ];
    let tools = agent_subsystem::rpc_io::filter_injected_tools(&recipe, candidates);
    let injection = pi_shell_rs::rpc::ToolInjection {
        tools,
        executor: ask_tool::session_tool_executor(ctx),
    };
    // 解析结果直接进显式二进制入口；模板配方随 LaunchOpts 下行
    // (change add-agent-templates D5)。
    let io = agent_subsystem::rpc_io::RpcSessionIo::spawn_with_bridge_and_bin(
        &bin,
        &root,
        recipe,
        injection,
    )?;
    // 纯读三件套拿 commander（SessionIo trait 方法；不动配对表）。
    use agent_subsystem::session::SessionIo as _;
    if let Some(att) = io.attach_handles() {
        // core `SessionAttach` 的不透明句柄 → 宿主已知三方类型（收窄映射）。
        if let Ok(cmd) = att
            .commander
            .downcast::<pi_shell_rs::rpc::client::CommandSender>()
        {
            outbox.register(
                composite,
                Arc::new(agent_subsystem::inject::CommanderSink::new((*cmd).clone())),
            );
        }
    }
    Ok(Box::new(io))
}

use std::sync::{Arc, RwLock};
use std::path::PathBuf;

// metrics 域 (原 bus_health 换名, change retire-router-vml D6): 采样源 =
// 登记件快照, 其类型 (RegistryState) 住主 crate, 跨 crate 无路可走 —— 故域住本 crate。
#[cfg(debug_assertions)] // 域整体 debug: 采样快照只喂 debug section (threads-pipeline 等)
pub mod metrics;
// ask_user 提问回路宿主侧 (change add-agent-ask-tool): 会话身份复合 (D8)
// + 工具规格/执行器 (D2/D5) —— 回答路由与工厂共用本词汇。
pub mod ask_tool;
// 回答回路宿主侧 (change add-agent-ask-tool): 送达编排 (D6 修订: 工厂期
// outbox) + [反馈] 载荷 —— 记录三连与红条随 task 3.3。
pub mod answer;
// 主题偏好纯状态半边 (change vm-view-restructure D7; IO/apply 半边在
// `crate::host::theme_preference`)
pub mod theme_pref;
// 应用全局设置纯状态半边 + 每 spawn 二进制解析 (change add-global-settings
// D6; 文件 IO 半边在 `crate::host::settings_file`, 单写者纪律见其模块 doc)
pub mod settings;

/// 生产会话工厂 (直起面): `RpcSession` 后端 —— cfg 选择留在调用方
/// (change retire-router-vml 3.2: `SessionFactory` 直取签名)。
/// 捕获 missive 句柄、运行时、回答 outbox 与**全局设置共享句柄**
/// (add-agent-ask-tool D3/D5/D6 + add-global-settings D4 晚绑定：
/// 装配顺序见 bootstrap —— missive 先于 agent 起, 设置句柄先于工厂建)。
#[cfg(not(test))]
fn agent_session_factory(
    missive: app_core::kameo::actor::ActorRef<missive_subsystem::service::MissiveService>,
    runtime: app_core::tokio::runtime::Handle,
    outbox: agent_subsystem::inject::AnswerOutbox,
    settings: settings::SettingsHandle,
) -> agent_subsystem::session::SessionFactory {
    std::sync::Arc::new(move |name, opts| {
        spawn_pi_session(
            missive.clone(),
            runtime.clone(),
            outbox.clone(),
            settings.clone(),
            name,
            opts,
        )
    })
}

#[cfg(test)]
pub(crate) mod test_sessions;

/// 测试会话工厂: 可检视测试会话 (登记表按 root 隔离; task 3.2/3.3)。
/// 签名与生产同形 (入参占位 —— 测试工厂不建执行器/不装配桥/不登记)。
///
/// change add-global-settings：同款**硬失败闸**（非空配置必须指名已存在
/// 文件, 否则 `Err` 点名 —— spec 的失败面在测试构建同样成立）；有效配置
/// 则用它 spawn（与 `.rpc_bin` 同机制, 无桥 —— 测试工厂本就不装桥）。
/// 配置为空时**不**走 `PI_BIN`/平台解析（测试必须确定性, 不随环境漂移）。
#[cfg(test)]
fn agent_session_factory(
    _missive: app_core::kameo::actor::ActorRef<missive_subsystem::service::MissiveService>,
    _runtime: app_core::tokio::runtime::Handle,
    outbox: agent_subsystem::inject::AnswerOutbox,
    settings: settings::SettingsHandle,
) -> agent_subsystem::session::SessionFactory {
    // change add-handoff-to-implement 7.1: 测试会话同样登记注入通道
    // (生产 = CommanderSink 同位) —— 转发送达面在测试构建成立。
    test_sessions::factory_with_outbox(settings, Some(outbox))
}

/// GUI 参与者的服务层 —— **view-model 角色的装配与观测面**
/// （change `retire-router-vml` 3.2：本结构自持直起运行时/登记件/域句柄/
/// watch 台账；状态读面 = 域快照与 `registry` 快照）。
pub struct Domains {
    /// 直起运行时 (change retire-router-vml D3): 六服务 actor 的宿主 ——
    /// 本结构持有即进程生命周期持有 (Drop → `shutdown_background` 关窗
    /// 语义, 真机百万级残留钉随迁 `vm::runtime`)。**读点 = Drop**:
    /// 直起句柄在 bootstrap 内 clone 出去, 字段只负持有。
    #[allow(dead_code)] // 持有即语义: Drop 关窗 (retire-router-vml D3)
    pub runtime: ActorRuntime,
    /// 服务登记件 (D4): 直起 available/error 两态 + crash 回调写入;
    /// debug 状态拍采样源 (D6)。读方 = threads-pipeline (debug 模块) 与
    /// 测试 —— release 无读点, 同 `78afc73` 门控口径。
    #[cfg(debug_assertions)]
    pub registry: Arc<ServiceRegistry>,
    /// 六域 watch 握手一次性守卫 (D25 分区; change retire-router-vml
    /// D5: 双直订在 bootstrap, 属装配事实)。
    /// 字段读点 = 测试面 (生产读点未接, 见 struct 注记)。
    #[allow(dead_code)] // 装配台账: 持有即语义 (retire-router-vml 3.2)
    pub watch: WatchLedger,
    /// 测试缝: asset 服务 actor 强引用 (原 `manager.unload(asset_id)`
    /// 故障注入的直起等价 —— kill 后 VM 持旧句柄 ⇒ ask 即时失败)。
    #[cfg(test)]
    asset_ref: Option<app_core::kameo::actor::ActorRef<asset_subsystem::service::AssetService>>,
    /// 测试缝: missive 服务 actor 强引用 (change add-handoff-to-implement
    /// 7.1: 端到端要走**真工具执行器**造书信 —— `AskContext` 需要服务句柄,
    /// 与 `asset_ref` 同款直起等价; pub = bin 侧集成测试读)。
    #[cfg(test)]
    pub missive_ref: Option<app_core::kameo::actor::ActorRef<missive_subsystem::service::MissiveService>>,
    /// (change asset-kameo-actor-pilot: asset 受理计数移
    /// `asset_subsystem::vm::AssetCounters` —— 见 `asset_register_sends()` 等
    /// 方法; 旧 cfg(test) 字段随实体壳退役。)
    // change workspace-kameo-migration: 门判据改读
    // `workspace.counters().op_sends`（domain 命令口同步计数, asset 同款）。
    /// 测试注入覆盖已单源化搬入 `WorkspaceVM::tree_view_override`
    /// (change merge-workspace-domain 3.3: join 住 VM, 抗踩保护同处)。
    /// **六服务域值载体（仅测试构建）** —— design D29。
    ///
    /// 生产侧状态住在 `TerminalApp` 的六个 `Entity<XxxVM>` 里（一域一实体，
    /// 无关域翻转不唤醒）；本 crate 的测试构建没有窗口、也拿不到 `cx`，
    /// 于是同一批纯 VM 直接挂在这（**不经 `Deref`** —— 字段在本结构上，
    /// `layer.lua` 等现读点零改动）。两处都是同一套纯状态机，生产多一层
    /// notify 而已。
    ///
    /// **两态同名**（design D29）：生产 = `Entity<XxxVM>`（实体壳，翻转才
    /// `notify` 本域订阅者）；测试 = 同一套纯 VM 值（无窗口、无 `cx`）。
    /// 访问一律经 `*_of` / `with_*_mut` 助手 —— 签名两态相同，调用方写法
    /// 统一为 `foo(Some(cx))`（生产）/ `foo(None)`（测试）。
    /// sessions 域 handle（change agent-sessions-kameo-migration D1, asset/
    /// workspace 同款）：状态住 `SessionsVM` actor；本字段是 GUI 侧唯一
    /// 入口（快照读 / 命令出口 / 效果取件 / 观测计数）—— actor 句柄无
    /// gpui，两态合一。
    pub sessions: SessionsDomain,
    /// asset 域 handle（change asset-kameo-actor-pilot 试点）：状态住在
    /// worker 线程的 VM actor, 本字段是唯一出入口 —— 两态同型, 实体壳
    /// 对该域退役。
    pub asset: asset_subsystem::vm::AssetDomain,
    /// dialog 域 handle（change add-dialog-module task 4.1, design D9；
    /// crate 名/形态随 align-dialog-crate 归位纯内存域）：弹框排队/超时
    /// 裁决住 `DialogVM` actor，本字段是 GUI 唯一入口（效果取件 + 答复
    /// 回投）—— kameo 句柄无 gpui，两态同型。
    pub dialog: dialog_subsystem::DialogDomain,
    /// 提示条域 handle（change add-notice-module task 5.1, design D6）：
    /// 双通道队列/上屏起算的超时裁决住 `NoticeVM` actor，本字段是 GUI 唯一
    /// 入口（效果取件 + 点击回投）—— kameo 句柄无 gpui，两态同型。
    pub notice: notice_subsystem::NoticeDomain,
    /// detail-content 域 handle（change detail-content-file-subsystem D9）：
    /// 文件内容数据主权住 `DetailContentVM` actor，本字段是 GUI 唯一入口
    /// （版本化快照读 / open·reload·close 命令出口）—— kameo 句柄无 gpui，
    /// 两态同型。
    pub detail: detail_content_subsystem::DetailDomain,
    /// 排队开签口（VM actor 线程入队；app 的 detail_wake 泵出队调
    /// `open_tab` —— 开签唯一实现不旁路，D11）。
    pub detail_opener: Arc<detail_content_subsystem::QueueOpener>,
    /// lua 域 handle（change clean-batch-actor-migration，asset 同款）：
    /// 状态住 worker 线程的 VM actor, 本字段是唯一出入口 —— 两态同型。
    pub lua: LuaDomain,
    /// cpp 域 handle（change clean-batch-actor-migration，asset 同款）。
    pub cpp: CppDomain,
    /// missive 域 handle（change clean-batch-actor-migration，asset 同款）：
    /// 状态住 worker 线程的 VM actor, 本字段是唯一出入口 —— 两态同型,
    /// 实体壳对该域退役。
    pub missive: MissiveDomain,
    /// 主题偏好域（task 2.10, D16 修正）：mode + 已应用位 + 存失败回灌。
    #[cfg(not(test))]
    pub theme_pref: Entity<ThemePrefVM>,
    #[cfg(test)]
    pub theme_pref: ThemePrefVM,
    /// 全局设置共享句柄（change add-global-settings design D4 晚绑定）：
    /// 会话工厂每 spawn 读、设置面板保存写 —— 启动回灌在
    /// `TerminalApp::new_inner`（shell 读盘 → 句柄, D25 只回灌不发起）。
    pub settings: settings::SettingsHandle,
    /// workspace 域 handle（change workspace-kameo-migration D8, asset 同款）：
    /// 状态住 `WorkspaceVM` actor；本字段是 GUI 侧唯一入口（快照读 / 命令
    /// 出口 / 效果取件 / 观测计数）—— actor 句柄无 gpui，两态合一。
    pub workspace: WorkspaceDomain,
    /// metrics 域（debug/console 采样快照 + 脏门，design D14/D6）。
    #[cfg(all(not(test), debug_assertions))]
    pub metrics: Entity<MetricsVM>,
    #[cfg(test)]
    pub metrics: MetricsVM,
    /// sessions 域版本唤醒门（change agent-sessions-kameo-migration D1：
    /// 投影/回执不再经泵入站 —— poll_sessions 比对本字段，翻转即旧
    /// sessions 桶落地的 `changed` 等价物）。
    pub last_sessions_version: u64,
}

/// 六域 watch 握手的一次性守卫（design D25 分区；change `retire-router-vml`
/// D5：双直订在 bootstrap，属装配事实）。
#[derive(Default)]
// 装配事实台账: 生产读点未接 (agent_ready 的"补推主题"消费方随面待接),
// 测试面读取 —— 字段持有即语义, 死读告警豁免 (retire-router-vml 3.2)。
#[allow(dead_code)]
pub struct WatchLedger {
    pub agent_watch_sent: bool,
    /// agent 就绪的一次性位（app 据它补推主题）。
    pub agent_ready: bool,
    /// agent 推口已注册的 actor 身份（同 id 幂等 —— 一次性守卫的
    /// actor 级等价物）。
    pub agent_actor: Option<app_core::kameo::actor::ActorId>,
}

/// B2 清场端口的 **typed** 实现（agent-sessions-kameo-migration D6；
/// change `retire-router-vml` D5 归位）：清场经 `SessionsDomain::
/// close_silent` 命令 → VM ask `AgentService`（依赖方向不变：
/// workspace crate 不摸 agent/transport）。
struct SessionsClosePort {
    sessions: SessionsDomain,
}

impl ClosePort for SessionsClosePort {
    fn close_session(&self, id: app_core::vocab::SessionId) {
        // fire-and-forget 等价: silent = 失败只留痕 (旧直发无回执面)
        let _ = self.sessions.close_silent(id);
    }
}

/// 瞬态提示条直投（change `migrate-notice-to-notice-subsystem` design D5）：
/// `[notice]` 日志镜像 + notice 域 `Show` 直投（级别决定通道与时限：
/// info/warning 5s、error 10s，上屏起算）。
///
/// **空口直投，不接 `NoticeClient`**（D5）：`Show.reply` 铸空闭包 —— 反馈
/// v1 不消费，与现状同形；`NoticeVM` 不可达 → 日志留痕即弃，不阻塞（spec:
/// 通知域不可达时发起动作静默失败并留日志）。
pub(crate) fn tell_notice(
    notice: &notice_subsystem::NoticeDomain,
    level: notice_subsystem::NoticeLevel,
    text: String,
) {
    app_core::log::info!("[notice] {text}");
    let show = notice_subsystem::Show {
        id: notice_subsystem::NoticeId::next(),
        spec: notice_subsystem::NoticeSpec::new(level, text),
        reply: Arc::new(notice_subsystem::FnNoticeSink(|_| {})),
    };
    if notice.vm().tell(show).try_send().is_err() {
        app_core::log::warn!("notice: 提示条投递失败 (NoticeVM 不可达), 丢弃");
    }
}

impl Domains {
    // ---- delete-worktree 门比较键（change merge-workspace-domain 3.2, 方案 1）----
    //
    // 跨源路径必须 canonicalize 才能正确比较（macOS `/var` vs
    // `/private/var` 同目录不同串），而 canon 读 symlink = **IO** ——
    // 只能住 shell：VM 禁 IO（D27 + spec *View-models perform no IO and
    // external facts enter as parameters*）。D26 口径：**事件边界先规范
    // 后入参** —— 本模块在信封落地时把比较键算好、作参数写回 VM，门在
    // VM 内只剩纯比较。
    //
    // raw 字段（`tree_view` / `sessions_view`）**不动**：它们供渲染与行 id
    // （`project-name-{root}`），改 canon 会让锚点失配、破断言零改写。

    /// 树快照 → 门比较键：`(project 名, [canon worktree 路径], canon root)`。
    pub(crate) fn gate_projects_of(snap: &TreeSnapshot) -> Vec<(String, Vec<PathBuf>, PathBuf)> {
        let canon = crate::host::canonicalize_or_self;
        snap.hierarchy
            .iter()
            .flat_map(|s| s.projects.iter())
            .map(|p| {
                (
                    p.desc.name.clone(),
                    p.worktrees.iter().map(|w| canon(&w.path)).collect(),
                    canon(&p.desc.root),
                )
            })
            .collect()
    }

    /// 会话投影 → 门比较键：`(会话名, canon project_root)`。
    pub(crate) fn gate_sessions_of(view: &SessionView) -> Vec<(String, PathBuf)> {
        let canon = crate::host::canonicalize_or_self;
        view.sessions
            .iter()
            .map(|s| (s.name.clone(), canon(s.working_dir())))
            .collect()
    }

    /// 从 VM 的 raw 快照重建门比较键并回写（canon 在此 = shell 侧 IO）。
    ///
    /// 树读 `override.or(tree_view)` —— 与 [`WorkspaceVM::ws_view`] 同源
    // change workspace-kameo-migration (D5 细化): `refresh_gate_keys` 落
    // 字段的事件边界刷新退役 —— 门的唯一消费点是 delete-worktree invoke,
    // 比较键在 invoke 边界（shell, canon 是 IO）从快照现算作参数（D26:
    // 事件边界先规范后入参,语义不变）。下方两个纯函数留作该边界的键源。

    //
    // 生产 = 实体壳（`Entity::read` / `Entity::update`，翻转才 `notify`
    // 本域订阅者）；测试 = 本结构上的同名纯值字段（无窗口、无 `cx`）。
    // 调用方一律 `foo(Some(cx))` / `foo(None)`，不必知道态别 —— 这是
    // "prod 代码在测试构建里也要能编译" 的唯一无 `cfg` 解。

    // change merge-workspace-domain 3.1: 原 `solution_of` / `with_solution_mut`
    // 退役 —— SolutionVM 并入 WorkspaceVM, 读写一律经 `workspace_of` /
    // `with_workspace_mut`（同一实体, 同一 notify 面）。

    // ---- asset 域（actor 化, change asset-kameo-actor-pilot）----
    // 旧 `asset_of`/`with_asset_mut`（实体壳借用面）随迁移退役: 读 =
    // `asset.snapshot()/asset.view()`（无锁快照）, 写 = 命令口
    // `submit_asset_*`（try_send fail-fast）。

    /// 受理计数（旧 cfg(test) 字段的后继; task 5.1 观测口同源）。
    /// **仅测试构建**：生产读面走 `asset.counters()`（metrics 采样），
    /// 这三个方法只被断言调用 —— cfg 门如实标注, 消 dead_code 警告。
    #[cfg(test)]
    pub fn asset_register_sends(&self) -> usize {
        self.asset.counters().register_sends
    }
    #[cfg(test)]
    pub fn asset_refresh_sends(&self) -> usize {
        self.asset.counters().refresh_sends
    }
    #[cfg(test)]
    pub fn asset_action_sends(&self) -> usize {
        self.asset.counters().action_sends
    }

    /// `theme_pref` 域读口（共享借用）。
    pub fn theme_pref_of<'a>(&'a self, cx: Option<&'a App>) -> &'a ThemePrefVM {
        #[cfg(not(test))]
        {
            self.theme_pref.read(cx.expect("生产侧读 theme_pref 域必须带 cx"))
        }
        #[cfg(test)]
        {
            let _ = cx;
            &self.theme_pref
        }
    }

    /// `theme_pref` 域写口（独占借用）。
    pub fn with_theme_pref_mut<R>(
        &mut self,
        cx: Option<&mut App>,
        f: impl FnOnce(&mut ThemePrefVM) -> R,
    ) -> R {
        #[cfg(not(test))]
        {
            // R4: 翻转才 notify 本域订阅者。
            self.theme_pref
                .update(cx.expect("生产侧写 theme_pref 域必须带 cx"), |vm, cx| {
                    let out = f(vm);
                    cx.notify();
                    out
                })
        }
        #[cfg(test)]
        {
            let _ = cx;
            f(&mut self.theme_pref)
        }
    }

    /// `workspace` 域读口：版本化快照（无锁；spawn 即发布首版，恒有值）。
    /// 读点机械换载体 —— 快照字段与旧 `WorkspaceVM` 逐字保形。
    pub fn workspace_of(&self, _cx: Option<&App>) -> Arc<WorkspaceSnapshot> {
        self.workspace.snapshot()
    }

    /// `metrics` 域读口（共享借用）。
    /// 消费方 = threads-pipeline render (debug-only 模块) 与测试分支 ——
    /// release 无调用点, 故 `cfg(debug_assertions)` 而非 `cfg(test)`。
    #[cfg(debug_assertions)]
    pub fn metrics_of<'a>(&'a self, cx: Option<&'a App>) -> &'a MetricsVM {
        #[cfg(not(test))]
        {
            self.metrics.read(cx.expect("生产侧读 metrics 域必须带 cx"))
        }
        #[cfg(test)]
        {
            let _ = cx;
            &self.metrics
        }
    }

    /// 状态拍（change `retire-router-vml` D6）：**登记件快照** →
    /// MetricsVM。
    /// 脏门在 VM 内 —— 逐项同值返回 `false`，本方法据此**不 notify**
    /// （R4 "翻转才唤醒" 在采样路径上的落点）。
    /// 消费方 = threads-pipeline（debug 模块）与测试 —— release 无调用点。
    #[cfg(debug_assertions)]
    pub fn sample_states(
        &mut self,
        cx: Option<&mut App>,
        states: &std::collections::BTreeMap<&'static str, RegistryState>,
    ) -> bool {
        #[cfg(not(test))]
        {
            let mut changed = false;
            self.metrics
                .update(cx.expect("生产侧采样须带 cx"), |vm, cx| {
                    if vm.sample_states(states) {
                        cx.notify();
                        changed = true;
                    }
                });
            changed
        }
        #[cfg(test)]
        {
            let _ = cx;
            self.metrics.sample_states(states)
        }
    }

    /// 环境拍 (threads/dropped/sessions) —— 由 threads-pipeline section
    /// **可见时**回灌 (OS 查询按 spec 受可见性门控, 不进泵); 同脏门。
    /// 消费方在 `#![cfg(debug_assertions)]` 的 debug 模块 —— release 无调用点。
    #[cfg(debug_assertions)]
    pub fn sample_env(
        &mut self,
        cx: Option<&mut App>,
        threads: Option<u32>,
        dropped_frames: u64,
        sessions: usize,
    ) -> bool {
        #[cfg(not(test))]
        {
            let mut changed = false;
            self.metrics
                .update(cx.expect("生产侧采样须带 cx"), |vm, cx| {
                    if vm.sample_env(threads, dropped_frames, sessions) {
                        cx.notify();
                        changed = true;
                    }
                });
            changed
        }
        #[cfg(test)]
        {
            let _ = cx;
            self.metrics.sample_env(threads, dropped_frames, sessions)
        }
    }

    /// actor 路计数采样（按域；change clean-batch task 5.1）：域 VM/服务
    /// 面失败计数 → MetricsVM（debug 签读数语义等价、来源
    /// 换位; 同脏门口径）。消费方 = threads-pipeline/debug 测试, release 无调用点。
    #[cfg(debug_assertions)]
    pub fn sample_actor(
        &mut self,
        cx: Option<&mut App>,
        domain: &'static str,
        send_fails: usize,
        ask_timeouts: usize,
    ) -> bool {
        #[cfg(not(test))]
        {
            let mut changed = false;
            self.metrics
                .update(cx.expect("生产侧采样须带 cx"), |vm, cx| {
                    if vm.sample_actor(domain, send_fails, ask_timeouts) {
                        cx.notify();
                        changed = true;
                    }
                });
            changed
        }
        #[cfg(test)]
        {
            let _ = cx;
            self.metrics.sample_actor(domain, send_fails, ask_timeouts)
        }
    }

    /// 启动接线（change `retire-router-vml` 3.2, design D2/D4）：六服务
    /// **直起**（`spawn_service`：成功 → 登记 `available`；崩溃 → `on_crash`
    /// 落 `error`，只上报不拉起）→ 域 VM 句柄直注 → agent PushPort 双直订
    /// （注册即推冷启动，原样）。**无扫描 / 无装载 / 无 listener / 无订阅
    /// 时序补给**（插件面与总线随本 change 退役）。
    /// `cx`：生产传 `Some(cx)`（六域在此升格为**实体壳**），测试无窗口
    /// 传 `None`（域状态直接挂本结构的纯值字段）。签名两态相同。
    pub fn bootstrap(cx: Option<&mut App>) -> Result<Self, String> {
        #[cfg(not(test))]
        let cx = cx.expect("生产 bootstrap 必须传 Some(cx)");
        #[cfg(test)]
        let _ = cx;
        let runtime = ActorRuntime::new();
        let registry = Arc::new(ServiceRegistry::new());
        let handle = runtime.handle().clone();
        // ---- 直起服务 (D2): 工厂签名换代, 装配纪律原样 ----
        // ---- change add-agent-ask-tool D3/D6: 回答回路两件 ----
        // outbox = 工厂登记的注入通道（D6 修订：Attach 是挂载期一次性，
        // 活配对拒二次，查询拿不到句柄）；未送达点名直投 dialog 通知框
        // (change retire-notice-merge-dialog 2.4: 传送带退役)。
        let answer_outbox = agent_subsystem::inject::AnswerOutbox::new();
        // change add-global-settings D4: 全局设置共享句柄 —— **先于** agent
        // 工厂建（工厂捕获 clone, 每 spawn 重读 = 晚绑定）；启动回灌由
        // shell (`TerminalApp::new_inner`) 注入（D25: 外部事实作命令参数
        // 进 VM, bootstrap 不自行读盘）。
        let settings: settings::SettingsHandle =
            Arc::new(RwLock::new(settings::AppSettings::default()));
        // change add-dialog-module task 4.1 (design D9) + change
        // align-dialog-crate D4: 纯内存域起法 —— **先于 agent**（agent 的
        // `DialogClient` 要 `ActorRef<DialogVM>`）；无 IO/不落盘 ⇒ 不登记
        // ServiceRegistry、无 on_crash 上报（detail-content 同口径），用 bin
        // 共享 handle 起（不建私有 runtime）。
        let dialog = dialog_subsystem::DialogDomain::spawn(&handle);
        // change add-notice-module task 5.1 (design D6): 提示条域起法 ——
        // dialog 同口径：共享 bin runtime handle、不登记服务注册表、无
        // on_crash 上报（纯内存域）；两域互不引用，先于/后于 dialog 均可。
        let notice = notice_subsystem::NoticeDomain::spawn(&handle);
        // change add-agent-ask-tool D3: missive **先于** agent —— 会话工厂
        // 要捕获 missive 句柄（ask_user 执行器, task 2.3 接线）；两服务在
        // 装配期互不依赖，纯移动。
        let missive_actor = missive_subsystem::service::spawn_service(
            &handle,
            on_crash_hook(registry.clone(), "missive"),
        )
        .map_err(|e| format!("直起 missives: {e}"))?;
        registry.mark_available("missive");
        // agent 会话工厂按编译目标选择 (cfg 留在调用方才看得见测试配置,
        // 原 gui_agent_factory/gui_test_agent_factory 同位保留)。
        let agent_actor = agent_subsystem::service::spawn_service_with(
            &handle,
            on_crash_hook(registry.clone(), "agent"),
            agent_session_factory(
                missive_actor.clone(),
                handle.clone(),
                answer_outbox.clone(),
                settings.clone(),
            ),
            // change add-dialog-module task 4.2: dialog 域句柄注入 ——
            // agent 内嵌 `DialogClient<DlgKey>` (首个使用方)。
            Some(dialog.vm()),
        )
        .map_err(|e| format!("直起 agent: {e}"))?;
        registry.mark_available("agent");
        let workspace_actor = workspace_subsystem::service::spawn_service(
            &handle,
            on_crash_hook(registry.clone(), "solution"),
        )
        .map_err(|e| format!("直起 solution: {e}"))?;
        registry.mark_available("solution");
        let asset_actor =
            asset_subsystem::service::spawn_service(&handle, on_crash_hook(registry.clone(), "asset"))
                .map_err(|e| format!("直起 asset: {e}"))?;
        registry.mark_available("asset");
        let lua_actor =
            lua_language_subsystem::service::spawn_service(&handle, on_crash_hook(registry.clone(), "lua"))
                .map_err(|e| format!("直起 lua: {e}"))?;
        registry.mark_available("lua");
        let cpp_actor =
            cpp_language_subsystem::service::spawn_service(&handle, on_crash_hook(registry.clone(), "cpp"))
                .map_err(|e| format!("直起 cpp: {e}"))?;
        registry.mark_available("cpp");
        // change detail-content-file-subsystem D9: 文件读路直起（七服务;
        // crash 只上报不拉起，六服务同款纪律）。
        let file_actor = file_subsystem::spawn_service(
            &handle,
            on_crash_hook(registry.clone(), "file"),
        )
        .map_err(|e| format!("直起 file: {e}"))?;
        registry.mark_available("file");
        // ---- 域 spawn 句柄直注 (原 `manager.actor_handle` 同位等价) ----
        let sessions = SessionsDomain::spawn(Some(agent_actor.clone()));
        // change `add-agent-templates` D6: 模板列表推口直订 sessions 域镜像。
        {
            let s = sessions.clone();
            if agent_actor
                .tell(agent_subsystem::contract::WatchTemplates {
                    deliver: app_core::contract::agent::FnAgentEvents::templates(move |snap| {
                        let _ = s.push_templates(snap);
                    }),
                })
                .try_send()
                .is_err()
            {
                app_core::log::warn!("agent templates: WatchTemplates 注册失败");
            }
        }
        let close_port: Arc<dyn ClosePort> = Arc::new(SessionsClosePort {
            sessions: sessions.clone(),
        });
        let workspace = WorkspaceDomain::spawn(Some(workspace_actor), Some(close_port));
        let asset = AssetDomain::spawn(Some(asset_actor.clone()));
        let lua = LuaDomain::spawn(Some(lua_actor));
        let cpp = CppDomain::spawn(Some(cpp_actor));
        // change iterate-handoff-forward-dialog D4: 转发编排收口到 MissiveVM ——
        // 注入会话服务/投影/注入通道/dialog 句柄（outbox 与工厂登记同一份）。
        let missive = MissiveDomain::spawn_with_deps(
            Some(missive_actor.clone()),
            missive_subsystem::vm::MissiveVmDeps {
                agent: Some(agent_actor.clone()),
                sessions: Some(sessions.clone()),
                outbox: Some(answer_outbox.clone()),
                dialog: Some(dialog.vm()),
                // change migrate-notice… 4.2: 转发提示条直投 notice (D7)
                notice: Some(notice.clone()),
            },
        );
        // detail-content 域（D9）: 内容数据主权住 VM；开签口 = 排队
        // （VM 线程无 window, app 的 detail_wake 泵出队）。missive 句柄
        // 同注（add-missive-chain-detail D7：链读面）。
        let detail_opener = Arc::new(detail_content_subsystem::QueueOpener::new());
        // add-agent-ask-tool D6: 宿主回答口（送达 → 记录 → 死路点名）。
        // add-handoff-to-implement D5/D6: 转发口同构（outbox 同一份 ——
        // 工厂登记的注入通道两流共用；agent 句柄直持供 IDLE 二次闸精查）。
        // change migrate-notice-to-notice-subsystem 4.1: 持 `NoticeDomain` 直投
        // (kameo `tell` 线程安全, 死会话未送达 → notice Error 级)。
        let answer_port = Arc::new(answer::HostAnswerPort::new(
            answer_outbox.clone(),
            sessions.clone(),
            missive_actor.clone(),
            notice.clone(),
            handle.clone(),
        ));
        // 测试缝: missive 服务句柄（真工具执行器造书信, add-handoff 7.1）。
        #[cfg(test)]
        let missive_ref = Some(missive_actor.clone());
        let detail = detail_content_subsystem::DetailDomain::spawn(
            Some(file_actor),
            Some(missive_actor),
            detail_opener.clone(),
            answer_port,
        );
        // ---- agent PushPort 双直订 (agent-sessions D5 原样: 注册即推,
        //     冷启动不等 Available —— kameo actor 装载即收信) ----
        let agent_watch_sent; // 块内必赋 (deferred init, 初值死读告警)
        let mut agent_watch_actor = None;
        {
            let s = sessions.clone();
            let w = workspace.clone();
            let ok_s = agent_actor
                .tell(Watch {
                    deliver: app_core::contract::agent::FnAgentEvents::sessions(move |v| {
                        s.push_projection(v);
                    }),
                })
                .try_send()
                .is_ok();
            let ok_w = agent_actor
                .tell(Watch {
                    deliver: app_core::contract::agent::FnAgentEvents::sessions(move |v| {
                        w.sessions(v);
                    }),
                })
                .try_send()
                .is_ok();
            agent_watch_sent = ok_s && ok_w;
            if agent_watch_sent {
                agent_watch_actor = Some(agent_actor.id());
            }
        }
        Ok(Domains {
            runtime,
            #[cfg(debug_assertions)]
            registry,
            watch: WatchLedger {
                agent_watch_sent,
                agent_ready: agent_watch_sent, // 注册即接上 (app 补推主题同位)
                agent_actor: agent_watch_actor,
            },
            sessions,
            asset,
            // change add-dialog-module task 4.1: dialog 域 handle (第 7 域)
            dialog,
            // change add-notice-module task 5.1: notice 域 handle (第 8 域)
            notice,
            #[cfg(test)]
            asset_ref: Some(asset_actor),
            #[cfg(test)]
            missive_ref,
            lua,
            cpp,
            missive,
            detail,
            detail_opener,
            workspace,
            #[cfg(not(test))]
            theme_pref: cx.new(|_| ThemePrefVM::default()),
            #[cfg(test)]
            theme_pref: ThemePrefVM::default(),
            settings,
            #[cfg(all(not(test), debug_assertions))]
            metrics: cx.new(|_| MetricsVM::default()),
            #[cfg(test)]
            metrics: MetricsVM::default(),
            last_sessions_version: 0,
        })
    }

    /// 一次消息循环迭代（测试驱动口）：效果直取（change retire-router-vml
    /// 3.2：无入站泵）。
    #[cfg(test)]
    pub fn pump(&mut self) -> bool {
        !self.dispatch(None).is_empty()
    }

    /// 用户动作当场失败的**居中错误卡**（change
    /// `migrate-notice-to-notice-subsystem` 5.1 收口：12 处 B1/B2 直调专用 ——
    /// `action` 恒 `None` 故删除，`form_fail` 路由已随迁
    /// [`Self::notify_notice`]）：`[notice]` 日志镜像 +
    /// `dialog.tell(Show{NoticeError})`（超时 =
    /// [`dialog_subsystem::NOTICE_TIMEOUT`]，出队不铸回执）。
    ///
    /// **业务键零入 dialog crate**（contract D10）：本口只搬运文案。
    /// `Show.reply` 铸空口（通知框用不到）；`DialogVM` 不可达 → 日志留痕
    /// 即弃，不阻塞（spec: 目标不可达时发起动作静默失败并留日志）。
    pub fn notify_dialog(&mut self, text: String) {
        // 冒烟可复制: 文案同步落日志 (debug 控制台镜像; release 落文件)。
        app_core::log::info!("[notice] {text}");
        let show = dialog_subsystem::Show {
            id: dialog_subsystem::DialogId::next(),
            spec: dialog_subsystem::DialogSpec::NoticeError {
                title: "操作失败".to_string(),
                message: text,
            },
            timeout: dialog_subsystem::NOTICE_TIMEOUT,
            reply: Arc::new(dialog_subsystem::FnReplySink(|_| {})),
        };
        if self.dialog.vm().tell(show).try_send().is_err() {
            app_core::log::warn!("dialog: 通知框投递失败 (DialogVM 不可达), 丢弃");
        }
    }

    /// 瞬态反馈转发口（change `migrate-notice-to-notice-subsystem` D2/D4）：
    /// `form_fail` 路由**原样随迁**（表单在途且动作是 `create` → 同步行内
    /// 错误，「路由按 `action_id` 不按文案」不破），再直投 notice 提示条。
    ///
    /// 级别不硬编码 —— 由**发起点**（效果泵按效果变体）给出（D4）：
    /// `Completed` → `Info`、`Retrying` → `Warning`、真故障 → `Error`。
    pub fn notify_notice(
        &mut self,
        action: Option<&str>,
        level: notice_subsystem::NoticeLevel,
        text: String,
    ) {
        let form_inflight = self.workspace.snapshot().sol_config_inflight;
        if form_inflight && action == Some(workspace_subsystem::ACTION_CREATE) {
            self.workspace.form_fail(text.clone());
        }
        tell_notice(&self.notice, level, text);
    }

    pub fn dispatch(&mut self, cx: Option<&mut App>) -> Vec<(Option<String>, String)> {
        // change `migrate-notice-to-notice-subsystem` 3.4: `VmEffect::Notice`
        // 消费点改调 [`Self::notify_notice`] (notice 提示条, 真故障 → Error)。
        let _ = cx;
        // sessions 域效果 → 本拍转发 (typed 通路回执/失败 —— 每拍必取)。
        for eff in self.sessions.take_effects() {
            let agent_subsystem::vm::VmEffect::Notice(action, text) = eff;
            self.notify_notice(
                action.as_deref(),
                notice_subsystem::NoticeLevel::Error,
                text,
            );
        }
        // 回答未送达 → answer port 已直投 (4.1 起走 notice 提示条)。
        Vec::new()
    }

    /// 起 sink + 发 attach typed 命令（change agent-sessions-kameo-migration
    /// D3：`SessionsDomain::attach` 命令 → VM ask 服务，回执配对结构自带
    /// id）。返回柄供壳入 `sinks` 表
    /// （S2 RAII 强引用同旧）；`None` = 投递即败。
    pub fn spawn_and_attach(&self, id: SessionId) -> Option<SinkRef> {
        let sink = SinkRef::spawn(id);
        if self.sessions.attach(id, sink.actor_ref()) {
            Some(sink)
        } else {
            None
        }
    }

    /// 挂载对齐 API (task 3.6, design D7) —— attach 流程从"消费队列"升级为
    /// "读状态差集": VM 持 `attached: session -> AttachOk` 真值, 壳每拍据
    /// 现场 (components/mounting) 决定建/补。以下三法即 D7 的判决读口。
    pub fn wants_submit(&self) -> Vec<SessionId> {
        self.sessions.wants_submit()
    }
    /// "该挂"集: 已收 AttachOk 的会话 (非破坏, 壳比对 components)。
    pub fn wants_mount(&self) -> Vec<(SessionId, AttachOk)> {
        self.sessions.mount_wants()
    }
    /// 组件建成销账 (壳在 from_parts 后调, spec: mounted 确认)。
    pub fn finish_mount(&self, sid: SessionId) {
        self.sessions.finish_mount(sid);
    }
    // change agent-sessions-kameo-migration D3: `note_live` 退役 ——
    // 提交/待挂两集的投影收缩折进 `VmProjection` 落地臂 (VM 单写者自持),
    // 壳侧 components/sinks retain 仍读 `sessions_view` 现场。

    // change workspace-kameo-migration (D3): 用户动作经 `WorkspaceDomain::op`
    // 命令进 VM, VM 内 ask 服务（嵌入式回执）。

    /// 当前项目树镜像（视图/交树渲染源；快照克隆 —— actor 化后无驻留
    /// 引用可借）。注入覆盖优先（抗踩语义与旧 `tree_view_override` 逐字）。
    pub fn tree_view(&self, cx: Option<&App>) -> Option<TreeSnapshot> {
        let snap = self.workspace_of(cx);
        snap.tree_view_override
            .as_ref()
            .or(snap.tree_view.as_ref())
            .cloned()
    }

    /// **资产视图镜像**（change asset-subsystem task 4.2; actor 化后继任）。
    /// 生产渲染源 = `DomainHandles::asset_view` 直读 `AssetDomain` 快照口;
    /// 本方法为**测试构建的同形读口**（旧两态签名兼容, 实参无用）。
    #[cfg(test)]
    pub fn asset_view(&self, _cx: Option<&App>) -> Option<AstTreeSnapshot> {
        self.asset.view()
    }

    /// 全量注册命令（change asset-kameo-actor-pilot task 4.3）：意图经
    /// VM actor 命令口入信箱, **GUI 不再直接 submit 服务**。返回 `false`
    /// = 投递即败（fail-fast, VM 信箱满/已停）—— 调用方不记 last_handoff,
    /// 下一拍自愈重试（旧提交失败纪律逐字）。
    pub fn submit_asset_register(&mut self, reg: AssetRegistration) -> Result<(), ()> {
        if self.asset.register(reg) {
            Ok(())
        } else {
            Err(())
        }
    }

    /// ⟳ 显式刷新命令（supersede 在途、重读 filter 源归服务; 失败点名
    /// 回显走效果消息队列, 由 watcher 应用 —— task 4.1/4.2）。
    pub fn submit_asset_refresh(&mut self) -> Result<(), ()> {
        if self.asset.refresh() {
            Ok(())
        } else {
            Err(())
        }
    }

    /// 服务侧资产动作命令（**当前无调用方** —— 两动作均
    /// `ExecutedBy::View`，视图本地执行；`action_sends` 恒 0 的不变量钉
    /// 保持点, 旧 `submit_asset_action` 继任）。
    #[allow(dead_code)]
    pub fn submit_asset_action(
        &mut self,
        node: Option<String>,
        action_id: String,
    ) -> Result<(), ()> {
        if self.asset.action(node, action_id) {
            Ok(())
        } else {
            Err(())
        }
    }

    /// lua 符号搜索命令出口（实时搜索 = 每次输入变化一发；clean-batch
    /// 后走 VM actor 命令信箱，失败静默 — spec: no error is shown）。
    /// 消费方在 `#![cfg(debug_assertions)]` 的 debug 模块 —— release 无调用点。
    #[cfg(debug_assertions)]
    pub fn submit_lua_search(&mut self, cx: Option<&mut App>, query: String) -> bool {
        let _ = cx;
        self.lua.search(query)
    }

    /// lua root 注入命令出口（clean-batch：用户操作一律经 VM actor ask
    /// 服务）——失败点名经 VM 效果消息落红条（spec: naming the operation）；
    /// 受理后索引经推送推进。消费方 debug-only —— release 无调用点。
    #[cfg(debug_assertions)]
    pub fn submit_lua_set_roots(&mut self, cx: Option<&mut App>, roots: Vec<PathBuf>) -> bool {
        let _ = cx;
        self.lua.set_roots(roots)
    }

    /// 书信视图镜像（clean-batch 后读 `MissiveDomain` 快照口；面板渲染源）。
    /// task 5.3 起**仅测试构建**: 生产读口已改走 `DomainHandles`。
    #[cfg(test)]
    pub fn missive_view(&self, cx: Option<&App>) -> Option<MissiveSnapshot> {
        let _ = cx;
        self.missive.view()
    }

    /// 绑定/切换书信服务的工作区（命令出口；域内同值去重 + 自愈重试）。
    ///
    /// 返回 `false` = 投递即败（VM 信箱满 / actor 已停）—— 域内自愈
    /// 重试（旧 submit 失败纪律逐字）。
    pub fn submit_missive_set_workspace(
        &mut self,
        cx: Option<&mut App>,
        workspace_dir: PathBuf,
    ) -> bool {
        let _ = cx;
        self.missive.bind_workspace(workspace_dir)
    }

    /// debug 结构化调用的命令出口（唯一书信写入口；本期只有 debug 消费）。
    ///
    /// 回执经嵌入式通道落 `debug_result`（序号 + 结果）供视图按序号消费
    /// （spec: 服务拒绝可见）。消费方在 `#![cfg(debug_assertions)]` 的
    /// debug 模块 —— release 无调用点。
    #[cfg(debug_assertions)]
    pub fn submit_missive_op(
        &mut self,
        cx: Option<&mut App>,
        op: missive_subsystem::ops::ParsedRequest,
    ) -> bool {
        let _ = cx;
        self.missive.debug_op(op)
    }

    /// debug 视图消费的最近回执 `(序号, 结果)`。
    /// task 5.3 起**仅测试构建**: 生产读口已改走 `DomainHandles`。
    #[cfg(test)]
    pub fn missive_debug_result(&self, cx: Option<&App>) -> Option<(u64, MissiveOpResult)> {
        let _ = cx;
        self.missive.debug_result()
    }

    /// lua 索引快照镜像（clean-batch 后读 `LuaDomain` 快照口）。
    /// task 5.3 起**仅测试构建**: 生产读口已改走 `DomainHandles`。
    #[cfg(test)]
    pub fn lua_view(&self, cx: Option<&App>) -> Option<IndexSnapshot> {
        let _ = cx;
        self.lua.view()
    }

    /// cpp root 注入命令出口（clean-batch：VM actor ask 服务，失败点名
    /// 经效果消息）。workspace 随命令携带（服务据此读配置）。
    /// 消费方 = AppCppHost / TerminalApp::submit_cpp_* 包装（均 debug 门）+ 测试。
    #[cfg(debug_assertions)]
    pub fn submit_cpp_set_roots(
        &mut self,
        cx: Option<&mut App>,
        roots: Vec<PathBuf>,
        workspace_dir: Option<PathBuf>,
    ) -> bool {
        let _ = cx;
        self.cpp.set_roots(roots, workspace_dir)
    }

    /// cpp 符号搜索命令出口（实时搜索；失败静默 — spec: no error is shown）。
    /// 消费方 = AppCppHost / TerminalApp::submit_cpp_search 包装（均 debug 门）+ 测试。
    #[cfg(debug_assertions)]
    pub fn submit_cpp_search(&mut self, cx: Option<&mut App>, query: String) -> bool {
        let _ = cx;
        self.cpp.search(query)
    }

    /// clangd 安装目录配置命令出口（design D6/D10：面板无写路径 —
    /// 校验/落盘全在服务，失败经效果消息点名）。
    pub fn submit_cpp_set_clangd_path(
        &mut self,
        cx: Option<&mut App>,
        workspace_dir: PathBuf,
        clangd_dir: PathBuf,
    ) -> bool {
        let _ = cx;
        self.cpp.set_clangd_path(workspace_dir, clangd_dir)
    }

    /// cpp watch 绑定命令（配置面板开面板时带 ws 补发 — 服务重载配置
    /// 并即推快照，面板预填源；clean-batch 后走 VM actor）。
    pub fn submit_cpp_watch(&mut self, workspace_dir: Option<PathBuf>) -> bool {
        self.cpp.watch(workspace_dir)
    }

    /// cpp 索引快照镜像（clean-batch 后读 `CppDomain` 快照口）。
    #[allow(dead_code)] // 生产读口走 DomainHandles; 此口供测试/宿主缝
    pub fn cpp_view(&self, cx: Option<&App>) -> Option<CppIndexSnapshot> {
        let _ = cx;
        self.cpp.view()
    }

    /// cpp 搜索结果镜像: (回显 query, 命中)——视图按当前输入比对新鲜度。
    #[allow(dead_code)]
    pub fn cpp_hits(&self, cx: Option<&App>) -> Option<(String, Vec<CppSymbolHit>)> {
        let _ = cx;
        self.cpp.hits()
    }

    /// lua 搜索结果镜像: (回显 query, 命中)——视图按当前输入比对新鲜度。
    /// task 5.3 起**仅测试构建**: 生产读口已改走 `DomainHandles`。
    #[cfg(test)]
    pub fn lua_hits(&self, cx: Option<&App>) -> Option<(String, Vec<SymbolHit>)> {
        let _ = cx;
        self.lua.hits()
    }

    /// 测试缝: 注入项目树镜像 (无头测试不经真实 load 时的视图数据源;
    /// 优先于真实镜像, 不被服务首推空快照踩掉)。
    ///
    /// change merge-workspace-domain 3.3: join (`WorkspaceVM::ws_view`)
    /// 读 VM 自己的 `tree_view` —— 注入必须**同源**写入, 否则侧栏 join
    /// 看不见注入值。`tree_view_override` 仍写 (保住 `tree_view()` 读口的
    /// 抗踩语义)。
    #[cfg(test)]
    pub(crate) fn set_tree_view_for_test(&mut self, snap: TreeSnapshot) {
        // actor 化: 注入经命令 (VM 内双写 override+真镜像, 抗踩语义同旧;
        // 门比较键改 invoke 边界现算 —— 不再需要注入即重建)。
        self.workspace.set_tree_override_for_test(Some(snap));
    }

    /// 测试缝: 注入会话投影 (同 `set_tree_view_for_test` 的同源理由 —
    /// join 读 `workspace.sessions_view`, 只写 SessionsVM 侧看不见)。
    /// 两副本各自独立 (T2 甲 双订阅的测试面镜像)。
    #[cfg(test)]
    pub(crate) fn set_sessions_view_for_test(
        &mut self,
        view: agent_subsystem::contract::SessionView,
    ) {
        // 双订阅 (T2 甲): 两域各自落同一份 raw 投影 —— D5 双直订的
        // 测试面镜像 (同步 ask 缝, 注入后立即读的旧形态保真)。
        self.sessions.set_sessions_for_test(view.clone());
        self.workspace.set_sessions_for_test(view);
    }

    /// 测试缝: kill asset 服务 actor —— 原 `manager.unload(asset_id)`
    /// 故障注入的直起等价 (VM 持旧句柄 ⇒ ask 即时失败; 5.1 例外清单)。
    #[cfg(test)]
    pub fn kill_asset_for_test(&self) {
        self.asset_ref
            .as_ref()
            .expect("asset 直起句柄在场")
            .kill();
    }

    /// 取走控制成功回执（app 据此切 console tab；失败已入 notice）。
    pub fn take_successes(&self) -> Vec<CtrlOp> {
        self.sessions.take_successes()
    }

    /// 取走 Select 在途目标（成功回执后消费 —— D10 一步焦点载体）。
    pub fn take_pending_select(&self) -> Option<SessionId> {
        self.sessions.take_pending_select()
    }

    /// 取走关闭前 idle 查询回执（`Some((id, idle))`；读到即清，二次取空）。
    /// design D1：独立于成功回执/notice —— 查询失败不产红条。
    pub fn take_idle_for_close(&self) -> Option<(SessionId, Option<bool>)> {
        self.sessions.take_idle_for_close()
    }


    /// 读取 + 消费 solution 操作成功回执（表单签自关 —— design D7: 按 id
    /// 配对, 不按 label 文案）。读走快照克隆, 再发消费命令只删读到的那批
    /// (落账与消费之间新到的成功留给下一拍, 不丢)。
    pub fn take_sol_successes(&mut self, cx: Option<&mut App>) -> Vec<String> {
        let ids = self.workspace_of(cx.as_deref()).sol_successes.clone();
        if !ids.is_empty() {
            self.workspace.consume_successes(&ids);
        }
        ids
    }

    /// 当前会话投影镜像（workspace-overview/active 渲染源；快照克隆 ——
    /// actor 化后无驻留引用可借；`SessionView` 字段全 Arc, 克隆廉价）。
    pub fn sessions_view(&self) -> Option<SessionView> {
        self.sessions.snapshot().sessions_view.clone()
    }

    // 切换清场已迁 `WorkspaceVM::clear_all_sessions`（change
    // merge-workspace-domain 3.4, B2 直调）—— 判决与发信都在 VM：读它
    // 自持的投影、经注入的 `ClosePort` 直调 agent-subsystem。本结构不再持
    // 逐 id 关闭循环。
}

#[cfg(test)]
mod tests {
    use super::*;
    use lua_language_subsystem::IndexPhase;
    use std::time::{Duration, Instant};

    fn wait_until(mut cond: impl FnMut() -> bool, timeout: Duration) -> bool {
        let deadline = Instant::now() + timeout;
        loop {
            if cond() {
                return true;
            }
            if Instant::now() >= deadline {
                return false;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    fn temp_scan(tag: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "smf-gui-{tag}-{}-{:04x}",
            std::process::id(),
            (Instant::now().elapsed().as_nanos() ^ 0x5155) as u16
        ));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    /// change merge-workspace-domain 3.2 方案 1 + workspace-kameo-migration
    /// D5 细化: 门比较键在**调用边界** canonicalize —— raw 保持原样
    /// (渲染/行 id 用), 键才是 canon 后的。落字段的事件边界刷新已退役,
    /// 键源 = 本纯函数 (invoke 边界从快照现算)。没有这条钉, "canon 落地"
    /// 无从得知 (门测试用假路径, canon 恒为恒等)。
    #[test]
    fn gate_projects_of_canonicalizes_raw_paths() {
        use workspace_subsystem::{
            ProjectDesc, ProjectNode, SolutionItem, SolutionNode, TreeSnapshot,
        };

        let dir = temp_scan("gatekey");
        let real_root = dir.join("proj");
        std::fs::create_dir_all(&real_root).unwrap();
        // 同一目录的**非 canonical 拼写** (含 `.` 段) —— 字符串与真值不同。
        let raw_root = dir.join(".").join("proj");

        let snap = TreeSnapshot {
            solutions: std::sync::Arc::from(vec![]),
            hierarchy: std::sync::Arc::from(vec![SolutionNode {
                item: SolutionItem::Simple {
                    name: (raw_root.clone()).file_name().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default(),
                    paths: vec![raw_root.clone()],
                    register_to_asset_manager: false,
                    git_enabled: false,
                },
                projects: std::sync::Arc::from(vec![ProjectNode {
                    desc: ProjectDesc {
                        name: "proj".into(),
                        root: raw_root.clone(),
                        is_git: false,
                    },
                    worktrees: std::sync::Arc::from([]),
                    actions: std::sync::Arc::from([]),
                }]),
                actions: std::sync::Arc::from([]),
            }]),
        };

        let projects = Domains::gate_projects_of(&snap);
        let key_root = &projects[0].2;
        assert_ne!(
            key_root, &raw_root,
            "比较键必须 canonicalize (raw 带 `.` 段, 与真值不同串)"
        );
        assert_eq!(
            key_root,
            &crate::host::canonicalize_or_self(&raw_root),
            "canon 语义与宿主能力一致"
        );
        // raw 不被动 (行 id 锚点保全 —— 方案 1 的核心不变量)
        assert_eq!(
            snap.hierarchy[0].projects[0].desc.root, raw_root,
            "raw 字段原样 (渲染/行 id 用)"
        );
        std::fs::remove_dir_all(&dir).ok();
    }

    /// change retire-router-vml 3.2 (design D2/D4): **直起换代钉** ——
    /// 六服务 bootstrap 即 `available`（登记件, 同步非事件）、agent
    /// PushPort 双直订在场、watch 身份登记就位。
    #[test]
    fn bootstrap_direct_starts_all_services() {
        let layer = Domains::bootstrap(None).expect("bootstrap");
        let snap = layer.registry.snapshot();
        for name in [
            "agent",
            "solution",
            "asset",
            "lua",
            "cpp",
            "missive",
            "file",
        ] {
            assert_eq!(
                snap.get(name),
                Some(&RegistryState::Available),
                "直起成功即 available: {name}"
            );
        }
        assert_eq!(
            snap.len(),
            7,
            "登记恰七服务 (file 随 detail-content-file-subsystem D9; dialog 随 \
             align-dialog-crate 退出登记 —— 纯内存域不登记, detail-content 同口径)"
        );
        assert!(layer.watch.agent_watch_sent, "agent PushPort 双直订在场");
        assert!(layer.watch.agent_ready, "注册即接上 (app 补推主题同位)");
        assert!(layer.watch.agent_actor.is_some(), "actor 身份登记在场");
    }

    /// change add-notice-module task 5.1 (design D6): bootstrap 起
    /// `NoticeDomain` —— 共享 bin runtime handle、纯内存域不登记服务注册表
    /// （dialog 同口径）；读口可用：起点零积压、投递 `Show` 后效果落队可取。
    #[test]
    fn bootstrap_spawns_usable_notice_domain() {
        let layer = Domains::bootstrap(None).expect("bootstrap");
        assert_eq!(
            layer.notice.pending_effects(),
            0,
            "起点零积压 (pending_effects 读口在场)"
        );

        let id = notice_subsystem::NoticeId::next();
        layer
            .notice
            .vm()
            .tell(notice_subsystem::Show {
                id,
                spec: notice_subsystem::NoticeSpec::new(notice_subsystem::NoticeLevel::Info, "装配冒烟"),
                reply: Arc::new(notice_subsystem::FnNoticeSink(|_| {})),
            })
            .try_send()
            .expect("Show 受理");
        assert!(
            wait_until(|| layer.notice.pending_effects() == 1, Duration::from_secs(3)),
            "Show 效果落队 (域可用)"
        );
        let effs = layer.notice.take_effects();
        assert!(
            matches!(effs.as_slice(), [notice_subsystem::Effect::Show { id: x, .. }] if *x == id),
            "取件拿到上屏效果: {effs:?}"
        );
        assert_eq!(layer.notice.pending_effects(), 0, "取空");
    }

    /// change add-missive-subsystem task 4.2（clean-batch 改 actor 链路）:
    /// 绑定 + 创建命令 → 服务真落 SQLite → 推送直达 VM 快照口（零泵相位）。
    #[test]
    fn missive_changed_fills_the_mirror() {
        use missive_subsystem::contract::{Actor, ActorType, CreateReq};
        use missive_subsystem::ops::ParsedRequest;

        let dir = temp_scan("missives-mirror");
        let mut layer = Domains::bootstrap(None).expect("bootstrap");
        // 绑定工作区（命令）→ 服务在阻塞池内开库；等开库落地帧
        // （清场 gen+1、开库完成 gen+1）再发写，避免 NoWorkspace 竞态。
        assert!(
            layer.submit_missive_set_workspace(None, dir.clone()),
            "bind 命令受理"
        );
        assert!(
            wait_until(
                || layer
                    .missive_view(None)
                    .is_some_and(|v| v.generation >= 2),
                Duration::from_secs(5)
            ),
            "工作区绑定应落地"
        );
        assert!(
            layer.submit_missive_op(
                None,
                ParsedRequest::Create(CreateReq {
                    title: "mirror missive".into(),
                    content: "c".into(),
                    missive_type: Default::default(),
                    from_session: None,
                    to_session: None,
                    from: Actor {
                        kind: ActorType::Agent,
                        id: "agent-1".into(),
                    },
                    to: Actor {
                        kind: ActorType::User,
                        id: "operator".into(),
                    },
                    solution: None,
                    project: None,
                    prev: None,
                }),
            ),
            "create 命令受理"
        );

        assert!(
            wait_until(
                || layer
                    .missive_view(None)
                    .is_some_and(|v| v.missives.iter().any(|t| t.title == "mirror missive")),
                Duration::from_secs(5)
            ),
            "创建落地后镜像应可读, 当前 = {:?}",
            layer.missive_view(None)
        );
        std::fs::remove_dir_all(&dir).ok();
    }

    // ---------- change lua-language-subsystem-bus 2.3/2.4（clean-batch 改 actor 链路） ----------
    // watch 握手时序 / corr 陈旧丢弃 / route_error 静默的钉在域 crate
    // （lua vm/service 测试）——此处留真链路。

    /// 端到端: 真服务真注入 → 推送直达 VM 快照口 (InProgress → Idle +
    /// 诊断带内), 成功路径零噪音; 搜索命中落镜像且 query 回显（零泵相位）。
    #[test]
    fn lua_injection_flow_fills_mirror_with_diagnostics() {
        let dir = temp_scan("lua-flow");
        let mut layer = Domains::bootstrap(None).expect("bootstrap");

        let ws = std::env::temp_dir().join(format!("lua-svc-flow-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&ws);
        std::fs::create_dir_all(&ws).expect("mkdir ws");
        std::fs::write(ws.join("broken.lua"), "local x = (\n").expect("write broken");
        std::fs::write(ws.join("good.lua"), "function mirror_hit_fn()\nend\n").expect("write good");

        assert!(
            layer.submit_lua_set_roots(None, vec![ws.clone()]),
            "注入命令受理"
        );
        assert!(
            wait_until(
                || layer
                    .lua_view(None)
                    .is_some_and(|s| s.status.phase == IndexPhase::Idle),
                Duration::from_secs(30)
            ),
            "镜像推进到 Idle: {:?}",
            layer.lua_view(None)
        );
        let snap = layer.lua_view(None).expect("镜像在场");
        assert!(snap.status.file_count >= 1, "完成态含文件数");
        assert!(snap.status.elapsed_ms.is_some(), "完成态含耗时");
        assert!(!snap.diagnostics.is_empty(), "镜像携带诊断");
        assert!(
            snap.diagnostics[0].file.ends_with("broken.lua"),
            "诊断定位到坏文件: {:?}",
            snap.diagnostics[0]
        );
        assert_eq!(layer.dialog.pending_effects(), 0, "成功路径零噪音");

        assert!(layer.submit_lua_search(None, "mirror_hit".into()), "search 命令受理");
        assert!(
            wait_until(|| layer.lua_hits(None).is_some(), Duration::from_secs(5)),
            "搜索命中落镜像"
        );
        let (q, hits) = layer.lua_hits(None).expect("镜像在场");
        assert_eq!(q, "mirror_hit", "query 回显");
        assert!(hits.iter().any(|h| h.name == "mirror_hit_fn"), "命中真实符号: {hits:?}");

        std::fs::remove_dir_all(&ws).ok();
        std::fs::remove_dir_all(&dir).ok();
    }

    /// change asset-kameo-actor-pilot (task 3.2 端到端半边)：register 命令入
    /// VM actor 信箱 → 自发握手 + ask 服务 → 枚举落地推送 → 版本化快照可读。
    /// **全程不经泵**（wake 替换相位; 断言用等待循环, 无 notify 依赖）。
    #[test]
    fn asset_tree_changed_fills_the_mirror() {
        use asset_subsystem::contract::{
            AssetRegistration, AssetState, ModuleRegistration, ProjectRegistration,
        };

        let dir = temp_scan("asset-mirror");
        let proj = dir.join("proj");
        std::fs::create_dir_all(&proj).unwrap();
        std::fs::write(proj.join("main.rs"), "fn main() {}").unwrap();

        let mut layer = Domains::bootstrap(None).expect("bootstrap");

        // (watch 握手已移入 VM actor 首条命令前自发, design D5 —— 无需手工)

        // 全量注册一个真实项目根
        let reg = AssetRegistration {
            workspace_dir: dir.clone(),
            projects: vec![ProjectRegistration {
                name: "proj".into(),
                root: proj.clone(),
                is_git: false,
                // 纯结构 — 过滤集由服务按 is_git+root 现场供给 (design D3)
                modules: vec![ModuleRegistration {
                    name: "proj".into(),
                    root: proj.clone(),
                    children: Vec::new(),
                }],
            }],
        };
        layer.submit_asset_register(reg).expect("命令受理 (fail-fast 口)");

        // 枚举落地 → typed 推送直达 VM → 快照可读 (零泵拍)
        assert!(
            wait_until(
                || {
                    matches!(
                        layer.asset_view(None).map(|v| v.state),
                        Some(AssetState::Forest { .. })
                    )
                },
                Duration::from_secs(5)
            ),
            "枚举落地后镜像应可读, 当前 = {:?}",
            layer.asset_view(None).map(|v| v.state)
        );

        let snap = layer.asset_view(None, ).expect("镜像存在");
        match &snap.state {
            AssetState::Forest { nodes } => {
                assert_eq!(nodes.len(), 1, "根节点数 = 注册的项目数");
                assert_eq!(nodes[0].label, "proj");
                assert!(nodes[0].id.ends_with("proj"), "根 = 项目目录");
                let mut found = false;
                fn walk(n: &asset_subsystem::contract::AssetNode, hit: &mut bool) {
                    if n.label == "main.rs" {
                        *hit = true;
                    }
                    for c in &n.children {
                        walk(c, hit);
                    }
                }
                for root_node in nodes {
                    walk(root_node, &mut found);
                }
                assert!(
                    found,
                    "内容完整 — 枚举产物应含 main.rs, 实为 {:?}",
                    nodes[0].children
                );
            }
            other => panic!("应为 Forest, 实为 {other:?}"),
        }
        assert!(snap.generation >= 2, "失效 +1、落地 +1");
        std::fs::remove_dir_all(&dir).ok();
    }

    /// change solution-service task 2.2 验证 → workspace-kameo-migration
    /// (D2/D3): `open(path)` 单 ask 落镜像（watch 随首次 ask 自动握手）；
    /// create/configure 经 VM 命令 → typed push 直达镜像（含注册门控对
    /// handoff 的收缩）。断言体零改写。
    #[test]
    fn solution_tree_changed_reaches_mirror() {
        use workspace_subsystem::contract::{
            ACTION_CONFIGURE, ACTION_CREATE, ConfigureReq, CreateReq,
        };

        let dir = temp_scan("sol-mirror");
        // open 含 probe (marker 校验, D2 合一) —— 测试根须是合法工作区。
        crate::project_model::create_workspace_files(&dir).expect("写 marker");
        let mut layer = Domains::bootstrap(None).expect("bootstrap");

        // open 命令: probe+load 合一 → 快照落镜像 (design D2)
        assert!(layer.workspace.open(dir.clone()), "open 命令受理");
        assert!(
            wait_until(
                || {
                    layer.pump();
                    layer.workspace_of(None).workspace.is_some()
                        && layer.workspace_of(None).tree_view.is_some()
                },
                Duration::from_secs(3)
            ),
            "open 落定 (绑定 + 镜像): {:?}",
            layer.workspace_of(None).workspace.is_some()
        );

        // create: 真实项目目录（simple item 的 path 必须存在）
        let proj = dir.join("proj");
        std::fs::create_dir_all(&proj).unwrap();
        assert!(
            layer.workspace.op(
                workspace_subsystem::ActionInvoke {
                    node: None,
                    action_id: ACTION_CREATE.to_string(),
                    args: Some(app_core::vocab::payload::Payload::new(CreateReq {
                        name: proj
                            .file_name()
                            .map(|s| s.to_string_lossy().into_owned())
                            .unwrap_or_default(),
                        paths: vec![proj.clone()],
                        register_to_asset_manager: None,
                        git_enabled: None,
                    })),
                },
                "创建 solution".to_string(),
            ),
            "create 命令受理"
        );
        assert!(
            wait_until(
                || {
                    layer.pump();
                    matches!(layer.workspace_of(None).tree_view, Some(ref t) if t.tree().projects.len() == 1)
                },
                Duration::from_secs(3)
            ),
            "create 后树变更通知到达且镜像更新"
        );
        assert_eq!(
            layer.workspace_of(None).tree_view.as_ref().unwrap().handoff().projects.len(),
            1,
            "默认双 true: 交树含新 project"
        );

        // configure: 一次请求带两面值 → handoff 收缩, 全量集保留 (spec:
        // One request sets both flags / Asset registration flag gates
        // project handoff)
        assert!(
            layer.workspace.op(
                workspace_subsystem::ActionInvoke {
                    // 目标单源 = node (design D4); 两面值在 args (D4)
                    node: Some(crate::app::sol_node_id(&proj)),
                    action_id: ACTION_CONFIGURE.to_string(),
                    args: Some(app_core::vocab::payload::Payload::new(ConfigureReq {
                        register_to_asset_manager: Some(false),
                        git_enabled: Some(false),
                        paths: None,
                    })),
                },
                "配置 solution".to_string(),
            ),
            "configure 命令受理"
        );
        assert!(
            wait_until(
                || {
                    layer.pump();
                    matches!(
                        layer.workspace_of(None).tree_view,
                        Some(ref t) if t.handoff().projects.is_empty()
                            && t.tree().projects.len() == 1
                            && t.solutions.iter().all(|i| {
                                !i.register_to_asset_manager() && !i.git_enabled()
                            })
                    )
                },
                Duration::from_secs(3)
            ),
            "configure 后两面值都落地, 门控交树收缩, solution 的 project 集保留"
        );
        std::fs::remove_dir_all(&dir).ok();
    }

    /// change `migrate-notice-to-notice-subsystem` 2.1 / design D2：新口
    /// `notify_notice` 路由两分支 —— 命中（表单在途 + `create`）→
    /// `workspace.form_fail` 行内错误 **且** 出 notice `Effect::Show`；
    /// 未命中 → 只出 `Effect::Show`。级别由发起点给（此处 Error），
    /// `action_id` 仍只出现在转发口（dialog/notice crate 零业务词汇）。
    #[test]
    fn notify_notice_routes_form_failure_and_tells_notice() {
        use notice_subsystem::NoticeLevel;

        let mut layer = Domains::bootstrap(None).expect("bootstrap");
        let _ = layer.notice.take_effects();

        // 分支 2: 未命中路由 (表单不在途) —— 只出提示条, 表单不动
        layer.notify_notice(
            Some(workspace_subsystem::contract::ACTION_PULL),
            NoticeLevel::Error,
            "拉取失败: 目标不存在".to_string(),
        );
        assert!(
            wait_until(|| layer.notice.pending_effects() == 1, Duration::from_secs(3)),
            "未命中 → 恰一条提示条"
        );
        let effs = layer.notice.take_effects();
        match effs.first() {
            Some(notice_subsystem::Effect::Show { spec, .. }) => {
                assert_eq!(spec.level, NoticeLevel::Error, "级别由发起点给");
                assert_eq!(spec.message, "拉取失败: 目标不存在", "文案原样上屏");
            }
            other => panic!("应为上屏效果: {other:?}"),
        }
        assert!(
            layer.workspace.snapshot().sol_config_error.is_none(),
            "表单不在途 → 不落行内错误"
        );

        // 分支 1: 表单在途 + create → 行内错误 (路由随迁) + Show
        assert!(layer.workspace.form_start(), "表单乐观态受理");
        assert!(
            wait_until(
                || layer.workspace.snapshot().sol_config_inflight,
                Duration::from_secs(3)
            ),
            "在途位落起"
        );
        layer.notify_notice(
            Some(workspace_subsystem::ACTION_CREATE),
            NoticeLevel::Error,
            "添加 solution失败: boom".to_string(),
        );
        assert!(
            wait_until(|| layer.notice.pending_effects() == 1, Duration::from_secs(3)),
            "路由命中仍出提示条"
        );
        assert!(
            wait_until(
                || layer.workspace.snapshot().sol_config_error.is_some(),
                Duration::from_secs(3)
            ),
            "路由命中 → 行内错误"
        );
        let snap = layer.workspace.snapshot();
        assert_eq!(
            snap.sol_config_error.as_deref(),
            Some("添加 solution失败: boom"),
            "行内错误带原文案"
        );
        assert!(!snap.sol_config_inflight, "失败清在途位 (签保留)");
        let effs = layer.notice.take_effects();
        assert_eq!(effs.len(), 1, "提示条恰一条: {effs:?}");
    }

    /// change agent-subsystem task 3.1 (spec delta 场景 1 的 reply 路径):
    /// 控制回执 Err → notice 点名操作 + 无重复（change
    /// agent-sessions-kameo-migration 3.3 改代钉）：typed 命令 → VM ask →
    /// `HandlerError` → 域效果 → notice 队列。change
    /// `migrate-notice-to-notice-subsystem` 3.4 改道后断言改查 **notice
    /// 效果队列**（文案与级别期望值不变：真故障 → Error）。
    #[test]
    fn failed_control_reply_shows_notice() {
        use agent_subsystem::contract::SessionId;

        let dir = temp_scan("ctrl-notice");
        let mut layer = Domains::bootstrap(None).expect("bootstrap");

        // select 未知 id: 命令受理 (agent 句柄在手) → ask 回执失败 → 效果
        assert!(
            layer.sessions.select(SessionId(999)),
            "命令受理 (fail-fast 拒 = 另一文案面)"
        );
        assert!(
            wait_until(
                || {
                    layer.pump(); // dispatch: 效果转发 notice 提示条
                    layer.notice.pending_effects() > 0
                },
                Duration::from_secs(3)
            ),
            "失败回执必须产生提示条"
        );

        let effs = layer.notice.take_effects();
        assert_eq!(effs.len(), 1, "单条单效果: {effs:?}");
        let msg = match effs.first() {
            Some(notice_subsystem::Effect::Show { spec, .. }) => {
                assert_eq!(
                    spec.level,
                    notice_subsystem::NoticeLevel::Error,
                    "真故障 → Error 级"
                );
                spec.message.clone()
            }
            other => panic!("应为上屏效果: {other:?}"),
        };
        assert!(msg.contains("切换会话"), "提示条点名操作: {msg}");
        assert!(msg.contains("no such session"), "携带服务错误文案: {msg}");

        // 效果已取空: 后续 pump 无重复通知
        layer.pump();
        assert_eq!(layer.notice.pending_effects(), 0, "无重复通知");
        std::fs::remove_dir_all(&dir).ok();
    }

    /// change agent-sessions-kameo-migration task 4.4: agent 域 actor 通路
    /// 计数进 MetricsVM —— debug 第六行按域稳定序（BTreeMap）展开时
    /// agent 对在场（change 2 workspace 对同款）。
    #[test]
    fn metrics_samples_agent_actor_counts() {
        let dir = temp_scan("agent-counts");
        let mut layer = Domains::bootstrap(None).expect("bootstrap");
        let sc = layer.sessions.counters();
        layer.sample_actor(None, "agent", sc.failed_sends, sc.ask_timeouts);
        let entry = layer.metrics.actor_counts.get("agent").copied();
        assert_eq!(
            entry,
            Some(metrics::ActorDomainCounts {
                send_fails: sc.failed_sends,
                ask_timeouts: sc.ask_timeouts,
            }),
            "agent 域计数在场 (第六行展开源)"
        );
        // 采样脏门: 同值再采不翻转
        assert!(
            !layer.sample_actor(None, "agent", sc.failed_sends, sc.ask_timeouts),
            "同值不 notify"
        );
        std::fs::remove_dir_all(&dir).ok();
    }

    /// change retire-router-vml 4.2 (design D6): 状态拍换血 —— 采样源 =
    /// **登记件快照**, 脏门同款; 登记翻转 (崩溃 → error) 再采即唤醒。
    #[test]
    fn metrics_states_sample_from_registry() {
        let mut layer = Domains::bootstrap(None).expect("bootstrap");
        let snap = layer.registry.snapshot();
        assert!(layer.sample_states(None, &snap), "首拍必翻转");
        assert_eq!(layer.metrics.states, snap, "采样源 = 登记件快照 (D6)");
        assert!(!layer.sample_states(None, &snap), "同值不唤醒 (脏门)");
        // 崩溃登记 → 快照翻转 → 再采唤醒 (spec: Crash lands in error)
        layer.registry.mark_error("asset");
        let snap2 = layer.registry.snapshot();
        assert!(layer.sample_states(None, &snap2), "登记翻转 → 唤醒");
        assert_eq!(
            layer.metrics.states.get("asset"),
            Some(&RegistryState::Error),
            "error 落 VM 快照"
        );
    }

    /// change solution-git-worktree 5.2 → workspace-kameo-migration D3/D4:
    /// git 完成事件 typed push 直达 VM；action_id 点名与文案断言随实现迁
    /// `workspace-subsystem::vm` 测试，此处钉 layer 级：失败 notice 经效果
    /// 队列出、以 action_id 为路由键。
    #[test]
    fn git_op_finished_pushes_op_notices_naming_action() {
        use workspace_subsystem::contract::ACTION_PULL;

        let dir = temp_scan("git-finished");
        let mut layer = Domains::bootstrap(None).expect("bootstrap");
        // 新通路: 操作失败 → VM 效果以 action_id 点名 (D7 路由按 id)
        assert!(
            layer.workspace.op(
                workspace_subsystem::ActionInvoke {
                    node: Some(workspace_subsystem::solution_node_id("gone-proj")),
                    action_id: ACTION_PULL.to_string(),
                    args: None,
                },
                "拉取".to_string(),
            ),
            "op 命令受理"
        );
        let deadline = std::time::Instant::now() + Duration::from_secs(3);
        let notice = loop {
            if let Some(workspace_subsystem::vm::VmEffect::Notice(action, text)) =
                layer.workspace.take_effects().into_iter().find(|e| {
                    matches!(e, workspace_subsystem::vm::VmEffect::Notice(_, _))
                })
            {
                break (action, text);
            }
            assert!(
                std::time::Instant::now() < deadline,
                "操作失败效果未在窗口内落地"
            );
            layer.pump();
            std::thread::sleep(std::time::Duration::from_millis(5));
        };
        assert_eq!(notice.0.as_deref(), Some(ACTION_PULL), "路由键 = action_id");
        assert!(notice.1.contains("拉取失败"), "{}", notice.1);
        std::fs::remove_dir_all(&dir).ok();
    }

    /// change solution-service → workspace-kameo-migration D3 + change
    /// `retire-router-vml` 3.2: 现钉 ——
    /// ① 操作失败 → 效果以 action_id 点名;
    /// ② 打开失败 → 落 `open_failure` 统一收口, **不出 notice**。
    #[test]
    fn workspace_failures_name_actions_and_open_failure_stays_quiet() {
        use workspace_subsystem::contract::ACTION_PULL;

        let dir = temp_scan("route-err");
        let mut layer = Domains::bootstrap(None).expect("bootstrap");
        let _ = layer.dialog.take_effects();

        // 支 1: 操作失败 (目标不存在) → 效果点名 action_id + label (D7)
        assert!(
            layer.workspace.op(
                workspace_subsystem::ActionInvoke {
                    node: Some(workspace_subsystem::solution_node_id("gone-proj")),
                    action_id: ACTION_PULL.to_string(),
                    args: None,
                },
                "拉取".to_string(),
            ),
            "op 命令受理"
        );
        let deadline = std::time::Instant::now() + Duration::from_secs(3);
        let notice = loop {
            let effects = layer.workspace.take_effects();
            if let Some(workspace_subsystem::vm::VmEffect::Notice(action, text)) =
                effects.into_iter().find(|e| {
                    matches!(e, workspace_subsystem::vm::VmEffect::Notice(_, _))
                })
            {
                break (action, text);
            }
            assert!(
                std::time::Instant::now() < deadline,
                "操作失败效果未在窗口内落地"
            );
            layer.pump();
            std::thread::sleep(std::time::Duration::from_millis(5));
        };
        assert_eq!(
            notice.0.as_deref(),
            Some(ACTION_PULL),
            "路由键 = action_id (D7)"
        );
        assert!(notice.1.contains("拉取失败"), "{}", notice.1);

        // 支 2: 打开失败 (无 marker) → open_failure 统一收口, 不出 notice
        let bare = temp_scan("route-err-bare"); // 无 marker
        assert!(layer.workspace.open(bare.clone()), "open 命令受理");
        let deadline = std::time::Instant::now() + Duration::from_secs(3);
        loop {
            layer.pump();
            let snap = layer.workspace_of(None);
            if snap.open_failure.is_some() {
                break;
            }
            assert!(
                std::time::Instant::now() < deadline,
                "打开失败未在窗口内落 open_failure"
            );
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        assert_eq!(
            layer.dialog.pending_effects(),
            0,
            "打开链路失败收口在 open_failure, 不弹通知框"
        );
        let _ = layer.workspace.take_effects(); // Fatal 效果由 shell 消费, 此处清场

        std::fs::remove_dir_all(&dir).ok();
    }

    // ---------- change cpp-language-subsystem 4.1（clean-batch 改 actor 链路） ----------
    // watch 一次性守卫 / corr 陈旧丢弃的钉随整对迁移下移域 crate；此处留
    // 面板绑定路径 + 配置拒绝点名 + 真桩镜像链路。

    /// 面板绑定路径 (design D10): watch 带 ws → 服务重载配置即推快照
    /// (面板预填源) + 配置拒绝经 VM 效果点名操作。全程不 spawn。
    #[test]
    fn cpp_watch_bind_and_failure_notice() {
        use cpp_language_subsystem::ClangdSource;
        let dir = temp_scan("cpp-notice");
        let mut layer = Domains::bootstrap(None).expect("bootstrap");

        // 面板绑定路径: 先落配置文件, watch 带 ws → 服务重载即推。
        let ws = temp_scan("cpp-bind-ws");
        let cfg_dir = PathBuf::from("/opt/fake-llvm/bin");
        app_core::config::save(
            &app_core::config::path(&ws, "clangd"),
            &cfg_dir.to_string_lossy().into_owned(),
        )
        .expect("写配置文件");
        assert!(layer.submit_cpp_watch(Some(ws.clone())), "watch 命令受理");
        assert!(
            wait_until(
                || layer
                    .cpp_view(None)
                    .is_some_and(|s| s.status.configured_dir.as_deref() == Some(cfg_dir.as_path())),
                Duration::from_secs(3)
            ),
            "绑定后快照携带配置目录: {:?}",
            layer.cpp_view(None)
        );
        let snap = layer.cpp_view(None).expect("镜像在场");
        assert_eq!(snap.status.configured_dir, Some(cfg_dir.clone()), "配置目录可见");
        assert_eq!(snap.status.clangd_source, ClangdSource::Unresolved, "未注入前 = 未解析");

        // 配置命令被服务拒绝 (无 workspace) → VM 效果点名操作 + 原因。
        assert!(
            layer.submit_cpp_set_clangd_path(None, PathBuf::new(), PathBuf::from("/nowhere")),
            "命令受理（投递面）"
        );
        let deadline = Instant::now() + Duration::from_secs(5);
        let named = loop {
            let effs = layer.cpp.take_effects();
            if let Some(cpp_language_subsystem::vm::CppEffect::Notice(text)) = effs.first() {
                break text.clone();
            }
            assert!(Instant::now() < deadline, "失败效果未在窗口内落地");
            std::thread::sleep(Duration::from_millis(5));
        };
        assert!(named.starts_with("clangd 配置失败"), "点名操作: {named}");
        assert!(named.contains("no workspace"), "带拒绝原因: {named}");

        std::fs::remove_dir_all(&ws).ok();
        std::fs::remove_dir_all(&dir).ok();
    }

    /// (unix, 需桩进程): 镜像落点 — 注入快照落 cpp_view (Idle + 解析来源
    /// + 诊断), 搜索命中 query 回显落 cpp_hits（零泵相位）。
    #[cfg(unix)]
    #[test]
    fn cpp_mirrors_land_via_actor() {
        use cpp_language_subsystem::ClangdSource;
        use cpp_language_subsystem::IndexPhase as CppPhase;

        let dir = temp_scan("cpp-mirror");
        let mut layer = Domains::bootstrap(None).expect("bootstrap");
        let _ = layer.dialog.take_effects();

        let tag = format!("w41-{}", std::process::id());
        let stub = cpp_language_subsystem::test_support::write_stub_clangd(
            &std::env::temp_dir().join(format!("cpp-stub-{tag}")),
        );
        let ws = temp_scan(&format!("cpp-ws-{tag}"));
        let fx = temp_scan(&format!("cpp-fx-{tag}"));
        std::fs::write(fx.join("a.cpp"), "int a;\n").expect("fixture");

        assert!(
            layer.submit_cpp_set_clangd_path(None, ws.clone(), stub.clone()),
            "配置命令受理"
        );
        assert!(
            layer.submit_cpp_set_roots(None, vec![fx.clone()], Some(ws.clone())),
            "注入命令受理"
        );
        assert!(
            wait_until(
                || layer.cpp_view(None).is_some_and(|s| s.status.phase == CppPhase::Idle),
                Duration::from_secs(30)
            ),
            "镜像推进 Idle: {:?}",
            layer.cpp_view(None)
        );
        let snap = layer.cpp_view(None).expect("镜像在场");
        assert_eq!(snap.status.clangd_source, ClangdSource::Configured, "配置命中落镜像");
        assert!(snap.status.file_count >= 1, "文件数落镜像");
        assert!(snap.status.elapsed_ms.is_some(), "耗时落镜像");
        assert!(
            wait_until(
                || layer.cpp_view(None).is_some_and(|s| !s.diagnostics.is_empty()),
                Duration::from_secs(5)
            ),
            "诊断落镜像: {:?}",
            layer.cpp_view(None)
        );
        assert_eq!(layer.dialog.pending_effects(), 0, "成功路径零噪音");

        assert!(layer.submit_cpp_search(None, "stub".into()), "search 命令受理");
        assert!(
            wait_until(|| layer.cpp_hits(None).is_some(), Duration::from_secs(5)),
            "搜索命中落镜像"
        );
        let (q, hits) = layer.cpp_hits(None).expect("镜像在场");
        assert_eq!(q, "stub", "query 回显");
        assert!(hits.iter().any(|h| h.name == "stub_connect"), "命中真实符号: {hits:?}");

        std::fs::remove_dir_all(&ws).ok();
        std::fs::remove_dir_all(&fx).ok();
        std::fs::remove_dir_all(&stub).ok();
        std::fs::remove_dir_all(&dir).ok();
    }

}
