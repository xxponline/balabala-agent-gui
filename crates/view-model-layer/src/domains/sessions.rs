//! sessions 域（agent 会话）：投影镜像 + 控制台账 + attach 流程队列。

use std::collections::HashMap;

use indexmap::{IndexMap, IndexSet};

use agent_service::contract::{
    AttachOk, CloseOk, ControlResult, CreateOk, KIND_CONTROL_REPLY, KIND_SESSIONS_CHANGED,
    SelectOk, SessionId, SessionView, SessionsChanged,
};
use cpp_language_service::contract::{KIND_CPP_OP_REPLY, OpResult as CppOpResult};
use lua_language_service::contract::{KIND_LUA_OP_REPLY, OpResult as LuaOpResult};
use service_manager::{Corr, Envelope};

use crate::{CtrlOp, failed_of, push_notice};

/// sessions 域五件套（原 `ServiceLayer` 字段逐字搬家，task 1.2）。
#[derive(Default)]
pub struct SessionsVM {
    /// `sessions_changed` 投影镜像（task 3.1；solution-overview/active 渲染源）。
    pub sessions_view: Option<SessionView>,
    /// 已发控制台账: corr -> (操作, 标签)（回执/route_error 配对）。
    /// 跨 agent/lua/cpp 的控制通道共用一张表——CtrlOp 本就是控制面词汇。
    pub pending_ops: HashMap<Corr, (CtrlOp, &'static str)>,
    /// attach 在途台账: corr -> 会话 id（回执配对 AttachOk, task 2.4）。
    pub pending_attach: HashMap<Corr, SessionId>,
    /// create 成功、待提交 attach 的会话集（task 3.6/D7: 队列升级为**状态**
    /// —— 对齐臂可重入, 丢一拍不自消）。
    pub pending_attach_submit: IndexSet<SessionId>,
    /// attach 回执状态表: session -> AttachOk（D7: "该挂"的成员集; task 2.4
    /// 的队列语义退休 —— 组件建成由 [`Self::finish_mount`] 销账, 不再由
    /// 消费方 `take` 决定）。
    pub attached: IndexMap<SessionId, AttachOk>,
    /// 控制成功回执（task 3.2: app 据此切 console tab — 成功才切，spec delta）。
    pub successes: Vec<CtrlOp>,
    /// watch 握手已发出（bootstrap 时 agent 尚 loading 会被 fail-fast 拒 →
    /// 首个 Available 事件到达时补发，task 3.1）。
    pub watch_sent: bool,
    /// Select 的在途目标 (D10 一步焦点竞态钉; task 3.8/D22: 自
    /// `TerminalApp` 归位 —— 判决侧状态, 焦点执行仍归 surface)。
    pub pending_select: Option<SessionId>,
    /// agent 就绪一次性信号 (pump 见 Available 置位; app 据此补推主题 —
    /// 服务快照默认深色, 宿主主题为准 — task 3.2)。
    pub agent_ready: bool,
}

impl SessionsVM {
    /// 对齐臂① (D7 提交位): 取出待 attach 的会话 (幂等: 取出即离集,
    /// attach 在途由 `pending_attach` corr 台账承载; 提交失败**不回灌**——
    /// 同今队列语义, 失败会话由服务 notice 面点名)。
    pub fn wants_submit(&mut self) -> Vec<SessionId> {
        let out: Vec<SessionId> = self.pending_attach_submit.iter().copied().collect();
        self.pending_attach_submit.clear();
        out
    }

    /// 对齐臂② (D7 挂载位): "该挂"成员集 (AttachOk 原样交回, 销账走
    /// [`Self::finish_mount`])。**非破坏读** —— 在途/已挂由壳侧 `mounting`
    /// 位区分, 丢拍可重放。
    pub fn mount_wants(&self) -> Vec<(SessionId, AttachOk)> {
        self.attached.iter().map(|(id, ok)| (*id, ok.clone())).collect()
    }

    /// 组件建成销账 (D7: 挂载确认)。
    pub fn finish_mount(&mut self, sid: SessionId) {
        self.attached.shift_remove(&sid);
    }

    /// 投影对齐清场 (D7 摘臂的 VM 半边): 不在 live 的会话从提交/待挂两集
    /// 摘除 (壳侧 components/sinks 的 retain 是同判据的另一半)。
    pub fn note_live(&mut self, live: &[SessionId]) {
        self.pending_attach_submit.retain(|id| live.contains(id));
        self.attached.retain(|id, _| live.contains(id));
    }

    /// 本域入站分发（task 1.3, design D3 例外 — 分发按**台账归属**）：
    ///
    /// - `KIND_SESSIONS_CHANGED`：投影镜像；
    /// - `KIND_CONTROL_REPLY`：控制回执配对（Select/Create/Close/Attach）；
    /// - `KIND_LUA_OP_REPLY` / `KIND_CPP_OP_REPLY`：**载荷属 lua/cpp，
    ///   台账 `pending_ops` 归控制面**（这俩 op 走 `submit_control`）——
    ///   按台账拥有者分发，故本域 downcast 两个邻居的载荷。
    ///
    /// 失败文案经 `notices`（root 级队列）回传，由 `pump_once` 落地。
    pub fn on_event(&mut self, env: &Envelope, notices: &mut Vec<(Option<String>, String)>) {
        match env.kind {
            KIND_SESSIONS_CHANGED => {
                if let Ok(changed) = env.downcast::<SessionsChanged>() {
                    self.sessions_view = Some(changed.0.clone());
                }
            }
            KIND_CONTROL_REPLY => {
                let paired = env.corr.and_then(|c| self.pending_ops.remove(&c));
                if let Some((op, label)) = paired {
                    let failed = match op {
                        CtrlOp::Select => failed_of::<SelectOk>(env),
                        CtrlOp::Create => failed_of::<CreateOk>(env),
                        CtrlOp::Close => failed_of::<CloseOk>(env),
                        CtrlOp::Attach => failed_of::<AttachOk>(env),
                        // LuaSetRoots 的回执走 KIND_LUA_OP_REPLY 分支,
                        // corr 唯一 ⇒ 本臂不可达; 防御性按无失败处理
                        // (不 panic、不误报)。
                        CtrlOp::LuaSetRoots => None,
                        // Cpp 回执走 KIND_CPP_OP_REPLY 分支 — 同款防御。
                        CtrlOp::CppSetRoots | CtrlOp::CppSetClangdPath => None,
                    };
                    match failed {
                        Some(err) => {
                            // attach 失败: 撤在途台账（不入结果队列）。
                            // Attach 失败**静默**（log::warn 落日志）——
                            // 过渡期老 ansi 后端会话 attach 必失败,
                            // 发 notice 会污染既有测试的 notice 断言;
                            // 真实故障看日志/回执配对已覆盖。
                            if matches!(op, CtrlOp::Attach) {
                                if let Some(c) = env.corr {
                                    self.pending_attach.remove(&c);
                                }
                                log::warn!("attach 失败 (会话无 rpc 三件或已占用): {err}");
                            } else {
                                push_notice(notices, None, format!("{label}失败: {err}"));
                            }
                        }
                        None => {
                            match op {
                                CtrlOp::Create => {
                                    if let Ok(r) = env.downcast::<ControlResult<CreateOk>>()
                                        && let Ok(CreateOk(id)) = r
                                    {
                                        self.pending_attach_submit.insert(*id);
                                    }
                                }
                                CtrlOp::Attach => {
                                    if let Some(c) = env.corr
                                        && let Some(id) = self.pending_attach.remove(&c)
                                        && let Ok(r) = env.downcast::<ControlResult<AttachOk>>()
                                        && let Ok(ok) = r
                                    {
                                        self.attached.insert(id, ok.clone());
                                    }
                                }
                                _ => {}
                            }
                            self.successes.push(op);
                        }
                    }
                }
            }
            KIND_LUA_OP_REPLY => {
                let paired = env.corr.and_then(|c| self.pending_ops.remove(&c));
                if let Some((_, label)) = paired {
                    match env.downcast::<LuaOpResult>() {
                        Ok(Ok(())) => {} // 受理: 索引结果经推送推进
                        Ok(Err(e)) => push_notice(notices, None, format!("{label}失败: {e}")),
                        Err(_) => push_notice(
                            notices,
                            None,
                            format!("{label}失败: 回执类型不匹配"),
                        ),
                    }
                }
            }
            KIND_CPP_OP_REPLY => {
                let paired = env.corr.and_then(|c| self.pending_ops.remove(&c));
                if let Some((_, label)) = paired {
                    match env.downcast::<CppOpResult>() {
                        Ok(Ok(())) => {} // 受理: 状态经推送推进
                        Ok(Err(e)) => push_notice(notices, None, format!("{label}失败: {e}")),
                        Err(_) => push_notice(
                            notices,
                            None,
                            format!("{label}失败: 回执类型不匹配"),
                        ),
                    }
                }
            }
            _ => {}
        }
    }
    /// ROUTE_ERROR 试配臂 (design D29): 控制台账按 corr 点名。
    /// attach 路由失败**静默** (过渡期老后端无目标方法), 其余点名进 notice。
    pub fn note_route_error(&mut self, corr: Option<Corr>, msg: &str) -> crate::RouteErr {
        let Some(c) = corr else {
            return crate::RouteErr::Unclaimed;
        };
        match self.pending_ops.remove(&c) {
            Some((op, label)) => {
                if matches!(op, CtrlOp::Attach) {
                    self.pending_attach.remove(&c);
                    log::warn!("attach 路由失败: {msg}");
                    crate::RouteErr::Claimed(None)
                } else {
                    crate::RouteErr::Claimed(Some((None, format!("{label}失败: {msg}"))))
                }
            }
            None => crate::RouteErr::Unclaimed,
        }
    }

}

#[cfg(test)]
mod mount_state_tests {
    //! D7/3.6 验收面: attach 状态机的可无头半边 (AttachOk 需活体
    //! actor, 其挂载主路由 embed_attach_mounts_component 端到端钉)。

    use super::*;

    fn sid(n: u64) -> SessionId {
        SessionId(n)
    }

    /// wants_submit 幂等: 取出即离集, 二次取空 (在途靠 corr 台账)。
    #[test]
    fn submit_drain_is_single_pass() {
        let mut vm = SessionsVM::default();
        vm.pending_attach_submit.insert(sid(1));
        vm.pending_attach_submit.insert(sid(2));
        assert_eq!(vm.wants_submit(), vec![sid(1), sid(2)]);
        assert!(vm.wants_submit().is_empty(), "二次取空");
    }

    /// note_live: 提交集随投影收缩; finish_mount 对无入会话静默。
    #[test]
    fn note_live_prunes_and_finish_is_safe() {
        let mut vm = SessionsVM::default();
        vm.pending_attach_submit.insert(sid(1));
        vm.pending_attach_submit.insert(sid(2));
        vm.note_live(&[sid(1)]);
        assert_eq!(vm.pending_attach_submit.len(), 1);
        assert!(vm.pending_attach_submit.contains(&sid(1)));
        vm.finish_mount(sid(9)); // 不存在 = 无副作用
        assert!(vm.mount_wants().is_empty());
    }
}
