//! 解析内核（design D8）：`balabala.solutions.json` → [`SolutionItem`] →
//! Project 描述展开与校验。同步入口，service 内部调用；GUI 一律经 ask。
//!
//! 语义自 `src/project_model`（solution/validate）收编，对齐既有 load 契约：
//! 缺失文件 = 合法空工作区；解析失败 / 未知 SolutionType / 死 path →
//! 结构化 [`LoadError`]（spec: Solution load failures）。

use app_core::serde;
use crate::contract::{LoadError, ProjectDesc, SolutionItem, enabled_by_default};
use std::collections::HashSet;
use std::path::{Path, PathBuf};

/// solutions 文件名（spec: Solution configuration file）。
pub const SOLUTIONS_FILE: &str = "balabala.solutions.json";

/// solutions 文件路径。
pub fn solutions_path(workspace_dir: &Path) -> PathBuf {
    workspace_dir.join(SOLUTIONS_FILE)
}

/// 解析 JSON 文本 → items（**shape → legacy 归一** 两步的前一步 + 归一, 
/// design D4 校验梯子的前两级在本函数内完成）。
///
/// 两级解析（design D8）：先结构（必须是对象数组）后变体——未知
/// `type` 单列 [`LoadError::UnknownType`]，其余 app_core::serde 失败归
/// [`LoadError::Parse`]。legacy 形态由 [`RawSimple`] 吸收（design D1）：
/// 单值 `path` → `paths: [path]`、缺 `name` → 首 path 末段、缺 flag →
/// true（spec: legacy item without flags）。唯一性校验在
/// [`load_items`]（梯子第三级）。
///
/// 路径归一（fix-windows-test-baseline C）：载入即剥 `\\?\` 扩展前缀，
/// **逐元素**与 persist 侧同一 helper —— 旧带前缀条目与新 plain 条目身份
/// 同形（no-op 比对不重、文件懒收敛）。
pub fn parse_items(text: &str) -> Result<Vec<SolutionItem>, LoadError> {
    let values: Vec<app_core::serde_json::Value> =
        app_core::serde_json::from_str(text).map_err(|e| LoadError::Parse(e.to_string()))?;
    values.iter().map(parse_item).collect()
}

/// 文件层 raw DTO（design D1）：**只在解析步存在** —— legacy 单值 `path`
/// 与缺 `name` 在此吸收, 内部一律新形态。不用 app_core::serde `untagged` 枚举：
/// 两个形态会静默漂移, 且 untagged 错误两个形态都点不到名（D1 反例）。
#[derive(app_core::serde::Deserialize)]
#[serde(crate = "app_core::serde")]
struct RawSimple {
    /// 缺省 → 由首 path 末段推导。
    name: Option<String>,
    /// legacy 单值成员（与 `paths` 二选一）。
    path: Option<PathBuf>,
    /// 现行成员列表（与 `path` 二选一）。
    paths: Option<Vec<PathBuf>>,
    #[serde(default = "enabled_by_default")]
    register_to_asset_manager: bool,
    #[serde(default = "enabled_by_default")]
    git_enabled: bool,
}

/// project 显示名 = 根目录末段（spec: display label derived from the
/// root's last segment）—— 推导 `name` 与展开 Project 共用, 两处不漂移。
fn root_name(root: &Path) -> String {
    root.file_name()
        .map(|s| s.to_string_lossy().into_owned())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "/".to_string())
}

/// 剥 Windows verbatim 前缀（fix-windows-test-baseline C）：canonicalize
/// 产出的 `\\?\C:\…` → `C:\…`、`\\?\UNC\server\share` →
/// `\\server\share`。**persist 与 load 共用此 helper** —— solutions
/// 文件是可编辑 JSON，路径形态在写入、读出、身份比对三处必须同形。
/// 非 Windows：canonicalize 不产此前缀 → 恒等。
pub fn strip_verbatim_prefix(p: &Path) -> PathBuf {
    #[cfg(windows)]
    {
        let s = p.to_string_lossy();
        if let Some(rest) = s.strip_prefix(r"\\?\UNC\") {
            return PathBuf::from(format!(r"\\{rest}"));
        }
        if let Some(rest) = s.strip_prefix(r"\\?\") {
            return PathBuf::from(rest.to_string());
        }
    }
    p.to_path_buf()
}

/// 单 item 解析：`type` 缺失/非对象 → Parse；未知变体 → UnknownType；
/// 形态歧义（`path` 与 `paths` 齐给 / 都不给）与空列表 → Parse（design D1:
/// 只认无歧义的形态）。
fn parse_item(value: &app_core::serde_json::Value) -> Result<SolutionItem, LoadError> {
    match value.get("type").and_then(|v| v.as_str()) {
        None => Err(LoadError::Parse(
            "solution item missing `type`".to_string(),
        )),
        Some("simple") => {
            let raw: RawSimple = app_core::serde_json::from_value(value.clone())
                .map_err(|e| LoadError::Parse(e.to_string()))?;
            let paths = match (raw.paths, raw.path) {
                (Some(paths), None) => Ok(paths),
                (None, Some(single)) => Ok(vec![single]),
                (Some(_), Some(_)) => Err(LoadError::Parse(
                    "solution item declares both `path` and `paths`".to_string(),
                )),
                (None, None) => Err(LoadError::Parse(
                    "solution item declares neither `path` nor `paths`".to_string(),
                )),
            }?;
            if paths.is_empty() {
                return Err(LoadError::Parse(
                    "solution item has an empty `paths` list".to_string(),
                ));
            }
            // 缺 name → 首 path 末段（spec: derives it from its first path's
            // last segment）—— 与 project 显示名同源 helper。
            let name = raw.name.unwrap_or_else(|| root_name(&paths[0]));
            // 逐元素剥 verbatim 前缀（D1: 每个 path 都过 helper）
            let paths = paths
                .into_iter()
                .map(|p| strip_verbatim_prefix(&p))
                .collect();
            Ok(SolutionItem::Simple {
                name,
                paths,
                register_to_asset_manager: raw.register_to_asset_manager,
                git_enabled: raw.git_enabled,
            })
        }
        Some(other) => Err(LoadError::UnknownType(other.to_string())),
    }
}

/// 写入前自检（服务端防线, design D4 同词）：新成员列表必须能扛住下一次
/// 载入的梯子 —— 非空、列表内无重、不与既有成员撞。否则 create/
/// configure 落下的就是一份“下次开区必败”的文件。
pub fn check_new_paths(existing: &[SolutionItem], paths: &[PathBuf]) -> Result<(), LoadError> {
    if paths.is_empty() {
        return Err(LoadError::Parse(
            "solution item has an empty `paths` list".to_string(),
        ));
    }
    let mut seen: HashSet<PathBuf> = HashSet::new();
    for p in paths {
        // 比较键过归一（symlink 两种写法 = 同一目录）
        if !seen.insert(crate::valid_checker::norm_path(p)) {
            return Err(LoadError::DuplicatePath(p.clone()));
        }
        if crate::valid_checker::path_taken(existing, p) {
            return Err(LoadError::DuplicatePath(p.clone()));
        }
    }
    Ok(())
}

/// 梯子第三级（design D4）：**唯一性** —— `name` 全局唯一, project path
/// 在列表内与跨 item 都唯一。携带重复值（spec: the load reply carries the
/// duplicate's name or path）。
fn check_unique(items: &[SolutionItem]) -> Result<(), LoadError> {
    let mut names: HashSet<&str> = HashSet::new();
    let mut paths: HashSet<PathBuf> = HashSet::new();
    for item in items {
        if !names.insert(item.name()) {
            return Err(LoadError::DuplicateName(item.name().to_string()));
        }
        for p in item.paths() {
            // 比较键过归一（同目录两种写法 = 重复）
            if !paths.insert(crate::valid_checker::norm_path(p)) {
                return Err(LoadError::DuplicatePath(p.clone()));
            }
        }
    }
    Ok(())
}

/// 加载边界统一入口：读文件（缺失 = 合法空，spec）→ 解析/归一 →
/// **唯一性** → 逐 path 存在性 → 展开 + DAG 校验（v1 空边集，骨架对齐
/// 旧 `validate::load`）。梯子严格按 design D4 的顺序 —— 重复项在死 path
/// 之前报（手编文件的重复归结构化错误, 不是 missing-path）。
///
/// **摘除会话门不在这里**：手编文件直接载入（spec: Hand-edited files are
/// not gated at load），门只盖 configure 操作。
pub fn load_items(workspace_dir: &Path) -> Result<Vec<SolutionItem>, LoadError> {
    let path = solutions_path(workspace_dir);
    if !path.exists() {
        return Ok(Vec::new());
    }
    let text =
        std::fs::read_to_string(&path).map_err(|e| LoadError::Parse(format!("read {path:?}: {e}")))?;
    let items = parse_items(&text)?;
    check_unique(&items)?;
    for item in &items {
        for p in item.paths() {
            if !p.exists() {
                return Err(LoadError::MissingPath(p.clone()));
            }
        }
    }
    let count = items.iter().map(|i| i.paths().len()).sum();
    check_dag(count, &[])?;
    Ok(items)
}

/// 单 item → 每 path 一个 Project 描述（`is_git = root 是 git 目录 AND
/// solution.git_enabled`，spec: Git-managed resolution——随描述下发）。
///
/// change solution-multi-project D3：返回 `Vec`（列表顺序 = 树内顺序）；
/// 只要平表的调用方自行 flat_map。
pub fn expand_item(item: &SolutionItem) -> Vec<ProjectDesc> {
    item.paths()
        .iter()
        .map(|root| ProjectDesc {
            name: root_name(root),
            is_git: root.join(".git").exists() && item.git_enabled(),
            root: root.clone(),
        })
        .collect()
}

/// items → Project 描述全量集（展开 + git 解析；顺序 = item 序 × path 序）。
pub fn expand_items(items: &[SolutionItem]) -> Vec<ProjectDesc> {
    items.iter().flat_map(expand_item).collect()
}

/// 落盘 solutions（pretty 保序；写失败文案给调用方——红条契约，
/// workspace-management: Persistence write failure surfacing）。
pub fn save_items(workspace_dir: &Path, items: &[SolutionItem]) -> Result<(), String> {
    let path = solutions_path(workspace_dir);
    let json = app_core::serde_json::to_string_pretty(items).map_err(|e| format!("serialize: {e}"))?;
    std::fs::write(&path, json).map_err(|e| format!("write {}: {e}", path.display()))
}

/// DAG 校验（Kahn 拓扑）：`edges = [(from, to)]` 有环 → [`LoadError::Cycle`]。
///
/// v1 展开无跨项目依赖 → 传空边集（空转骨架；多输出 solution 类型落地时
/// 把边集填进来即可，spec: validation activates once solutions can emit
/// multiple projects）。
pub fn check_dag(node_count: usize, edges: &[(usize, usize)]) -> Result<(), LoadError> {
    let mut indegree = vec![0usize; node_count];
    let mut adj: Vec<Vec<usize>> = vec![Vec::new(); node_count];
    for &(from, to) in edges {
        if from >= node_count || to >= node_count {
            return Err(LoadError::Cycle(format!(
                "edge {from}->{to} out of range ({node_count} nodes)"
            )));
        }
        adj[from].push(to);
        indegree[to] += 1;
    }
    let mut queue: Vec<usize> = (0..node_count).filter(|&n| indegree[n] == 0).collect();
    let mut visited = 0usize;
    while let Some(n) = queue.pop() {
        visited += 1;
        for &next in &adj[n] {
            indegree[next] -= 1;
            if indegree[next] == 0 {
                queue.push(next);
            }
        }
    }
    if visited == node_count {
        Ok(())
    } else {
        let stuck: Vec<String> = (0..node_count)
            .filter(|&n| indegree[n] > 0)
            .map(|n| n.to_string())
            .collect();
        Err(LoadError::Cycle(format!(
            "nodes [{}] form a cycle",
            stuck.join(", ")
        )))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// fix-windows-test-baseline C: verbatim 前缀三形态 + 恒等 + 幂等
    /// （persist/load 同 helper —— 形态在写、读、比对三处同形）。
    #[test]
    fn strip_verbatim_prefix_three_forms_and_idempotent() {
        // plain 恒等（跨平台）
        assert_eq!(
            strip_verbatim_prefix(Path::new("/plain/x")),
            Path::new("/plain/x")
        );
        assert_eq!(
            strip_verbatim_prefix(strip_verbatim_prefix(Path::new("/plain/x")).as_path()),
            Path::new("/plain/x"),
            "归一幂等"
        );
        #[cfg(windows)]
        {
            assert_eq!(
                strip_verbatim_prefix(Path::new(r"\\?\C:\ws\proj")),
                Path::new(r"C:\ws\proj")
            );
            assert_eq!(
                strip_verbatim_prefix(Path::new(r"\\?\UNC\srv\share\x")),
                Path::new(r"\\srv\share\x")
            );
            assert_eq!(
                strip_verbatim_prefix(Path::new(r"C:\plain")),
                Path::new(r"C:\plain")
            );
            assert_eq!(
                strip_verbatim_prefix(strip_verbatim_prefix(Path::new(r"\\?\C:\x")).as_path()),
                Path::new(r"C:\x"),
                "归一幂等"
            );
        }
    }

    /// 载入归一（spec: Historical prefixed entries）：带前缀旧条目 → plain，
    /// **逐元素**（change solution-multi-project D1）。
    #[cfg(windows)]
    #[test]
    fn parse_items_normalizes_prefixed_paths() {
        let text = app_core::serde_json::json!([{
            "type": "simple",
            "paths": [r"\\?\C:\ws\proj", r"\\?\C:\ws\lib"],
        }])
        .to_string();
        let items = parse_items(&text).expect("带前缀条目应可解析");
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].paths()[0], Path::new(r"C:\ws\proj"));
        assert_eq!(
            items[0].paths()[1],
            Path::new(r"C:\ws\lib"),
            "每个元素都过 strip_verbatim_prefix"
        );
        // 幂等: 归一后再归一不变
        assert_eq!(
            strip_verbatim_prefix(&items[0].paths()[0]),
            Path::new(r"C:\ws\proj")
        );
    }

    /// 旧格式 fixture（无配置字段）→ 缺省双 true（spec: legacy item
    /// without flags loads with unchanged behavior）+ 单值 `path` 归一为
    /// 列表 + 缺 `name` 由首 path 末段推导（task 1.2）。
    #[test]
    fn legacy_item_without_flags_defaults_both_true() {
        let items = parse_items(r#"[{"type": "simple", "path": "/a/foo"}]"#).unwrap();
        assert_eq!(items.len(), 1);
        assert!(items[0].register_to_asset_manager(), "缺省 = true");
        assert!(items[0].git_enabled(), "缺省 = true");
        assert_eq!(
            items[0].paths(),
            [Path::new("/a/foo")],
            "单值 path → 一元素列表"
        );
        assert_eq!(items[0].name(), "foo", "缺 name → 首 path 末段");
    }

    /// 现行形态原样载入: `name` + `paths`（多 path 保序）。
    #[test]
    fn current_shape_parses_with_name_and_paths() {
        let items = parse_items(
            r#"[{"type": "simple", "name": "web",
                 "paths": ["/a/ui", "/a/ui-kit"]}]"#,
        )
        .unwrap();
        assert_eq!(items[0].name(), "web");
        assert_eq!(
            items[0].paths(),
            [Path::new("/a/ui"), Path::new("/a/ui-kit")],
            "路径保序"
        );
    }

    /// 形态歧义一律拒（design D1: 只认无歧义的形态）：两者齐给、两者都
    /// 不给、空列表。
    #[test]
    fn ambiguous_shapes_are_parse_errors() {
        assert!(matches!(
            parse_items(r#"[{"type": "simple", "path": "/a", "paths": ["/a"]}]"#),
            Err(LoadError::Parse(m)) if m.contains("both")
        ));
        assert!(matches!(
            parse_items(r#"[{"type": "simple", "name": "x"}]"#),
            Err(LoadError::Parse(m)) if m.contains("neither")
        ));
        assert!(matches!(
            parse_items(r#"[{"type": "simple", "paths": []}]"#),
            Err(LoadError::Parse(m)) if m.contains("empty")
        ));
    }

    /// 显式 false 原样保留（缺省注入不覆盖显式值）。
    #[test]
    fn explicit_false_flags_survive_parsing() {
        let items = parse_items(
            r#"[{"type": "simple", "path": "/a/foo",
                 "register_to_asset_manager": false, "git_enabled": false}]"#,
        )
        .unwrap();
        assert!(!items[0].register_to_asset_manager());
        assert!(!items[0].git_enabled());
    }

    /// 三种错误 reason 各一条（task 1.2 验证面）。
    #[test]
    fn error_reasons_are_structured() {
        // parse: 非法 JSON
        assert!(matches!(parse_items("{oops"), Err(LoadError::Parse(_))));
        // parse: item 缺 type
        assert!(matches!(
            parse_items(r#"[{"path": "/a"}]"#),
            Err(LoadError::Parse(_))
        ));
        // unknown-type: 注册表外类型
        assert!(matches!(
            parse_items(r#"[{"type": "fancy", "path": "/a"}]"#),
            Err(LoadError::UnknownType(t)) if t == "fancy"
        ));
        // missing-path: 磁盘上不存在（写临时 solutions 文件，走真实 load 入口）
        let dir = std::env::temp_dir().join(format!("sol-missing-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let gone = dir.join("nope");
        let text = app_core::serde_json::json!([{"type": "simple", "path": gone}]).to_string();
        std::fs::write(solutions_path(&dir), &text).unwrap();
        assert!(matches!(
            load_items(&dir),
            Err(LoadError::MissingPath(p)) if p == gone
        ));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// task 1.3：唯一性在梯子第三级（先于死 path），重复值随错误携带。
    #[test]
    fn duplicate_names_and_paths_fail_the_load() {
        let dir = std::env::temp_dir().join(format!("sol-dup-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();

        // 重名（跨 item）→ DuplicateName 点名
        std::fs::write(
            solutions_path(&dir),
            r#"[{"type": "simple", "name": "foo", "paths": ["/a/1"]},
                {"type": "simple", "name": "foo", "paths": ["/a/2"]}]"#,
        )
        .unwrap();
        assert!(matches!(
            load_items(&dir),
            Err(LoadError::DuplicateName(n)) if n == "foo"
        ));

        // 重 path（同一 item 列表内）→ DuplicatePath 点名（先于存在性）
        std::fs::write(
            solutions_path(&dir),
            r#"[{"type": "simple", "name": "a", "paths": ["/a/x", "/a/x"]}]"#,
        )
        .unwrap();
        assert!(matches!(
            load_items(&dir),
            Err(LoadError::DuplicatePath(p)) if p == Path::new("/a/x")
        ));

        // 重 path（跨 item）→ 同上
        std::fs::write(
            solutions_path(&dir),
            r#"[{"type": "simple", "name": "a", "paths": ["/a/x"]},
                {"type": "simple", "name": "b", "paths": ["/a/x"]}]"#,
        )
        .unwrap();
        assert!(matches!(
            load_items(&dir),
            Err(LoadError::DuplicatePath(p)) if p == Path::new("/a/x")
        ));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// task 1.4：一 item → 每 path 一个 desc，顺序 = 列表序，`is_git`
    /// 逐根解析；DAG 仍收空边集（spec: flat parallel set）。
    #[test]
    fn expand_yields_one_desc_per_path_in_order() {
        let base = std::env::temp_dir().join(format!("sol-expand-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let git_root = base.join("gitproj");
        std::fs::create_dir_all(git_root.join(".git")).unwrap();
        let plain_root = base.join("plainproj");
        std::fs::create_dir_all(&plain_root).unwrap();

        let item = SolutionItem::Simple {
            name: "web".into(),
            paths: vec![git_root.clone(), plain_root.clone()],
            register_to_asset_manager: true,
            git_enabled: true,
        };
        let descs = expand_item(&item);
        assert_eq!(descs.len(), 2, "两 path → 两 desc");
        assert_eq!(descs[0].root, git_root);
        assert_eq!(descs[0].name, "gitproj", "显示名 = 根末段");
        assert!(descs[0].is_git, "git 根 + 开 → git-managed");
        assert_eq!(descs[1].root, plain_root);
        assert_eq!(descs[1].name, "plainproj");
        assert!(!descs[1].is_git, "非 git 根 → 非 git-managed");

        // items 平表: item 序 × path 序
        let flat = expand_items(&[item]);
        assert_eq!(flat.len(), 2);
        // check_dag 收空边集不报（骨架空转）
        check_dag(flat.len(), &[]).expect("空边集不报环");
        let _ = std::fs::remove_dir_all(&base);
    }

    /// task 1.5：legacy 文件 → load → save → reload 等值, 且文件收敛到
    /// `name` + `paths` 形态（spec: Saves SHALL write the current shape）。
    #[test]
    fn legacy_file_round_trips_to_the_new_shape() {
        let dir = std::env::temp_dir().join(format!("sol-rt-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let proj = dir.join("proj");
        std::fs::create_dir_all(&proj).unwrap();
        std::fs::write(
            solutions_path(&dir),
            app_core::serde_json::json!([{
                "type": "simple",
                "path": proj,
                "register_to_asset_manager": false,
            }])
            .to_string(),
        )
        .unwrap();

        let first = load_items(&dir).expect("legacy 可载");
        assert_eq!(first[0].name(), "proj", "name 已推导");
        assert_eq!(first[0].paths(), [proj.as_path()], "单 path");

        save_items(&dir, &first).expect("落盘");
        let text = std::fs::read_to_string(solutions_path(&dir)).unwrap();
        let json: app_core::serde_json::Value = app_core::serde_json::from_str(&text).unwrap();
        let item = &json[0];
        assert_eq!(item["name"], "proj", "文件写新形态 name: {text}");
        assert!(item.get("path").is_none(), "不再写单值 path: {text}");
        assert!(item["paths"].as_array().is_some(), "写 paths 列表: {text}");
        assert_eq!(
            item["register_to_asset_manager"],
            false,
            "显式 flag 原样保留"
        );

        let second = load_items(&dir).expect("重载可读");
        assert_eq!(first, second, "重载与落盘前等值");
        assert_eq!(
            expand_items(&first),
            expand_items(&second),
            "解析出的 project 集不变"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// 缺失文件 = 合法空（spec: Missing solutions file is a valid empty
    /// workspace）；空目录不炸。
    #[test]
    fn missing_file_is_valid_empty() {
        let dir = std::env::temp_dir().join(format!("sol-empty-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        assert_eq!(load_items(&dir).unwrap(), Vec::new());
    }

    /// DAG 骨架拒绝合成环（spec: Cyclic project dependency rejected）。
    #[test]
    fn cyclic_edges_rejected() {
        assert!(matches!(
            check_dag(2, &[(0, 1), (1, 0)]),
            Err(LoadError::Cycle(_))
        ));
    }

    /// task 4.1 验证面 (spec: Git-managed resolution combines root and
    /// solution): 三 scenario — git 根 + 开 / git 根 + 关 / 非 git 根。
    #[test]
    fn git_resolution_scenarios() {
        let base = std::env::temp_dir().join(format!("sol-git-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let git_root = base.join("gitproj");
        std::fs::create_dir_all(git_root.join(".git")).unwrap();
        let plain_root = base.join("plainproj");
        std::fs::create_dir_all(&plain_root).unwrap();

        let item = SolutionItem::Simple {
            name: "gitproj".into(),
            paths: vec![git_root.clone()],
            register_to_asset_manager: true,
            git_enabled: true,
        };
        assert!(
            expand_item(&item)[0].is_git,
            "git 根 + solution 开 → git-managed"
        );

        let item = SolutionItem::Simple {
            name: "gitproj".into(),
            paths: vec![git_root.clone()],
            register_to_asset_manager: true,
            git_enabled: false,
        };
        assert!(
            !expand_item(&item)[0].is_git,
            "git 根 + solution 关 → 非 git-managed"
        );

        let item = SolutionItem::Simple {
            name: "plainproj".into(),
            paths: vec![plain_root.clone()],
            register_to_asset_manager: true,
            git_enabled: true,
        };
        assert!(
            !expand_item(&item)[0].is_git,
            "非 git 根无论 solution 开关 → 非 git-managed"
        );

        let _ = std::fs::remove_dir_all(&base);
    }
}
