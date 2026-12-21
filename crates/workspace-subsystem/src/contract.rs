//! `workspace` 域契约（阶段 A：数据与端口 trait 迁 `app_core::contract::workspace`；
//! 本模块保留 kameo 内部消息/订阅握手与既有路径 re-export）。

use std::path::PathBuf;
use std::sync::Arc;

pub use app_core::contract::workspace::*;
pub use app_core::contract::agent::SessionLifecyclePort as ClosePort;

/// solution 契约类标记。
pub struct SolutionContract;

/// watch 握手（tell；单订阅者推口）。
#[derive(Clone)]
pub struct WatchReq {
    pub vm: Arc<dyn WorkspaceEvents>,
}

/// 打开工作区（ask + 嵌入式回执通道）。
pub struct Open {
    pub path: PathBuf,
    pub reply: app_core::tokio::sync::oneshot::Sender<OpResult>,
}

/// 打开 offload 完成回投（内部自投）。
pub struct OpenDone {
    pub seq: u64,
    pub path: PathBuf,
    pub result: Result<(Vec<SolutionItem>, TreeSnapshot), OpError>,
    pub reply: app_core::tokio::sync::oneshot::Sender<OpResult>,
}

/// 操作调用（tell + 嵌入式回执通道）。
pub struct OpCall {
    pub invoke: ActionInvoke,
    pub reply: app_core::tokio::sync::oneshot::Sender<OpResult>,
}

/// 取当前工作区根下的 skill 目录列表（change add-workspace-skills-injection
/// D2：ask；未绑定/无命中 = 空列表）。
#[derive(Clone, Copy)]
pub struct GetSkillDirs;

/// 取当前项目树快照（ask）。
#[derive(Clone, Copy)]
pub struct GetTree;

/// git 操作完成回投自己（内部自投）。
pub struct GitOpDone(pub GitOpFinished);

#[cfg(test)]
mod moved_contract_tests {
    use super::*;
    use std::path::Path;

    #[test]
    fn default_create_worktree_args_are_valid_branch_names() {
        for node in [
            "project:///ws/my proj",  // 空格 → 折 `-`
            "project:///ws/a..b",     // `..` → 折单点
            "project:///ws/.hidden",  // 前导 `.` 丢弃
            "project:///ws/-lead",    // 前导 `-` 丢弃
            "project:///ws/我的项目", // 中文保留 (Unicode 项目名)
            "project:///ws/+++",      // 全非法 → 兜底 `worktree`
            "project:///,",           // 逗号名 → 全非法 → 兜底 `worktree`
            "project:///",            // 无 file_name → 兜底 `worktree`
        ] {
            let req = default_create_worktree_args(node).expect("project 节点");
            // 形状: <段>-<纯数字毫秒>
            let (seg, ts) = req.name.rsplit_once('-').expect("段-时间戳两段");
            assert!(!seg.is_empty() && !ts.is_empty(), "{node} → {}", req.name);
            assert!(
                ts.chars().all(|c| c.is_ascii_digit()),
                "{node} → {}",
                req.name
            );
            // 真 git 裁决: 合法分支名 (git worktree add 按 basename 自建分支)
            let out = crate::testkit::block_on(crate::git::run_async(
                &["check-ref-format", "--branch", &req.name],
                Path::new("."),
            ))
            .unwrap_or_else(|e| panic!("git 不可用: {e}"));
            assert_eq!(
                out.code, 0,
                "{node} → {:?} 不是合法分支名: {}",
                req.name, out.stderr
            );
        }
        // 非 project 节点 → None (契约 bug 信号: 服务端 parse 同样会拒)
        assert!(default_create_worktree_args("solution:///x").is_none());
    }

}
