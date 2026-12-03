//! asset 域（右槽资产树）：树镜像 + watch 握手守卫。

use asset_service::contract::{
    KIND_TREE_CHANGED as KIND_ASSET_CHANGED, TreeChanged as AstTreeChanged,
    TreeSnapshot as AstTreeSnapshot,
};
use service_manager::Envelope;

/// asset 域五件套（原 `ServiceLayer` 字段逐字搬家，task 1.2）。
#[derive(Default)]
pub struct AssetVM {
    /// **资产视图镜像**（change asset-service task 4.2）：`asset.tree_changed`
    /// 快照 —— `AssetOverview` 的渲染源（服务拥有状态, GUI 只读镜像, 同构
    /// solution 的 `tree_view`）。
    pub asset_view: Option<AstTreeSnapshot>,
    /// asset watch 握手已发出（同 agent/solution 的 loading 规避时序；
    /// 缺它则服务 `emit` 无订阅者 ⇒ 镜像永不更新 —— change asset-service 4.3）。
    pub asset_watch_sent: bool,
}

impl AssetVM {
    /// 本域入站分发（task 1.3）：资产树快照镜像。本域无失败面，
    /// `notices` 不用（签名与各域对齐）。
    pub fn on_event(&mut self, env: &Envelope, _notices: &mut Vec<(Option<String>, String)>) {
        if env.kind == KIND_ASSET_CHANGED
            && let Ok(changed) = env.downcast::<AstTreeChanged>()
        {
            self.asset_view = Some(changed.0.clone());
        }
    }
}
