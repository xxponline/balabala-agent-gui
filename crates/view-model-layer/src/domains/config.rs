//! config 域（service-config 面板 ask 通道）。

use std::collections::HashMap;

use service_manager::Corr;

/// config 域（原 `ServiceLayer` 字段逐字搬家，task 1.2）。
#[derive(Default)]
pub struct ConfigVM {
    /// 已发配置台账: corr -> 标签（service-config design D5: 面板配置 ask
    /// 的回执/route_error 配对 — 与控制台账**分域**: 载荷形状不同,
    /// 回执 kind 归各服务契约, 按 corr 配对即可）。
    pub pending_config: HashMap<Corr, &'static str>,
}

impl ConfigVM {
    /// ROUTE_ERROR 试配臂 (design D29): 配置 ask 的路由失败点名操作。
    pub fn note_route_error(&mut self, corr: Option<Corr>, msg: &str) -> crate::RouteErr {
        let Some(c) = corr else {
            return crate::RouteErr::Unclaimed;
        };
        if let Some(label) = self.pending_config.remove(&c) {
            return crate::RouteErr::Claimed(Some((None, format!("{label}失败: {msg}"))));
        }
        crate::RouteErr::Unclaimed
    }
}
