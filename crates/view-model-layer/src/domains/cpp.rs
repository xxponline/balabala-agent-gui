//! cpp 域（C++ 索引）：索引快照 + 搜索结果镜像 + ask 台账。

use std::collections::HashMap;

use cpp_language_service::SymbolHit as CppSymbolHit;
use cpp_language_service::contract::{
    IndexSnapshot as CppIndexSnapshot, KIND_CPP_INDEX_CHANGED, KIND_CPP_SEARCH_REPLY,
    SearchHits as CppSearchHits,
};
use service_manager::{Corr, Envelope};

/// cpp 域五件套（原 `ServiceLayer` 字段逐字搬家，task 1.2）。
#[derive(Default)]
pub struct CppVM {
    /// cpp watch 握手已发出（lua 同款 loading 规避时序；一次性守卫）。
    pub cpp_watch_sent: bool,
    /// cpp 索引快照镜像（`cpp.index_changed` 推送落点；CppIndexView 与
    /// clangd 配置面板的渲染源——服务拥有状态, GUI 只读镜像）。
    pub cpp_view: Option<CppIndexSnapshot>,
    /// cpp 搜索结果镜像: (回显 query, 命中)——陈旧回执不覆盖当前查询。
    pub cpp_hits: Option<(String, Vec<CppSymbolHit>)>,
    /// cpp search ask 台账: corr -> query（**独立于 lua** — 两会话互不
    /// 清账, 各自按 corr 配对丢陈旧）。
    pub pending_cpp_search: HashMap<Corr, String>,
}

impl CppVM {
    /// 本域入站分发（task 1.3）：索引快照镜像 + 搜索回执（陈旧丢弃，
    /// lua 同款）。`notices` 不用。
    pub fn on_event(&mut self, env: &Envelope, _notices: &mut Vec<(Option<String>, String)>) {
        match env.kind {
            KIND_CPP_INDEX_CHANGED => {
                if let Ok(snap) = env.downcast::<CppIndexSnapshot>() {
                    self.cpp_view = Some(snap.clone());
                }
            }
            KIND_CPP_SEARCH_REPLY => {
                if let (Some(corr), Ok(hits)) = (env.corr, env.downcast::<CppSearchHits>()) {
                    // 仅当 corr 仍在本域台账才落镜像 — 陈旧回执直接丢
                    // (query 回显 + corr 双保险, lua 同款)。
                    if self.pending_cpp_search.remove(&corr).is_some() {
                        self.cpp_hits = Some((hits.query.clone(), hits.hits.clone()));
                    }
                }
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod ledger_tests {
    //! task 4.1 断言下移: cpp 台账 VM 级钉 (lua 同款, **独立台账** ——
    //! 两会话互不清账, design D21"不拆"的反证面: 拆了才要跨实体对齐)。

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

    /// cpp 搜索回执按 corr 配对; 未入账陈旧件静默丢。
    #[test]
    fn cpp_search_pairing_and_stale_drop() {
        let mut vm = CppVM::default();
        vm.pending_cpp_search.insert(Corr(11), "Widget".into());
        let mut n = Vec::new();
        vm.on_event(
            &reply(
                Corr(9),
                KIND_CPP_SEARCH_REPLY,
                CppSearchHits { query: "stale".into(), hits: Vec::new() },
            ),
            &mut n,
        );
        assert!(vm.cpp_hits.is_none(), "陈旧不落");
        vm.on_event(
            &reply(
                Corr(11),
                KIND_CPP_SEARCH_REPLY,
                CppSearchHits { query: "Widget".into(), hits: Vec::new() },
            ),
            &mut n,
        );
        assert_eq!(vm.cpp_hits.as_ref().map(|(q, _)| q.as_str()), Some("Widget"));
        assert!(vm.pending_cpp_search.is_empty());
    }

    /// lua/cpp 台账互不干扰: 同一 Corr 号在两域各自独立配对。
    #[test]
    fn ledgers_are_independent_across_domains() {
        let mut cpp = CppVM::default();
        let mut lua = crate::domains::lua::LuaVM::default();
        cpp.pending_cpp_search.insert(Corr(1), "c".into());
        lua.pending_search.insert(Corr(1), "l".into());
        let mut n = Vec::new();
        cpp.on_event(
            &reply(
                Corr(1),
                KIND_CPP_SEARCH_REPLY,
                CppSearchHits { query: "c".into(), hits: Vec::new() },
            ),
            &mut n,
        );
        // lua 的 corr(1) 未被 cpp 消费 —— 仍在其台账
        assert!(lua.pending_search.contains_key(&Corr(1)), "台账按域隔离");
        assert!(cpp.cpp_hits.is_some());
        assert!(lua.lua_hits.is_none());
    }
}
