//! missive 域（书信）：视图镜像 + 工作区绑定 + debug 结构化调用台账。

use std::path::PathBuf;

use missive_service::contract::{
    KIND_CHANGED as KIND_MISSIVE_CHANGED, KIND_OP_REPLY as KIND_MISSIVE_REPLY, MissiveSnapshot,
    MissivesChanged, OpResult as MissiveOpResult,
};
use service_manager::{Corr, Envelope};

/// missive 域五件套（原 `ServiceLayer` 字段逐字搬家，task 1.2）。
///
/// **不按"列表 vs debug 视图"拆**（design D21 修正，2026-12-02）：
/// `pending_missive_debug` / `_debug_seq` / `_debug_result` 记的是书信域
/// 一次 op 的在途与回执，与 `missive_view` 同一实例、同一条
/// "未绑定 → NoWorkspace" 不变量链；读者集合不相交不是拆分理由。
#[derive(Default)]
pub struct MissiveVM {
    /// 书信 watch 握手已发出（lua/cpp 同款 loading 规避时序）。
    pub missive_watch_sent: bool,
    /// 书信视图镜像（`missive.changed` 落点；`MissivesPanel` 唯一渲染源）。
    pub missive_view: Option<MissiveSnapshot>,
    /// 已绑定到服务的工作区（同值不再重复发；成功才记 ⇒ 服务未就绪时
    /// 下个 pump 自愈重试）。
    pub missive_workspace: Option<PathBuf>,
    /// debug 结构化调用台账：在途 corr（回执/route error 配对到 debug 结果）。
    pub pending_missive_debug: Option<Corr>,
    /// debug 结构化调用的最近回执（序号 + 结果）—— 视图按序号消费。
    pub missive_debug_result: Option<(u64, MissiveOpResult)>,
    /// debug 回执序号（每次落地 +1）。
    pub missive_debug_seq: u64,
}

impl MissiveVM {
    /// 本域入站分发（task 1.3）：视图镜像 + debug 结构化回执（按在途
    /// corr 配对，其它来源静默丢弃——本期书信面板只读）。`notices` 不用。
    pub fn on_event(&mut self, env: &Envelope, _notices: &mut Vec<(Option<String>, String)>) {
        match env.kind {
            KIND_MISSIVE_CHANGED => {
                if let Ok(changed) = env.downcast::<MissivesChanged>() {
                    self.missive_view = Some(changed.0.clone());
                }
            }
            KIND_MISSIVE_REPLY => {
                // 只有 debug 视图发起的 ask 会入账；其它来源的回执静默
                // 丢弃（本期书信面板只读）。
                if env.corr.is_some() && env.corr == self.pending_missive_debug {
                    self.pending_missive_debug = None;
                    if let Ok(result) = env.downcast::<MissiveOpResult>() {
                        self.missive_debug_seq += 1;
                        self.missive_debug_result =
                            Some((self.missive_debug_seq, result.clone()));
                    }
                }
            }
            _ => {}
        }
    }
}
