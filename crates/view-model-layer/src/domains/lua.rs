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
    /// ROUTE_ERROR 试配臂 (design D29): 搜索失败**静默** —— spec:
    /// no error is shown; 空列表由视图按"无回执"呈现 (design D3)。
    pub fn note_route_error(&mut self, corr: Option<Corr>, _msg: &str) -> crate::RouteErr {
        let Some(c) = corr else {
            return crate::RouteErr::Unclaimed;
        };
        if self.pending_search.remove(&c).is_some() {
            return crate::RouteErr::Claimed(None);
        }
        crate::RouteErr::Unclaimed
    }

}

#[cfg(test)]
mod ledger_tests {
    //! task 4.1 断言下移: lua 台账的 VM 级钉 (无窗、无总线, 合成信封)。
    //! 主 crate `debug::lua_index_tests` 保留其壳层位 (宿主缝 + 渲染),
    //! 台账语义以本批为权威源。

    use super::*;
    use service_manager::{Address, InstanceId, Payload, Route, ServiceName};

    fn reply<T: 'static + Send + Sync>(corr: Corr, kind: &'static str, payload: T) -> Envelope {
        Envelope::new(
            Route::Service(ServiceName::from("gui")),
            Address::instance(InstanceId(9)),
            kind,
            Payload::new(payload),
        )
        .with_corr(corr)
    }

    fn hits(query: &str) -> SearchHits {
        SearchHits { query: query.to_string(), hits: Vec::new() }
    }

    /// corr 配对: 在途回执落镜像并销账; 同 corr 重放不再落 (双保险 1)。
    #[test]
    fn search_reply_pairs_by_corr_and_single_lands() {
        let mut vm = LuaVM::default();
        vm.pending_search.insert(Corr(1), "foo".into());
        let mut n = Vec::new();
        vm.on_event(&reply(Corr(1), KIND_LUA_SEARCH_REPLY, hits("foo")), &mut n);
        assert_eq!(vm.lua_hits.as_ref().map(|(q, _)| q.as_str()), Some("foo"));
        assert!(vm.pending_search.is_empty(), "落账即销");
        vm.on_event(&reply(Corr(1), KIND_LUA_SEARCH_REPLY, hits("foo")), &mut n);
        assert_eq!(n.len(), 0, "本域失败静默");
    }

    /// 陈旧丢弃: 未入账 corr (被新 submit 覆盖/迟到旧件) → 不碰镜像
    /// 不进 notice (spec: 陈旧回执不覆盖当前查询, no error is shown)。
    #[test]
    fn stale_reply_is_swallowed() {
        let mut vm = LuaVM::default();
        vm.pending_search.insert(Corr(2), "bar".into());
        let mut n = Vec::new();
        vm.on_event(&reply(Corr(1), KIND_LUA_SEARCH_REPLY, hits("old")), &mut n);
        assert!(vm.lua_hits.is_none(), "陈旧件不落镜像");
        assert!(vm.pending_search.contains_key(&Corr(2)), "在途台账不动");
        assert!(n.is_empty());
    }

    /// 索引快照镜像: index_changed 整包替换 (推送自带全量, 无合并逻辑)。
    #[test]
    fn index_changed_replaces_mirror() {
        let mut vm = LuaVM::default();
        let snap = IndexSnapshot {
            status: lua_language_service::IndexStatus {
                roots: vec![std::path::PathBuf::from("/l")],
                file_count: 3,
                elapsed_ms: Some(7),
                phase: lua_language_service::IndexPhase::Idle,
                error: None,
            },
            diagnostics: std::sync::Arc::from(Vec::new().into_boxed_slice()),
        };
        let mut n = Vec::new();
        vm.on_event(
            &reply(Corr(5), KIND_LUA_INDEX_CHANGED, snap.clone()),
            &mut n,
        );
        assert_eq!(vm.lua_view.as_ref(), Some(&snap));
    }
}
