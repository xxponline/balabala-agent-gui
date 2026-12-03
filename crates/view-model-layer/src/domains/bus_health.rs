//! bus_health 域（总线健康采样，design D14）。

/// bus_health 域（task 1.2 只补建实体；采样与脏门在 task 2.5）。
///
/// 迁入计划（task 2.5）：每拍泵采样 `{pending, listener_backlog, states}`
/// 成 VM 状态并**加脏门**（值未变不 notify —— notify 的同轮去重只吃同拍
/// 重复，不吃跨拍）；`threads_pipeline` 的 transport 直读改读注入句柄。
/// 现存的 `states` / `events_seen` 两字段暂留 `ViewModelRoot` 传输层
/// （外部测试直读面零改动），随 2.5 一并归位。
#[derive(Default)]
pub struct BusHealthVM {}
