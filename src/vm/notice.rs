//! notice 域（change vm-view-restructure D3 A 案拆自原 `bus_health`：
//! 原名 = envelope-bus 采样遗名，总线死后名实俱亡）。
//!
//! 失败点名回显的**显示半边**——与采样快照零耦合（互不读写、消费方不同）：
//! - **入站**：`queue` 收 `(action_id, 文案)` 二元组（design D7：路由用
//!   前者、显示用后者），消费口 [`crate::vm::Domains::take_notices`]
//!   （app 泵拍取件 → 红条）；
//! - **显示位** `notice`：应用级红条（D6 "状态不归位、不走队列"——这是
//!   **状态**，由 View 经 notify 通道读；写入点照常 `cx.notify()`）。
//!
//! spec 锚（行为级，皆无 VM 名，拆分/改名零 spec 触碰）：
//! node-actions *Action failures surface as a named notice*、
//! service-config *naming the operation*（文案点名操作）。

/// notice 域 —— 失败点名回显（入站队列 + 红条显示位）。
#[derive(Default)]
pub struct NoticeVM {
    /// 失败 notice 入站队列 **(action_id, 文案)** 二元组 —— 路由用前者、
    /// 显示用后者 (design D7), 消费口 `Domains::take_notices`。
    pub queue: Vec<(Option<String>, String)>,
    /// 应用级红条显示位（`SidebarSnapshot.notice` 每帧折算，清于
    /// `on_open_landed`）。
    pub notice: Option<String>,
}
