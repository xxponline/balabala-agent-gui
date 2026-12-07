//! Launcher 的 view-model（change merge-workspace-domain T5 —— 取代已归档
//! D17「替代一（建 LauncherVM）……否决」，见 design.md T5 取代关系）。
//!
//! **纯状态、零 IO、不挂总线**：它先于 `ServiceLayer::bootstrap` 存在
//! （`main.rs` 只开 Launcher 窗，那时 VM root 还不存在），交棒即亡、无服务
//! 下属 —— 故 delta 成文「不挂总线、不享有任何豁免通道」。
//!
//! 纪律链：**view（`LauncherView::render`）→ 本 VM → 纯函数**。
//! - view 只读本 VM（渲染体内零 I/O，D17 的实际产出继续有效）；
//! - shell 区的内部壳层调纯函数（`launcher::model` / `launcher::history` /
//!   `launcher::store`），**结果作命令参数回灌**本 VM；
//! - 本 VM 零 gpui 句柄、零总线句柄 —— 模型区判据（D25 按句柄资格分区）。

use std::path::PathBuf;

/// Launcher 的 view-model：B 类数据显示副本 + 创建流状态。
///
/// 字段 `pub` 供 view 读（渲染/测试读口）；写一律走下方命令方法 ——
/// 对齐 spec「视图发起的一切服务交互 SHALL 以命令形式经由 view-model 转达」。
#[derive(Debug, Default)]
pub struct LauncherVM {
    /// 历史列表（most-recent-first）。
    ///
    /// 读侧所有权归 Launcher：构造前完成 legacy 播种（design D2），写侧
    /// （`commit_open` 的 push）仍归主窗 —— 两窗不共享状态，只交接 path。
    pub entries: Vec<PathBuf>,
    /// 就地错误文案（design D4：报错留在 Launcher，不退出）——
    /// 预检失败（目录不存在 / marker 损坏）与创建失败都落这里。
    pub error: Option<String>,
    /// 创建态：`precheck` 判 `CreateConfirm` 后挂起的目标目录。
    ///
    /// `confirm_create` 读它取对话框文案，`on_create_decision` 判决落定即清
    /// （take/clear 一次消费，不留陈旧态）。
    pub pending_create: Option<PathBuf>,
}

impl LauncherVM {
    /// 命令：历史列表回灌（shell 读盘结果作参数 —— D25"shell 调 IO、
    /// 结果作参数回灌"；本 VM 不碰磁盘）。
    pub fn set_entries(&mut self, entries: Vec<PathBuf>) {
        self.entries = entries;
    }

    /// 命令：复位就地错误（选定新路径前清上一次的错）。
    pub fn clear_error(&mut self) {
        self.error = None;
    }

    /// 命令：就地错误（预检失败 / 创建失败文案）。
    pub fn note_error(&mut self, msg: String) {
        self.error = Some(msg);
    }

    /// 命令：挂起创建（`precheck` 判 `CreateConfirm`）。
    pub fn note_pending_create(&mut self, path: PathBuf) {
        self.pending_create = Some(path);
    }

    /// 命令：判决落定，消费创建态（确认与否都清 —— 一次消费不留陈旧）。
    pub fn clear_pending_create(&mut self) {
        self.pending_create = None;
    }
}
