//! lua 域（Lua 索引）：索引快照 + 搜索结果镜像 + ask 台账。

use std::collections::HashMap;

use lua_language_service::SymbolHit;
use lua_language_service::contract::{
    IndexSnapshot, KIND_LUA_INDEX_CHANGED, KIND_LUA_SEARCH_REPLY, SearchHits,
};
use service_manager::{Corr, Envelope};

/// lua 域五件套（原 `ServiceLayer` 字段逐字搬家，task 1.2）。
#[derive(Default)]
pub struct LuaVM {
    /// lua watch 握手已发出（同 agent/solution/asset 的 loading 规避
    /// 时序——刚 load 的实例仍 loading, tell 会被 fail-fast 拒, 由 pump
    /// 见 Available 事件时补发; change task 2.2）。
    pub lua_watch_sent: bool,
    /// lua 索引快照镜像（`lua.index_changed` 推送落点；LuaIndexView 的
    /// 渲染源——服务拥有状态, GUI 只读镜像, 同构 `asset_view`）。
    pub lua_view: Option<IndexSnapshot>,
    /// lua 搜索结果镜像: (回显 query, 命中)——视图按当前输入比对新鲜度,
    /// 不符即显空（spec: 陈旧回执不覆盖当前查询）。
    pub lua_hits: Option<(String, Vec<SymbolHit>)>,
    /// search ask 台账: corr -> query（新 submit 覆盖清理；回执/失败按
    /// corr 配对, 未入账 = 陈旧 → 静默, spec: no error is shown）。
    pub pending_search: HashMap<Corr, String>,
}

impl LuaVM {
    /// 本域入站分发（task 1.3）：索引快照镜像 + 搜索回执（陈旧丢弃）。
    /// 本域失败静默（spec: no error is shown），`notices` 不用。
    pub fn on_event(&mut self, env: &Envelope, _notices: &mut Vec<(Option<String>, String)>) {
        match env.kind {
            KIND_LUA_INDEX_CHANGED => {
                if let Ok(snap) = env.downcast::<IndexSnapshot>() {
                    self.lua_view = Some(snap.clone());
                }
            }
            KIND_LUA_SEARCH_REPLY => {
                if let (Some(corr), Ok(hits)) = (env.corr, env.downcast::<SearchHits>()) {
                    // 仅当 corr 仍在台账 (未被新 submit 覆盖) 才落镜像——
                    // 陈旧回执直接丢 (design D3: query 回显 + corr 双保险)。
                    if self.pending_search.remove(&corr).is_some() {
                        self.lua_hits = Some((hits.query.clone(), hits.hits.clone()));
                    }
                }
            }
            _ => {}
        }
    }
}
