//! missive 域（书信）：**域 actor** —— change clean-batch-actor-migration
//! design D5/D6（模板对齐 `asset-subsystem::vm`）。
//!
//! 旧实体壳（`Entity<MissiveVM>` + `on_event` 镜像 + corr 台账）整对退役。
//! 三态出口:
//!
//! - **快照** — 版本化 `Arc<MissiveVmSnapshot>` 原子发布（`arc-swap` 无锁
//!   读）：视图镜像 + debug 结构化回执 `(序号, 结果)` 同帧发布（debug
//!   视图按序号消费，旧 `missive_debug_result` 读口的等价物）；
//! - **命令** — 工作区绑定 / debug 结构化操作经信箱进入，**单写者顺序
//!   执行流**出站服务（操作 = 嵌入式回执通道 oneshot + 调用方自持截止，
//!   clean-batch design D3）；GUI 不再直接 submit 服务；
//! - **效果** — 本域无红条回显需求（旧域 `note_route_error` 也落 debug
//!   结果而非 notice）：失败一律落 debug 回执（操作）或计数 + 日志
//!   （绑定自愈），**效果出口退化为快照内的 debug 回执**，行为逐字保留。
//!
//! 服务推送（`MissivesChanged`）经 `PushPort` typed tell 直达本 actor
//! 信箱；watch 握手在首条命令前自发（幂等，服务重建 ⇒ id 变化自动重发）。
//!
//! 工作区绑定自愈从"每泵拍"改为 actor 自持定时（`VM_RETRY_DELAY`，
//! asset register 同款）：投递失败/服务缺位不记 bound，下一拍重试。
//!
//! 物理宿主 = 惰性自持的 1-worker runtime（`missive-vm` 线程；asset
//! 同款先例）。逻辑执行流 = 信箱顺序，与物理线程数无关。

use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

use arc_swap::ArcSwapOption;

use app_core::contract::agent::{AgentFilter, AgentInfo, AgentServicePort, SessionsVm};
use app_core::contract::answers::AnswerOutbox;
use app_core::contract::dialog::{
    Answer, DialogClient, DialogOption, DialogReplySink, DialogSpec, DialogVm, Feedback,
    InputDecision,
};
use app_core::contract::notice::{FnNoticeSink, NoticeId, NoticeLevel, NoticeSpec, NoticeVm};

use crate::contract::{
    CompleteReq, MissiveEvents, MissiveSnapshot, MissiveType, MissivesChanged, OpCall, OpError,
    OpResult, SetWorkspaceReq, WatchReq,
};
use crate::forward;
use crate::ops::ParsedRequest;
use crate::service::MissiveService;
use app_core::kameo::actor::{Actor, ActorId, ActorRef, Spawn};
use app_core::kameo::error::Infallible;
use app_core::kameo::mailbox;
use app_core::kameo::message::{Context, Message};
use app_core::tokio::sync::oneshot;

/// VM 信箱容量（容量即失败边界，对齐服务/asset）。
pub const VM_MAILBOX_BOUND: usize = 64;

/// ask/操作截止时限（调用方持有；对齐 asset `VM_ASK_TIMEOUT`）。
pub const VM_ASK_TIMEOUT: Duration = Duration::from_secs(5);

/// 绑定自愈重试延时（旧"每 50ms 泵拍重试"的 actor 化等价物）。
pub const VM_RETRY_DELAY: Duration = Duration::from_millis(50);

/// 转发触发时查询有效会话的截止（对齐 `VM_ASK_TIMEOUT` 口径）。
const FORWARD_QUERY_TIMEOUT: Duration = Duration::from_secs(5);

/// 转发选择/提示框超时（口径同会话关闭确认/重命名）。
const FORWARD_DIALOG_TIMEOUT: Duration = Duration::from_secs(30);

/// 转发 dialog 业务键（change `iterate-handoff-forward-dialog` D4：永不
/// 出本 crate —— dialog 只认 `DialogId` 与 `DialogSpec`）。
#[derive(Clone, PartialEq, Eq, Hash, Debug)]
pub enum DlgKey {
    /// 书信转发（确认框/提示框按 missive id 同键撤旧；覆盖 handoff 与
    /// common 两种可转发体裁）。
    Forward(i64),
}

/// dialog 回执消息（`DialogClient` 的 wrap 目标）。
#[derive(Clone)]
pub enum MissiveMsg {
    DialogFb(Feedback),
}

/// 转发编排依赖（change `iterate-handoff-forward-dialog` D4）：全 `Option`，
/// 缺位只留日志/降级。bin 在 `Domains` 装配期注入；测试按需构造。
#[derive(Clone, Default)]
pub struct MissiveVmDeps {
    /// 会话服务端口（`AgentServicePort::query_agents` 查有效会话）。
    pub agent: Option<Arc<dyn AgentServicePort>>,
    /// 会话投影端口（送达二次验证：存活/忙闲路由）。
    pub sessions: Option<Arc<dyn SessionsVm>>,
    /// 注入通道（会话创建时工厂登记；转发注入共用同一份）。
    pub outbox: Option<AnswerOutbox>,
    /// dialog VM 端口（发起单选框）。
    pub dialog: Option<Arc<dyn DialogVm>>,
    /// notice VM 端口（发起转发提示条 —— design D7：直投、无簿记无撤旧）。
    pub notice: Option<Arc<dyn NoticeVm>>,
}

/// 版本化快照（读面单元）：不可变，整体替换。
#[derive(Clone, Debug)]
pub struct MissiveVmSnapshot {
    /// VM 发布版本：每次内容落地 +1（单调）。**wake 第一道门**。
    pub version: u64,
    /// 服务镜像（None = 首推未达）；面板按服务 `generation` 做 O(1)
    /// 相等比对（第二道门，既有 spec 语义逐字保留）。
    pub view: Option<MissiveSnapshot>,
    /// debug 结构化调用的最近回执（序号 + 结果）—— 视图按序号消费。
    pub debug_result: Option<(u64, OpResult)>,
}

/// actor 面计数（薄观测口数据源；GUI 侧采样）。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct MissiveCounters {
    /// 工作区绑定命令受理数。
    pub bind_sends: usize,
    /// debug 结构化操作命令受理数。
    pub op_sends: usize,
    /// try_send 即败数（fail-fast 留痕：信箱满 / actor 已停）。
    pub failed_sends: usize,
    /// 操作截止时限命中数。
    pub ask_timeouts: usize,
}

/// 三态出口的共享载体（handle 读 + actor 写）。类型公开仅因
/// `Actor::Args` 的接口可见性要求；字段私有, 无使用面。
#[doc(hidden)]
#[derive(Default)]
pub struct Shared {
    /// 快照发布位（无锁读; 写者 = actor 执行流单点）。
    published: ArcSwapOption<MissiveVmSnapshot>,
    /// 观测计数。
    c_bind: AtomicUsize,
    c_op: AtomicUsize,
    c_failed: AtomicUsize,
    c_timeout: AtomicUsize,
    /// handle 侧同值去重（GUI 每泵拍调 bind；只在变化时投命令 ——
    /// 旧 GUI `missive_workspace` 去重的等价物，避免冗余消息/计数）。
    last_bind: Mutex<Option<PathBuf>>,
    /// 测试缝：逐实例截止覆写（并行测试互不串扰，asset 同款）。
    #[cfg(test)]
    ask_timeout: std::sync::Mutex<Option<Duration>>,
}

impl Shared {
    fn ask_timeout(&self) -> Duration {
        #[cfg(test)]
        if let Some(d) = *self.ask_timeout.lock().expect("ask timeout seam poisoned") {
            return d;
        }
        VM_ASK_TIMEOUT
    }

    fn counters(&self) -> MissiveCounters {
        MissiveCounters {
            bind_sends: self.c_bind.load(Ordering::Relaxed),
            op_sends: self.c_op.load(Ordering::Relaxed),
            failed_sends: self.c_failed.load(Ordering::Relaxed),
            ask_timeouts: self.c_timeout.load(Ordering::Relaxed),
        }
    }
}

/// 域 actor 状态（**唯一写者**：一切可变状态只在本执行流上改）。
pub struct MissiveVM {
    /// 服务 actor 句柄（装配期注入; 实例重建经 `VmSetService` 换新）。
    svc: Option<ActorRef<MissiveService>>,
    /// 自身引用（握手携带; on_start 注入）。
    me: ActorRef<Self>,
    /// 出口载体。
    shared: Arc<Shared>,
    /// 最近服务镜像。
    view: Option<MissiveSnapshot>,
    /// 发布版本（单调, 本执行流私有）。
    version: u64,
    /// debug 回执序号（每次落地 +1）。
    debug_seq: u64,
    /// debug 最近回执。
    debug_result: Option<(u64, OpResult)>,
    /// 已成功绑定的工作区（同值零动作）。
    bound: Option<PathBuf>,
    /// 待绑定工作区（失败自愈重试的驱动源; 新命令 supersede）。
    held: Option<PathBuf>,
    /// watch 握手已投递到的服务 actor（服务重建 ⇒ id 变化自动重发）。
    watched_for: Option<ActorId>,
    /// 会话服务端口（转发查询）。
    agent: Option<Arc<dyn AgentServicePort>>,
    /// 会话投影与注入通道（转发投递）。
    sessions: Option<Arc<dyn SessionsVm>>,
    outbox: Option<AnswerOutbox>,
    /// dialog 脚手架（转发单选框；回执 tell 回本 actor mailbox）。
    dialog: Option<DialogClient<DlgKey>>,
    /// notice VM 端口（转发提示条直投；D7：无簿记无撤旧）。
    notice: Option<Arc<dyn NoticeVm>>,
}

/// 入站命令（GUI → VM；均 tell —— 受理与否由 try_send 同步判定）。
#[derive(Clone)]
struct VmSetService(Option<ActorRef<MissiveService>>);
#[derive(Clone)]
struct VmBindWorkspace(PathBuf);
#[derive(Clone)]
struct VmDebugOp(ParsedRequest);
/// 自持定时：绑定自愈重试拍。
#[derive(Clone)]
struct VmRetry;
/// 面板 `转发` 触发（tell）。
#[derive(Clone)]
struct VmBeginForward(i64);
/// 面板 `完成` 触发（tell；change add-common-missive 2.3）。
#[derive(Clone)]
struct VmComplete(i64);
/// 会话查询结果自投（spawn 任务 → 信箱）。
#[derive(Clone)]
struct VmForwardAgents {
    missive_id: i64,
    missive_type: MissiveType,
    /// 触发时的来源 project（缺失 = 未记录）。
    source_project: Option<String>,
    result: Result<Vec<AgentInfo>, String>,
}

// ---------------- Actor ----------------

/// `MissiveEvents` 接收半边：服务推口（命名 trait）→ VM actor tell。
pub(crate) struct VmEvents(pub(crate) ActorRef<MissiveVM>);
impl MissiveEvents for VmEvents {
    fn push_missives(&self, event: MissivesChanged) {
        let _ = self.0.tell(event).try_send();
    }
}

/// dialog 回执口：`Feedback` → `MissiveMsg::DialogFb` tell 回本 actor mailbox。
struct MissiveDialogSink {
    me: ActorRef<MissiveVM>,
}

impl DialogReplySink for MissiveDialogSink {
    fn on_feedback(&self, fb: Feedback) {
        if let Err(err) = self.me.tell(MissiveMsg::DialogFb(fb)).try_send() {
            app_core::log::warn!("dialog: 回执投递失败 (发起方不可达), 丢弃: {err}");
        }
    }
}

impl Actor for MissiveVM {
    type Args = (Option<ActorRef<MissiveService>>, MissiveVmDeps, Arc<Shared>);
    type Error = Infallible;

    async fn on_start(
        (svc, deps, shared): Self::Args,
        me: ActorRef<Self>,
    ) -> Result<Self, Self::Error> {
        let dialog = deps.dialog.map(|vm| {
            let reply: Arc<dyn DialogReplySink> = Arc::new(MissiveDialogSink { me: me.clone() });
            DialogClient::new(vm, reply)
        });
        Ok(Self {
            svc,
            me,
            shared,
            view: None,
            version: 0,
            debug_seq: 0,
            debug_result: None,
            bound: None,
            held: None,
            watched_for: None,
            agent: deps.agent,
            sessions: deps.sessions,
            outbox: deps.outbox,
            dialog,
            notice: deps.notice,
        })
    }
}

/// common 转发候选选项（change `relax-common-missive-forward` design D3）：
///
/// - 未记录来源 project → 全部原名 + 原序；
/// - 记录了来源 project → 同 project 候选项稳定排前（原名），他 project
///   候选项排后且标签追加项目路径（去掉 `project://` 前缀）；缺失 project
///   的候选项按他 project 处理（无路径可追加则保持原名）。
fn common_forward_options(list: Vec<AgentInfo>, source_project: Option<&str>) -> Vec<DialogOption> {
    let Some(source) = source_project else {
        return list
            .into_iter()
            .map(|a| DialogOption {
                id: a.id,
                label: a.name,
            })
            .collect();
    };
    let (same, other): (Vec<_>, Vec<_>) = list
        .into_iter()
        .partition(|a| a.project.as_deref() == Some(source));
    same.into_iter()
        .map(|a| DialogOption {
            id: a.id,
            label: a.name,
        })
        .chain(other.into_iter().map(|a| {
            let label = match a.project.as_deref() {
                Some(p) if !p.is_empty() => {
                    let path = p.strip_prefix("project://").unwrap_or(p);
                    format!("{} — {}", a.name, path)
                }
                _ => a.name.clone(),
            };
            DialogOption { id: a.id, label }
        }))
        .collect()
}

impl MissiveVM {
    /// 发布新版本快照（唯一出口）。
    fn publish(&mut self) {
        self.version += 1;
        self.shared
            .published
            .store(Some(Arc::new(MissiveVmSnapshot {
                version: self.version,
                view: self.view.clone(),
                debug_result: self.debug_result.clone(),
            })));
    }

    /// debug 回执落地（序号 +1，视图按序号 O(1) 失效检测）。
    fn land_debug(&mut self, result: OpResult) {
        self.debug_seq += 1;
        self.debug_result = Some((self.debug_seq, result));
        self.publish();
    }

    /// 确保握手（幂等; 投递失败 = fail-fast 留痕, 下一拍命令/重试再补）。
    fn ensure_service(&mut self) -> Option<ActorRef<MissiveService>> {
        let svc = self.svc.clone()?;
        if self.watched_for != Some(svc.id()) {
            let req = WatchReq {
                vm: Arc::new(VmEvents(self.me.clone())),
            };
            match svc.tell(req).try_send() {
                Ok(()) => self.watched_for = Some(svc.id()),
                Err(_) => {
                    self.shared.c_failed.fetch_add(1, Ordering::Relaxed);
                }
            }
        }
        Some(svc)
    }

    /// 工作区绑定出站（tell + fail-fast；成功才记 bound —— 旧纪律逐字）。
    fn pump_bind(&mut self) {
        let Some(path) = self.held.clone() else {
            return;
        };
        if self.bound.as_ref() == Some(&path) {
            self.held = None;
            return;
        }
        let Some(svc) = self.ensure_service() else {
            // 服务缺位（未装载/error 态）：留待下一命令/重试拍。
            self.schedule_retry();
            return;
        };
        match svc
            .tell(SetWorkspaceReq {
                workspace_dir: path.clone(),
            })
            .try_send()
        {
            Ok(()) => {
                self.bound = Some(path);
                self.held = None;
            }
            Err(_) => {
                self.shared.c_failed.fetch_add(1, Ordering::Relaxed);
                app_core::log::warn!(
                    "missive bind tell failed (mailbox full/stopped); retry next tick"
                );
                self.schedule_retry();
            }
        }
    }

    /// 自愈重试拍（50ms; 与 GUI 节拍解耦）。
    fn schedule_retry(&self) {
        drop(self.me.tell(VmRetry).send_after(VM_RETRY_DELAY));
    }

    /// 发起提示条（直投 notice；design D7：**无 `DlgKey` 簿记、无同键
    /// 撤旧** —— notice 本就发起即忘，重复激活时先前提示条不被撤走）。
    /// 转发的各类降级提示与 `完成` 失败提示共用。
    fn show_notice(&mut self, level: NoticeLevel, text: String) {
        let Some(notice) = self.notice.clone() else {
            app_core::log::warn!("missive forward: notice 未装配，跳过提示条");
            return;
        };
        // 空口直投 (change migrate-notice… D5 同款): 反馈 v1 不消费。
        let ok = notice.show(
            NoticeId::next(),
            NoticeSpec::new(level, text),
            Arc::new(FnNoticeSink(|_| {})),
        );
        if !ok {
            app_core::log::warn!("notice: 转发提示条投递失败 (NoticeVM 不可达), 丢弃");
        }
    }

    /// 发起转发单选框（同键 `Forward(id)` 自动撤旧；dialog 对账仍需要）。
    fn show_forward_select(&mut self, missive_id: i64, spec: DialogSpec) {
        let Some(client) = self.dialog.as_mut() else {
            app_core::log::warn!("missive forward: dialog 未装配，跳过选择框");
            return;
        };
        let _ = client.show(DlgKey::Forward(missive_id), spec, FORWARD_DIALOG_TIMEOUT);
    }

    /// 触发转发：按体裁异步查有效会话，结果自投信箱。
    ///
    /// - `handoff_to_implement`：按 missive.project 限定同 project 的 idle
    ///   会话；未记录 project → Info 提示条（旧行为逐字保留）；
    /// - `common`：不限 project，查全部 idle 会话；未记录 project 照常列出。
    fn begin_forward(&mut self, missive_id: i64) {
        if self.dialog.is_none() {
            app_core::log::warn!("missive forward: dialog 未装配，转发起点被忽略");
            return;
        }
        // 取该 missive 的体裁与 project（当前镜像）
        let found = self.view.as_ref().and_then(|view| {
            view.missives
                .iter()
                .chain(view.finished.iter())
                .find(|m| m.id == missive_id)
                .map(|m| (m.missive_type, m.project.clone()))
        });
        let (missive_type, project) = match found {
            Some(pair) => pair,
            None => {
                app_core::log::info!(
                    "missive forward: 书信 #{missive_id} 不在视图，按无可用会话处理"
                );
                // notice 无标题（spec「无标题单段文案」）—— 单段 = 原 message
                self.show_notice(
                    NoticeLevel::Info,
                    "该书信未记录所属 project，无法找到可转发的空闲会话。".to_string(),
                );
                return;
            }
        };
        // common 不限 project；handoff 仍要求记录 project
        let query_project = if missive_type == MissiveType::Common {
            None
        } else {
            match project.clone() {
                Some(p) => Some(p),
                None => {
                    app_core::log::info!(
                        "missive forward: 书信 #{missive_id} 未记录 project，按无可用会话处理"
                    );
                    // notice 无标题（spec「无标题单段文案」）—— 单段 = 原 message
                    self.show_notice(
                        NoticeLevel::Info,
                        "该书信未记录所属 project，无法找到可转发的空闲会话。".to_string(),
                    );
                    return;
                }
            }
        };
        let Some(agent) = self.agent.clone() else {
            self.show_notice(
                NoticeLevel::Error,
                "会话服务不可用，无法获取有效会话。".to_string(),
            );
            return;
        };
        let me = self.me.clone();
        let fut = async move {
            let result = app_core::tokio::time::timeout(
                FORWARD_QUERY_TIMEOUT,
                agent.query_agents(AgentFilter {
                    project: query_project,
                    idle: Some(true),
                }),
            )
            .await;
            let outcome = match result {
                Ok(list) => Ok(list),
                Err(_) => Err("查询有效会话超时".to_string()),
            };
            let _ = me
                .tell(VmForwardAgents {
                    missive_id,
                    missive_type,
                    source_project: project,
                    result: outcome,
                })
                .try_send();
        };
        let _guard = vm_runtime().enter();
        app_core::tokio::spawn(fut);
    }

    /// 查询结果落地：空 → Info 提示条；失败 → Error 提示条；有 → 单选 dialog。
    fn land_forward_agents(&mut self, msg: VmForwardAgents) {
        let VmForwardAgents {
            missive_id,
            missive_type,
            source_project,
            result,
        } = msg;
        match result {
            Err(reason) => {
                app_core::log::warn!(
                    "missive forward: 书信 #{missive_id} 查询有效会话失败: {reason}"
                );
                self.show_notice(NoticeLevel::Error, format!("获取有效会话失败：{reason}"));
            }
            Ok(list) if list.is_empty() => {
                let text = if missive_type == MissiveType::Common {
                    "当前没有空闲会话，无法转发。".to_string()
                } else {
                    "该项目下没有空闲会话，无法转发。".to_string()
                };
                self.show_notice(NoticeLevel::Info, text);
            }
            Ok(list) => {
                let options = if missive_type == MissiveType::Common {
                    common_forward_options(list, source_project.as_deref())
                } else {
                    list.into_iter()
                        .map(|a| DialogOption {
                            id: a.id,
                            label: a.name,
                        })
                        .collect()
                };
                self.show_forward_select(
                    missive_id,
                    DialogSpec::Select {
                        title: "选择目标会话".to_string(),
                        message: format!("选择接收书信 #{missive_id} 的会话"),
                        options,
                    },
                );
            }
        }
    }

    /// dialog 回执：只有单选确认且带选中 id 才发起转发；取消/超时/陈旧零动作。
    fn on_dialog_feedback(&mut self, fb: Feedback) {
        let Some(client) = self.dialog.as_mut() else {
            return;
        };
        let Some((key, answer)) = client.received(&fb) else {
            app_core::log::debug!("missive forward: 陈旧回执丢弃: {}", fb.id);
            return;
        };
        match (key, answer) {
            (
                DlgKey::Forward(missive_id),
                Answer::Select {
                    decision: InputDecision::Confirm,
                    id: Some(agent_id),
                },
            ) => {
                let Some(svc) = self.svc.clone() else {
                    app_core::log::warn!("missive forward: 书信服务不可用，跳过转发 #{missive_id}");
                    return;
                };
                let (Some(agent), Some(sessions), Some(outbox)) = (
                    self.agent.clone(),
                    self.sessions.clone(),
                    self.outbox.clone(),
                ) else {
                    app_core::log::warn!("missive forward: 转发依赖缺位，跳过 #{missive_id}");
                    return;
                };
                let fut = async move {
                    if let Err(reason) = forward::forward_confirmed(
                        &outbox,
                        sessions.as_ref(),
                        agent.as_ref(),
                        &svc,
                        missive_id,
                        &agent_id,
                    )
                    .await
                    {
                        app_core::log::warn!(
                            "missive forward: 书信 #{missive_id} 未转发：{reason}"
                        );
                    }
                };
                let _guard = vm_runtime().enter();
                app_core::tokio::spawn(fut);
            }
            // 取消 / 超时默认（{Cancel, None}）/ 无 id：零动作
            (DlgKey::Forward(_), _) => {}
        }
    }

    /// 直接完成一封书信（面板 `完成` 入口；change add-common-missive 2.3）：
    /// 提交一次 `Complete`（`new → PhaseDone`），成功由服务推送刷新视图，
    /// 失败留日志 + Error 提示条（无本地乐观变更）。
    async fn pump_complete(&mut self, missive_id: i64) {
        let Some(svc) = self.ensure_service() else {
            self.show_notice(
                NoticeLevel::Error,
                format!("完成书信 #{missive_id} 失败：书信服务不可用。"),
            );
            return;
        };
        let (tx, rx) = oneshot::channel();
        let call = OpCall {
            op: ParsedRequest::Complete(CompleteReq { id: missive_id }),
            reply: tx,
        };
        if svc.tell(call).try_send().is_err() {
            self.shared.c_failed.fetch_add(1, Ordering::Relaxed);
            self.show_notice(
                NoticeLevel::Error,
                format!("完成书信 #{missive_id} 失败：书信服务不可达。"),
            );
            return;
        }
        let outcome = match app_core::tokio::time::timeout(self.shared.ask_timeout(), rx).await {
            Ok(Ok(result)) => result.map(|_| ()),
            Ok(Err(_)) => {
                self.shared.c_failed.fetch_add(1, Ordering::Relaxed);
                Err(OpError::Store("missive service stopped".into()))
            }
            Err(_) => {
                self.shared.c_timeout.fetch_add(1, Ordering::Relaxed);
                Err(OpError::Store("missive operation timed out".into()))
            }
        };
        if let Err(e) = outcome {
            app_core::log::warn!("missive complete: 书信 #{missive_id} 未完成：{e}");
            self.show_notice(
                NoticeLevel::Error,
                format!("完成书信 #{missive_id} 失败：{e}"),
            );
        }
    }

    /// debug 结构化操作出站（嵌入式回执通道 + 调用方截止）。
    async fn pump_op(&mut self, op: ParsedRequest) {
        let Some(svc) = self.ensure_service() else {
            self.land_debug(Err(OpError::Store("missive service unavailable".into())));
            return;
        };
        let (tx, rx) = oneshot::channel();
        let call = OpCall { op, reply: tx };
        if svc.tell(call).try_send().is_err() {
            self.shared.c_failed.fetch_add(1, Ordering::Relaxed);
            self.land_debug(Err(OpError::Store("missive service unreachable".into())));
            return;
        }
        match app_core::tokio::time::timeout(self.shared.ask_timeout(), rx).await {
            Ok(Ok(result)) => self.land_debug(result),
            Ok(Err(_)) => {
                // 回执通道关闭（服务 actor 已停 / 结果随实例消亡）。
                self.shared.c_failed.fetch_add(1, Ordering::Relaxed);
                self.land_debug(Err(OpError::Store("missive service stopped".into())));
            }
            Err(_) => {
                self.shared.c_timeout.fetch_add(1, Ordering::Relaxed);
                self.land_debug(Err(OpError::Store("missive operation timed out".into())));
            }
        }
    }
}

// ---------------- typed 消息处理 ----------------

impl Message<VmSetService> for MissiveVM {
    type Reply = ();
    async fn handle(
        &mut self,
        msg: VmSetService,
        _ctx: &mut Context<Self, Self::Reply>,
    ) -> Self::Reply {
        // 实例重建（retry/enable 后的新 actor）⇒ 换句柄 + 清握手位；
        // 新服务无工作区 ⇒ 已绑定的工作区回到待绑定位重发。
        if msg.0.as_ref().map(|r| r.id()) != self.svc.as_ref().map(|r| r.id()) {
            self.svc = msg.0;
            self.watched_for = None;
            if let Some(path) = self.bound.take() {
                self.held = Some(path);
                self.pump_bind();
            }
        }
    }
}

impl Message<VmBindWorkspace> for MissiveVM {
    type Reply = ();
    async fn handle(
        &mut self,
        msg: VmBindWorkspace,
        _ctx: &mut Context<Self, Self::Reply>,
    ) -> Self::Reply {
        // 同值零动作（已绑定且无待应用）。
        if self.held.is_none() && self.bound.as_ref() == Some(&msg.0) {
            return;
        }
        self.held = Some(msg.0);
        self.pump_bind();
    }
}

impl Message<VmDebugOp> for MissiveVM {
    type Reply = ();
    async fn handle(
        &mut self,
        msg: VmDebugOp,
        _ctx: &mut Context<Self, Self::Reply>,
    ) -> Self::Reply {
        self.pump_op(msg.0).await;
    }
}

impl Message<VmRetry> for MissiveVM {
    type Reply = ();
    async fn handle(
        &mut self,
        _msg: VmRetry,
        _ctx: &mut Context<Self, Self::Reply>,
    ) -> Self::Reply {
        if self.held.is_some() {
            self.pump_bind();
        }
    }
}

/// 服务推送入口（`PushPort` 的接收半边）：镜像整体替换 + 发布新版。
impl Message<MissivesChanged> for MissiveVM {
    type Reply = ();
    async fn handle(
        &mut self,
        msg: MissivesChanged,
        _ctx: &mut Context<Self, Self::Reply>,
    ) -> Self::Reply {
        self.view = Some(msg.0);
        self.publish();
    }
}

impl Message<VmBeginForward> for MissiveVM {
    type Reply = ();
    async fn handle(
        &mut self,
        msg: VmBeginForward,
        _ctx: &mut Context<Self, Self::Reply>,
    ) -> Self::Reply {
        self.begin_forward(msg.0);
    }
}

impl Message<VmComplete> for MissiveVM {
    type Reply = ();
    async fn handle(
        &mut self,
        msg: VmComplete,
        _ctx: &mut Context<Self, Self::Reply>,
    ) -> Self::Reply {
        self.pump_complete(msg.0).await;
    }
}

impl Message<VmForwardAgents> for MissiveVM {
    type Reply = ();
    async fn handle(
        &mut self,
        msg: VmForwardAgents,
        _ctx: &mut Context<Self, Self::Reply>,
    ) -> Self::Reply {
        self.land_forward_agents(msg);
    }
}

impl Message<MissiveMsg> for MissiveVM {
    type Reply = ();
    async fn handle(
        &mut self,
        msg: MissiveMsg,
        _ctx: &mut Context<Self, Self::Reply>,
    ) -> Self::Reply {
        match msg {
            MissiveMsg::DialogFb(fb) => self.on_dialog_feedback(fb),
        }
    }
}

// ---------------- handle（GUI 侧唯一入口；零 kameo 类型外泄） ----------------

/// 物理宿主：惰性自持的 1-worker runtime（asset 同款先例）。
fn vm_runtime() -> &'static app_core::tokio::runtime::Runtime {
    static RT: OnceLock<app_core::tokio::runtime::Runtime> = OnceLock::new();
    RT.get_or_init(|| {
        app_core::tokio::runtime::Builder::new_multi_thread()
            .worker_threads(1)
            .enable_all()
            .thread_name("missive-vm")
            .build()
            .expect("missive-vm runtime")
    })
}

/// 域 handle（克隆廉价；装配期注入, 面板/宿主只经它读写）。
#[derive(Clone)]
pub struct MissiveDomain {
    vm: ActorRef<MissiveVM>,
    shared: Arc<Shared>,
}

impl MissiveDomain {
    /// 起域 actor（有界信箱 fail-fast；bootstrap 装载后调用, 服务句柄
    /// 从 manager 的实例槽读回后直注）。默认无转发依赖（测试包装）。
    pub fn spawn(service: Option<ActorRef<MissiveService>>) -> Self {
        Self::spawn_with_deps(service, MissiveVmDeps::default())
    }

    /// 起带转发依赖的域 actor（change `iterate-handoff-forward-dialog` D4：
    /// bin 装配 agent / sessions / outbox / dialog；测试按需注入）。
    pub fn spawn_with_deps(service: Option<ActorRef<MissiveService>>, deps: MissiveVmDeps) -> Self {
        let rt = vm_runtime();
        let _guard = rt.enter();
        let shared = Arc::new(Shared::default());
        let vm = MissiveVM::spawn_with_mailbox(
            (service, deps, shared.clone()),
            mailbox::bounded::<MissiveVM>(VM_MAILBOX_BOUND),
        );
        drop(_guard);
        Self { vm, shared }
    }

    /// 服务句柄换绑（实例重建路径; 同 id 幂等 no-op）。
    pub fn set_service(&self, service: Option<ActorRef<MissiveService>>) {
        let _ = self.send(VmSetService(service));
    }

    // ---- 快照读口（无锁; render 不等域计算） ----

    /// 当前版本化快照（None = 尚未发布过）。
    pub fn snapshot(&self) -> Option<Arc<MissiveVmSnapshot>> {
        self.shared.published.load_full()
    }

    /// 当前快照版本（wake 第一道门的比对键；未发布 = 0）。
    pub fn version(&self) -> u64 {
        self.snapshot().map_or(0, |s| s.version)
    }

    /// 服务镜像（面板读口）。
    pub fn view(&self) -> Option<MissiveSnapshot> {
        self.snapshot().and_then(|s| s.view.clone())
    }

    /// debug 最近回执（序号 + 结果；debug 视图按序号消费）。
    pub fn debug_result(&self) -> Option<(u64, OpResult)> {
        self.snapshot().and_then(|s| s.debug_result.clone())
    }

    /// 观测计数快照（薄观测口采样源）。
    pub fn counters(&self) -> MissiveCounters {
        self.shared.counters()
    }

    // ---- 命令出口（一切非只读意图入信箱; try_send = fail-fast） ----

    /// 绑定/切换工作区。返回 `false` = 投递即败（VM 信箱满 / actor 已停）
    /// —— 调用方不记状态, 域内自愈重试（旧 submit 失败纪律逐字）。
    pub fn bind_workspace(&self, workspace_dir: PathBuf) -> bool {
        // 同值去重（handle 侧）：已投递过同值 ⇒ 零动作（VM 内另有自愈
        // 重试，不需要 GUI 每拍重投）。投递失败不记 ⇒ 下拍重试（旧纪律）。
        {
            let last = self
                .shared
                .last_bind
                .lock()
                .expect("missive last_bind poisoned");
            if last.as_ref() == Some(&workspace_dir) {
                return true;
            }
        }
        self.shared.c_bind.fetch_add(1, Ordering::Relaxed);
        let ok = self.send(VmBindWorkspace(workspace_dir.clone()));
        if ok {
            *self
                .shared
                .last_bind
                .lock()
                .expect("missive last_bind poisoned") = Some(workspace_dir);
        }
        ok
    }

    /// debug 结构化操作（唯一书信写入口；本期只有 debug 消费）。
    pub fn debug_op(&self, op: ParsedRequest) -> bool {
        self.shared.c_op.fetch_add(1, Ordering::Relaxed);
        self.send(VmDebugOp(op))
    }

    /// 触发一次转发（面板 `转发` 入口；行为异步：查有效会话 → 弹框 →
    /// 回执确认后走流水线）。`false` = 投递即败（信箱满/已停）。
    pub fn begin_forward(&self, missive_id: i64) -> bool {
        self.send(VmBeginForward(missive_id))
    }

    /// 直接完成一封 `new` 书信（面板 `完成` 入口；change
    /// add-common-missive 2.3）。`false` = 投递即败（信箱满/已停）。
    pub fn complete(&self, missive_id: i64) -> bool {
        self.send(VmComplete(missive_id))
    }

    fn send<M>(&self, msg: M) -> bool
    where
        MissiveVM: Message<M, Reply = ()>,
        M: Send + Clone + 'static,
    {
        match self.vm.tell(msg).try_send() {
            Ok(()) => true,
            Err(_) => {
                // fail-fast 留痕（满即失败, 不背压等待）
                self.shared.c_failed.fetch_add(1, Ordering::Relaxed);
                app_core::log::warn!("missive vm mailbox full/stopped; command dropped");
                false
            }
        }
    }
}

#[cfg(test)]
mod tests;

impl app_core::contract::missive::MissiveVm for MissiveDomain {
    fn version(&self) -> u64 {
        MissiveDomain::version(self)
    }
    fn view(&self) -> Option<MissiveSnapshot> {
        MissiveDomain::view(self)
    }
    fn debug_result(&self) -> Option<(u64, OpResult)> {
        MissiveDomain::debug_result(self)
    }
    fn bind_workspace(&self, workspace_dir: PathBuf) -> bool {
        MissiveDomain::bind_workspace(self, workspace_dir)
    }
    fn debug_op(&self, op: app_core::contract::missive::ParsedRequest) -> bool {
        MissiveDomain::debug_op(self, op)
    }
    fn begin_forward(&self, missive_id: i64) -> bool {
        MissiveDomain::begin_forward(self, missive_id)
    }
    fn complete(&self, missive_id: i64) -> bool {
        MissiveDomain::complete(self, missive_id)
    }
}
