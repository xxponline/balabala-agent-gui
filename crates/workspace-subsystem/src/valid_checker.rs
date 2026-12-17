//! `ValidChecker`——幂等工具集（design D6）：create 同名去重判定、
//! configure 同值 no-op 判定等纯函数。crate 根导出，View 层（发送前置检）
//! 与 Server 层（处理侧校验）共用同一实现，保证两端幂等语义一致
//! （spec: Create and configure operations are idempotent）。
//!
//! change solution-multi-project D2：**身份键从 path 换成 `name`** ——
//! create 幂等按 name 判，path 归成员资格（重复归 [`path_taken`] 预检与
//! 载入唯一性校验）。

use crate::contract::{SolutionItem, TreeSnapshot, solution_node_id};
use std::path::{Path, PathBuf};

/// create 幂等判定：同 `name` 的 solution 已存在 → 重复请求（不应再创建，
/// spec: Re-adding an existing solution changes nothing —— by name）。
pub fn create_is_noop(items: &[SolutionItem], name: &str) -> bool {
    items.iter().any(|i| i.name() == name)
}

/// 路径归一口径（预检 / 脏门 / 提交三处同源；`fix-windows-test-baseline C`
/// 同族）：`canonicalize` 解 symlink 后比对，失败（幽灵路径）兑底原文 ——
/// 同一目录的两种写法必须落同一个比较键，否则重复预检与脏门都会误判。
pub fn norm_path(raw: &Path) -> PathBuf {
    std::fs::canonicalize(raw).unwrap_or_else(|_| raw.to_path_buf())
}

/// 成员占用判定（预检源，spec: duplicate … against any existing solution or
/// project root）：该 path 已是某个 solution 的成员（= project 根，1 item
/// 解 N project 后两者同集）。
pub fn path_taken(items: &[SolutionItem], path: &Path) -> bool {
    let target = norm_path(path);
    items
        .iter()
        .any(|i| i.paths().iter().any(|p| norm_path(p) == target))
}

/// 同 [`path_taken`]，但读**树镜像**并可排除本 solution（edit 模式的
/// 预检源）：`exclude` = 本节点 id —— 自己的既有成员不算重复（预填的行
/// 就是它们, 否则 Save 永关）。镜像里不属于任何 solution 的 project 根
/// （理论外情形）仍算占用。
pub fn path_taken_excluding(
    tree: Option<&TreeSnapshot>,
    path: &Path,
    exclude: Option<&str>,
) -> bool {
    let Some(tree) = tree else {
        return false;
    };
    let is_self = |i: &SolutionItem| {
        exclude.is_some_and(|n| solution_node_id(i.name()) == n)
    };
    let target = norm_path(path);
    let own: Vec<PathBuf> = tree
        .solutions
        .iter()
        .filter(|i| is_self(i))
        .flat_map(|i| i.paths().iter().map(|p| norm_path(p)).collect::<Vec<_>>())
        .collect();
    let from_solutions = tree
        .solutions
        .iter()
        .filter(|i| !is_self(i))
        .any(|i| i.paths().iter().any(|p| norm_path(p) == target));
    let from_projects = tree
        .tree()
        .projects
        .iter()
        .any(|proj| norm_path(&proj.root) == target && !own.contains(&target));
    from_solutions || from_projects
}

/// configure 幂等判定：目标（solution `name`）存在且所有非 `None` 请求
/// 字段均已是请求值 → no-op（spec: Re-applying the same configuration is a
/// no-op）。`paths = None` = 成员不参与比较（D5: omitted list untouched）。
///
/// 目标不存在返回 `false`——由调用方的 `NoSuch` 分支承接（本函数只判幂等，
/// 不判存在性错误）。
pub fn configure_is_noop(
    items: &[SolutionItem],
    target: &str,
    register_to_asset_manager: Option<bool>,
    git_enabled: Option<bool>,
    paths: Option<&[PathBuf]>,
) -> bool {
    let Some(item) = items.iter().find(|i| i.name() == target) else {
        return false;
    };
    let same_register =
        register_to_asset_manager.is_none_or(|v| item.register_to_asset_manager() == v);
    let same_git = git_enabled.is_none_or(|v| item.git_enabled() == v);
    let same_paths = paths.is_none_or(|p| item.paths() == p);
    same_register && same_git && same_paths
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item(name: &str, paths: &[&str], register: bool, git: bool) -> SolutionItem {
        SolutionItem::Simple {
            name: name.to_string(),
            paths: paths.iter().map(PathBuf::from).collect(),
            register_to_asset_manager: register,
            git_enabled: git,
        }
    }

    /// 幂等矩阵（task 3.1 验证面）：同名/同值/先验后验。
    #[test]
    fn create_dedup_matrix() {
        let items = vec![item("foo", &["/a/foo"], true, true)];
        // 同名 → 重复 (no-op)
        assert!(create_is_noop(&items, "foo"));
        // 新名 → 可创建 (即使 path 已被占用 —— path 归成员预检)
        assert!(!create_is_noop(&items, "bar"));
        // 空集 → 可创建
        assert!(!create_is_noop(&[], "foo"));
        // 同 path 不同名 → 可创建 (身份是 name, path 是成员)
        assert!(!create_is_noop(&[item("x", &["/a/foo"], true, true)], "foo"));
    }

    /// 成员占用（预检源）：成员表与 project 根同集。
    #[test]
    fn path_taken_covers_member_paths() {
        let items = vec![item("web", &["/a/ui", "/a/ui-kit"], true, true)];
        assert!(path_taken(&items, Path::new("/a/ui")));
        assert!(path_taken(&items, Path::new("/a/ui-kit")));
        assert!(!path_taken(&items, Path::new("/a/api")));
    }

    #[test]
    fn configure_noop_matrix() {
        let items = vec![item(
            "foo",
            &["/a/foo", "/a/bar"],
            true,
            false,
        )];
        // 同值 (全字段) → no-op
        assert!(configure_is_noop(
            &items,
            "foo",
            Some(true),
            Some(false),
            Some(&[PathBuf::from("/a/foo"), PathBuf::from("/a/bar")])
        ));
        // 同值 (部分字段 / None = 不改) → no-op
        assert!(configure_is_noop(&items, "foo", Some(true), None, None));
        assert!(configure_is_noop(&items, "foo", None, None, None));
        // 值不同 → 变更
        assert!(!configure_is_noop(&items, "foo", Some(false), None, None));
        assert!(!configure_is_noop(&items, "foo", None, Some(true), None));
        // paths 列表: 同序同值 → no-op; 换序/增删 → 变更 (D5 by value)
        assert!(configure_is_noop(
            &items,
            "foo",
            None,
            None,
            Some(&[PathBuf::from("/a/foo"), PathBuf::from("/a/bar")])
        ));
        assert!(
            !configure_is_noop(
                &items,
                "foo",
                None,
                None,
                Some(&[PathBuf::from("/a/bar"), PathBuf::from("/a/foo")])
            ),
            "顺序是值的一部分"
        );
        assert!(
            !configure_is_noop(&items, "foo", None, None, Some(&[PathBuf::from("/a/foo")])),
            "成员增删是变更"
        );
        // 目标不存在 → 非 no-op (交给 NoSuch 分支)
        assert!(!configure_is_noop(&items, "gone", None, None, None));
    }
}
