//! OS 集成小工具（视图层共享，无 gpui 依赖）。
//!
//! change `add-node-path-actions` design D3：资产树与 workspace-overview
//! 的「在 Finder 显示」共用这一处 `open -R`（非 macOS no-op）。

use std::path::Path;

/// 在系统文件管理器中定位该项（spec v1: Finder, macOS）。
/// 非 macOS: v1 无 reveal 目标（spec 场景即 Finder），no-op。
#[cfg(target_os = "macos")]
pub fn reveal_in_finder(path: &Path) {
    let _ = reveal_command(path).spawn();
}

#[cfg(not(target_os = "macos"))]
pub fn reveal_in_finder(_path: &Path) {
    // 非 macOS: v1 无 reveal 目标 (spec 场景即 Finder)
}

/// 在 Finder 中**显示**（定位选中该项本身）的命令形状：`open -R <path>`。
#[cfg(target_os = "macos")]
fn reveal_command(path: &Path) -> std::process::Command {
    let mut cmd = std::process::Command::new("open");
    cmd.arg("-R").arg(path);
    cmd
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 不 spawn：只断言命令形状（`-R` + 路径），保持测试隔离（design D5）。
    #[cfg(target_os = "macos")]
    #[test]
    fn reveal_uses_open_with_r_flag() {
        let cmd = reveal_command(Path::new("/ws/foo"));
        let args: Vec<_> = cmd.get_args().collect();
        assert_eq!(
            args,
            vec![
                std::ffi::OsStr::new("-R"),
                std::ffi::OsStr::new("/ws/foo")
            ]
        );
    }

    /// 非 macOS：no-op，调用不 panic。
    #[cfg(not(target_os = "macos"))]
    #[test]
    fn reveal_is_noop_off_macos() {
        reveal_in_finder(Path::new("/ws/foo"));
    }
}
