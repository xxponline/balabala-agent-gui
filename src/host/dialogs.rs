//! 原生对话框门控 (change `no-native-dialogs-in-tests`, design D1/D2)。
//!
//! rfd 胶水**只住本模块**: 生产实现 `#[cfg(not(test))]`, 测试实现 no-op ——
//! 测试构建的任何可达路径不弹原生框、不阻塞等待对话框输入 (spec
//! `test-hermeticity` req1)。测试实现的返回语义: 确认 = 用户取消 (`false`),
//! 选择器 = 取消 (`None`), 致命框 = 静默 (观测面走 `open_failure`) ——
//! 与各决策执行体的"取消零副作用"语义对齐, 既有测试观测面零变化。
//!
//! 新增 rfd 调用必须经这里; 源码守卫 `tests/native_dialog_guards.rs` 按
//! "全仓 `rfd::` 只出现在本模块" 的 grep 口径兜底 (spec req2)。
// rfd-gate: prod-only

use std::path::PathBuf;

/// 确认框级别 (映射 rfd `MessageLevel`; 测试实现不关心)。
#[derive(Clone, Copy, Debug)]
pub enum ConfirmLevel {
    /// 询问型 (创建确认)。
    Info,
    /// 警告型 (中断确认)。
    Warning,
}

/// 是/否确认框: 生产 = 原生 NSAlert 等用户; 测试 = 立即回 `false`
/// (= 取消 —— 决策执行体走取消分支, 零副作用)。
#[cfg(not(test))]
pub async fn ask_confirm(title: &str, desc: &str, level: ConfirmLevel) -> bool {
    let answer = rfd::AsyncMessageDialog::new()
        .set_title(title)
        .set_description(desc)
        .set_level(match level {
            ConfirmLevel::Info => rfd::MessageLevel::Info,
            ConfirmLevel::Warning => rfd::MessageLevel::Warning,
        })
        .set_buttons(rfd::MessageButtons::YesNo)
        .show()
        .await;
    matches!(answer, rfd::MessageDialogResult::Yes)
}

/// 测试实现: 不碰 rfd, 计探针后立即回"取消"。
#[cfg(test)]
pub async fn ask_confirm(_title: &str, _desc: &str, _level: ConfirmLevel) -> bool {
    probe::hit();
    false
}

/// 文件夹选择: 生产 = 原生 picker; 测试 = `None` (= 用户取消, 既有
/// "取消 = 什么都不发生" 语义复用)。
#[cfg(not(test))]
pub async fn pick_folder() -> Option<PathBuf> {
    let handle = rfd::AsyncFileDialog::new().pick_folder().await?;
    Some(handle.path().to_path_buf())
}

#[cfg(test)]
pub async fn pick_folder() -> Option<PathBuf> {
    probe::hit();
    None
}

/// 文件选择 (change add-global-settings 3.1, General 面板 Browse): 生产 =
/// 原生 picker; 测试 = `None` (= 用户取消 —— 面板字段不动, spec:
/// Canceling the picker changes nothing)。rfd 胶水只住本门控 (grep 口径同上)。
#[cfg(not(test))]
pub async fn pick_file() -> Option<PathBuf> {
    let handle = rfd::AsyncFileDialog::new().pick_file().await?;
    Some(handle.path().to_path_buf())
}

#[cfg(test)]
pub async fn pick_file() -> Option<PathBuf> {
    probe::hit();
    None
}

/// 致命错误框 + 退出 (启动/打开失败的收场)。测试构建 **no-op**: 测试经
/// `open_failure` 观测面断言 (headless 弹框会挂死测试, 见 `surface_fatal`
/// 历史注释), 且绝不 `exit` —— 那会杀掉测试 runner。
#[cfg(not(test))]
pub fn fatal_and_exit(title: &str, desc: &str) {
    rfd::MessageDialog::new()
        .set_title(title)
        .set_description(desc)
        .set_level(rfd::MessageLevel::Error)
        .show();
    std::process::exit(1);
}

#[cfg(test)]
pub fn fatal_and_exit(_title: &str, _desc: &str) {
    probe::hit();
}

/// 测试探针 (仅测试构建存在): 记录门控外壳被走到的次数, 供回归测试断言
/// "确认分支确实经过门控、且只经过一次"。thread_local —— 每个测试线程
/// 各自计数, 并行测试互不污染; 门控任务与测试同线程执行。
#[cfg(test)]
pub mod probe {
    thread_local! {
        static HITS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    }

    /// 记一次命中。
    pub fn hit() {
        HITS.with(|h| h.set(h.get() + 1));
    }

    /// 取走并清零 (测试断言用)。
    pub fn take() -> usize {
        HITS.with(|h| h.replace(0))
    }
}

#[cfg(test)]
mod tests {
    //! 门控测试构建语义 (change add-global-settings 3.1 验收):
    //! `pick_file` 测试构建立即回 `None` (= 用户取消), 不弹原生框 ——
    //! 面板 Browse 取消时字段不动的前置保证。

    /// 测试构建的 `pick_file` 回 `None` (= 取消)。
    #[test]
    fn pick_file_is_none_in_tests() {
        let got = futures::executor::block_on(super::pick_file());
        assert!(got.is_none(), "测试构建 pick_file 必须回 None (= 取消)");
        assert!(super::probe::take() > 0, "门控外壳被走到");
    }
}
