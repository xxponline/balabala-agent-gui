//! `lua` 域契约（阶段 A：数据与端口 trait 迁 `app_core::contract::lua`；
//! 本模块保留 app_core::kameo 内部消息/订阅握手与既有路径 re-export）。

use std::sync::Arc;

pub use app_core::contract::lua::*;

/// 视图订阅握手（tell；单订阅者推口）。
pub struct WatchReq {
    /// 订阅者推口（命名 trait 端口 `Arc<dyn LuaEvents>`）。
    pub vm: Arc<dyn LuaEvents>,
}

/// 读当前索引快照（ask，冷启动补读/测试观测）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GetState;
