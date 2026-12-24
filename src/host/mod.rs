//! 宿主能力区（design D25 第四区, task 2.10 成形）。
//!
//! 磁盘 / 进程 / 对话框 / 路径规范化:纯函数或窄能力,**无 gpui 依赖、
//! 无头可测**,由 shell 调用;VM 永不从这里取数(接口形态只回灌不发起 —
//! 外部事实一律作命令参数进 VM, D25)。
//!
//! 本区住户按现家住处点名(物理归拢挂 glossary【待定】的 `hosts/` 命名):
//! - `launcher::{history, store}` —— 全局历史读写 / legacy 播种 (B 类,
//!   change merge-workspace-domain 2.1 归位 launcher 区)
//! - `launcher::model` —— picker 路径规范化 (D17, task 2.9)
//! - `project_model::files` —— marker / solutions 两文件契约的 re-export 缝
//!   (实现已迁 `workspace-subsystem::lifecycle`, merge-workspace-domain 1.2)
//! - `theme_preference::{load_at, save_at}` —— 偏好文件镜像 IO (D16 修正)
//! - `settings_file::{load_at, save_at}` —— 应用全局设置文件镜像 IO +
//!   pi 路径保存校验 (change add-global-settings D6; 单写者 = 面板保存缝)
//! - `dialogs` —— 原生对话框门控 (change no-native-dialogs-in-tests D1:
//!   rfd 胶水唯一住处, 测试构建 no-op)
//! - 本模块 —— 路径规范化的通用件
//!
//! 门:VM 侧零 IO (D27);IO 的正经住处就是这里。

// 主题偏好的宿主半边 (change vm-view-restructure D7 拆半: 镜像 IO +
// gpui apply; 纯状态住 `crate::vm::theme_pref`)
pub mod plugins;
pub mod smoke;
pub mod theme_preference;

// 应用全局设置文件镜像 IO + pi 路径校验 (change add-global-settings D6:
// 纯状态住 `crate::vm::settings`, 单写者/测试路径纪律见其模块 doc)
pub mod settings_file;

// 原生对话框门控 (rfd 胶水唯一住处; 测试构建 no-op — spec test-hermeticity)
pub mod dialogs;

use std::path::{Path, PathBuf};

/// 路径规范化(失败保留原路径 — 原 `app.rs` worktree 门内联闭包上移,
/// D26: "这算输入归一化不算 IO"的白名单**不开**, IO 挪到调用方,
/// 判决本体退化为纯路径比较, 见 `workspace_subsystem::vm::worktree_gate`)。
// 保留的共享输入归一化口（当前仅测试断言面消费，生产调用方随后续接线回填）。
#[allow(dead_code)]
pub fn canonicalize_or_self(path: &Path) -> PathBuf {
    std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf())
}

#[cfg(test)]
mod tests {
    //! 无头直断磁盘结果(D25 验收面)。

    use super::*;
    use std::fs;

    #[test]
    fn canonicalize_resolves_and_falls_back_to_self() {
        let dir = std::env::temp_dir().join(format!(
            "host-canon-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir_all(&dir).unwrap();
        fs::create_dir_all(dir.join("a")).unwrap();
        let inner = dir.join("a/..");
        // 存在的怪路径 → 归一(消掉 a/..)
        assert_eq!(
            canonicalize_or_self(&inner),
            fs::canonicalize(&dir).unwrap()
        );
        // 不存在的路径 → 保留原样(不 Err, 门不因此改判)
        let ghost = dir.join("ghost");
        assert_eq!(canonicalize_or_self(&ghost), ghost);
        let _ = fs::remove_dir_all(&dir);
    }
}
