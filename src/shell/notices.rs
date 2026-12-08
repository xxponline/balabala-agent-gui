//! 失败 notice 小件 (change `retire-router-vml` D5 归位: 自
//! `view-model-layer::push_notice` 沉淀 shell helper —— merge 终局注记
//! "共享小件沉淀 shell, 不复活层")。

/// 一条失败提示：`(路由键, 文案)`。路由键可空（点名操作时非空）。
pub type Notice = (Option<String>, String);

/// 入失败 notice 队列 (design D7: 路由键 = action_id, 文案只显示)。
///
/// **自由函数而非域方法**：队列本体 = `BusHealthVM.queue`。
pub fn push_notice(notices: &mut Vec<Notice>, action: Option<&str>, text: String) {
    notices.push((action.map(str::to_string), text));
}
