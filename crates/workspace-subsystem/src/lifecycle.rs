//! workspace 生命周期纯函数（change merge-workspace-domain 1.2）。
//!
//! 归位内容（数据边界 P2：workspace 根 + 根内持久化集）：
//! - **两文件契约**：`.balabala.workspace.json`（marker，成立唯一真值）与
//!   `balabala.solutions.json` —— 路径、格式版本、[`WorkspaceMarker`] DTO；
//! - **marker 校验** [`marker_status`] 与**创建落盘** [`create_workspace_files`]；
//! - **launcher 预检判决** [`precheck`] → [`Choice`]（目录存在性 + marker
//!   状态合成一个判决）。
//!
//! 形态对齐 `loader` / `valid_checker`：纯函数、无 gpui、**服务未起也可调**
//! —— Launcher 先于总线存在（launcher spec: Services are not loaded while
//! the Launcher is open），预检必须在服务之外可调；本模块不挂 `Service`，
//! 只是住在服务 crate 里的纯函数。
//!
//! 流程合同不变（spec: The Launcher validates a choice before handing it
//! off）：校验失败就地报错 / 缺失确认创建 / 合法交棒仍由 launcher 执行；
//! 本模块只出判决数据。自 `src/project_model/files.rs` 与
//! `src/launcher/model.rs` 平移，主 crate 经 re-export 缝零改调用。

use std::path::{Path, PathBuf};

// solutions 文件契约归 `loader`（解析内核同住）—— 此处转口导出，保持
// `files` 缝的读口形状不变（一个 crate 一份定义，不复制）。
pub use crate::loader::{SOLUTIONS_FILE, solutions_path};

/// 工作区 marker 文件名 (身份 + 配置)。
pub const MARKER_FILE: &str = ".balabala.workspace.json";
/// 当前 marker 格式版本 (只认这个; 更高版本 = 不可解析, 走错误契约)。
pub const MARKER_VERSION: u32 = 1;

pub fn marker_path(workspace_dir: &Path) -> PathBuf {
    workspace_dir.join(MARKER_FILE)
}

/// marker 文件内容: 仅身份 (version) — 过滤规则源在项目根
/// `.gitignore` (file-filter-prune D9), 不再进工作区配置。
#[derive(Debug, Clone, PartialEq, app_core::serde::Serialize, app_core::serde::Deserialize)]
#[serde(crate = "app_core::serde")]
pub struct WorkspaceMarker {
    pub version: u32,
}

impl WorkspaceMarker {
    pub fn new() -> Self {
        Self {
            version: MARKER_VERSION,
        }
    }
}

impl Default for WorkspaceMarker {
    fn default() -> Self {
        Self::new()
    }
}

/// marker 三态 (spec: Workspace opening via directory picker)。
#[derive(Debug, Clone, PartialEq)]
pub enum MarkerStatus {
    /// 文件不存在 → 询问是否创建工作区。
    Missing,
    /// 存在但解析失败 / 版本不认识 → 错误框 + 退出。
    Corrupt(String),
    /// 合法 → 打开 (随后加载 solutions, 走 ModelError 契约)。
    Valid(WorkspaceMarker),
}

/// 读取并判定 marker。
pub fn marker_status(workspace_dir: &Path) -> MarkerStatus {
    let path = marker_path(workspace_dir);
    if !path.exists() {
        return MarkerStatus::Missing;
    }
    let contents = match std::fs::read_to_string(&path) {
        Ok(c) => c,
        Err(e) => return MarkerStatus::Corrupt(format!("read {}: {e}", path.display())),
    };
    match app_core::serde_json::from_str::<WorkspaceMarker>(&contents) {
        Ok(marker) if marker.version == MARKER_VERSION => MarkerStatus::Valid(marker),
        Ok(marker) => MarkerStatus::Corrupt(format!(
            "{}: unsupported version {} (expected {MARKER_VERSION})",
            path.display(),
            marker.version
        )),
        Err(e) => MarkerStatus::Corrupt(format!("parse {}: {e}", path.display())),
    }
}

/// 新建工作区: 写空 solutions, **成功后**写 marker (D3: marker 最后)。
///
/// 任一步失败返回 Err 且保证 marker 不存在 — 无半工作区 (spec:
/// Workspace creation writes identity and solutions files)。
pub fn create_workspace_files(workspace_dir: &Path) -> Result<(), String> {
    if !workspace_dir.is_dir() {
        return Err(format!("{} is not a directory", workspace_dir.display()));
    }
    // 1. solutions 先行 (失败 → 无 marker, 残留无害, 重试覆盖)
    std::fs::write(solutions_path(workspace_dir), "[]\n")
        .map_err(|e| format!("write {}: {e}", solutions_path(workspace_dir).display()))?;
    // 2. marker 收尾 = 工作区成立
    let marker_json = app_core::serde_json::to_string_pretty(&WorkspaceMarker::new())
        .map_err(|e| format!("serialize marker: {e}"))?;
    std::fs::write(marker_path(workspace_dir), marker_json)
        .map_err(|e| format!("write {}: {e}", marker_path(workspace_dir).display()))?;
    Ok(())
}

// solution items 的解析/追加已随 solution 服务迁移 (change
// solution-service 5.2: 创建走服务 Create ask, 解析归服务 loader)。

/// `precheck` 的建议性预检结局（design D4：关卡不能把自己踢出去 —
/// 失败就地报错并留在原地，只有校验通过才交棒）。
#[derive(Debug)]
pub enum Choice {
    /// 合法工作区 → 交棒主窗。
    Handoff,
    /// marker 缺失 → 弹确认创建。
    CreateConfirm,
    /// 目录不存在 / marker 损坏 → 就地报错文案。
    Error(String),
}

/// 建议性预检：目录存在性 + marker 状态合成一个判决（原散在
/// `LauncherView::choose` 体内，task 2.9 抽纯；随 merge-workspace-domain
/// 1.2 平移到本模块 —— 数据语义归 workspace 域，流程合同留 launcher）。
pub fn precheck(path: &Path) -> Choice {
    if !path.is_dir() {
        return Choice::Error(format!("{} does not exist", path.display()));
    }
    match marker_status(path) {
        MarkerStatus::Corrupt(msg) => Choice::Error(msg),
        MarkerStatus::Missing => Choice::CreateConfirm,
        MarkerStatus::Valid(_) => Choice::Handoff,
    }
}

/// 工作区标识写入（marker + solutions 两文件落盘）。Ok = 已创建，
/// 交棒由壳执行；Err = 就地报错文案（红条契约同今）。
pub fn create(path: &Path) -> Result<(), String> {
    create_workspace_files(path)
}

#[cfg(test)]
mod tests {
    //! workspace 文件契约的无头磁盘断言（自 `src/project_model/files.rs`
    //! 随迁，断言零改写）。

    use super::*;
    use std::fs;

    fn temp_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "pm-files-{name}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn create_writes_marker_last_and_both_present() {
        let dir = temp_dir("create");
        create_workspace_files(&dir).unwrap();
        assert!(marker_path(&dir).exists(), "marker 应存在");
        assert!(
            solutions_path(&dir).exists(),
            "solutions 应存在 (创建即写空数组)"
        );
        assert_eq!(
            fs::read_to_string(solutions_path(&dir)).unwrap().trim(),
            "[]",
            "创建即写空数组"
        );
        match marker_status(&dir) {
            MarkerStatus::Valid(m) => assert_eq!(m.version, MARKER_VERSION),
            other => panic!("marker 应合法, got {other:?}"),
        }
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn create_failure_leaves_no_marker() {
        let dir = temp_dir("create-fail");
        // 让 solutions 写入必败: 预置同名目录
        fs::create_dir(solutions_path(&dir)).unwrap();
        let err = create_workspace_files(&dir).unwrap_err();
        assert!(err.contains("write"), "错误应点名写入失败: {err}");
        assert!(
            !marker_path(&dir).exists(),
            "写失败后不得有 marker (无半工作区)"
        );
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn marker_missing_and_corrupt_states() {
        let dir = temp_dir("marker-state");
        assert_eq!(marker_status(&dir), MarkerStatus::Missing);

        fs::write(marker_path(&dir), "{ not json").unwrap();
        assert!(matches!(marker_status(&dir), MarkerStatus::Corrupt(_)));

        fs::write(marker_path(&dir), r#"{ "version": 99 }"#).unwrap();
        assert!(
            matches!(marker_status(&dir), MarkerStatus::Corrupt(_)),
            "未知版本 = 不可解析 (错误契约)"
        );
        let _ = fs::remove_dir_all(&dir);
    }
}

#[cfg(test)]
mod precheck_tests {
    //! 预检/创建的无头磁盘断言（自 `src/launcher/model.rs` 随迁，
    //! 断言零改写；原 D17 验收面 —— 无窗、无 cx 直断磁盘结果）。

    use super::*;
    use std::fs;
    use std::sync::atomic::{AtomicU64, Ordering};

    fn temp_dir(tag: &str) -> PathBuf {
        static N: AtomicU64 = AtomicU64::new(0);
        let n = N.fetch_add(1, Ordering::Relaxed);
        let pid = std::process::id();
        let dir = std::env::temp_dir().join(format!("launcher-model-{tag}-{pid}-{n}"));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    /// create = 工作区标识写入：两文件落盘且可被 precheck 判 Valid。
    #[test]
    fn create_writes_workspace_identity_files() {
        let ws = temp_dir("create");
        let _ = fs::remove_dir_all(&ws);
        assert!(
            matches!(precheck(&ws), Choice::Error(_)),
            "目录不存在 = 就地报错"
        );
        fs::create_dir_all(&ws).unwrap();
        assert!(
            matches!(precheck(&ws), Choice::CreateConfirm),
            "空目录缺 marker"
        );
        create(&ws).expect("落盘两文件");
        assert!(ws.join(MARKER_FILE).exists());
        assert!(ws.join(SOLUTIONS_FILE).exists());
        assert!(matches!(precheck(&ws), Choice::Handoff), "创建后预检放行");
        let _ = fs::remove_dir_all(&ws);
    }

    /// 坏 marker → 预检点名报错（交棒前拦下, 主窗不必 fatal）。
    #[test]
    fn corrupt_marker_precheck_errors_with_message() {
        let ws = temp_dir("corrupt");
        create(&ws).unwrap();
        fs::write(ws.join(MARKER_FILE), "{oops").unwrap();
        match precheck(&ws) {
            Choice::Error(msg) => assert!(!msg.is_empty(), "损坏必须点名"),
            other => panic!("应拦下: {other:?}"),
        }
        let _ = fs::remove_dir_all(&ws);
    }
}
