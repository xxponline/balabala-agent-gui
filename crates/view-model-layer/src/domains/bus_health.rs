//! bus_health 域（总线健康采样，design D14）。

/// bus_health 域（task 1.2 只补建实体；采样与脏门在 task 2.5）。
///
/// 迁入计划（task 2.5）：每拍泵采样 `{pending, listener_backlog, states}`
/// 成 VM 状态并**加脏门**（值未变不 notify —— notify 的同轮去重只吃同拍
/// 重复，不吃跨拍）；`threads_pipeline` 的 transport 直读改读注入句柄。
/// 现存的 `states` / `events_seen` 两字段暂留 `ViewModelRoot` 传输层
/// （外部测试直读面零改动），随 2.5 一并归位。
#[derive(Default)]
pub struct BusHealthVM {
    /// 失败 notice 入站队列 (task 3.8 自 `ViewModelRoot.notices` 归位:
    /// 根级注释预留的落点)。**(action_id, 文案)** 二元组 —— 路由用前者、
    /// 显示用后者 (design D7), 消费口 `ServiceLayer::take_notices`。
    pub queue: Vec<(Option<String>, String)>,
    /// 应用级红条显示位 (task 3.8 自 `TerminalApp.notice` 归位:
    /// D6 "状态不归位、不走队列" —— 这是**状态**, 由 View 经 notify
    /// 通道读; 写入点照常 cx.notify(), 不新增第三驱动者)。
    pub notice: Option<String>,
}
