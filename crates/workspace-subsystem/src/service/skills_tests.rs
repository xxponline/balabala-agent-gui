//! 工作区级 skill 目录回答（change `add-workspace-skills-injection` 2.1/2.2）：
//! 大小写不敏感匹配 `skills` 目录、未绑定/无命中/同名文件、多命中排序，以及
//! `WorkspaceSkillsAdapter` 的可达 / 不可达两路。

use super::*;
use crate::testkit::block_on;
use app_core::contract::workspace::{WorkspaceServicePort, WorkspaceSkillsPort};

fn temp_dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "ws-skills-{name}-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0)
    ));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn svc_bound(dir: &std::path::Path) -> WorkspaceService {
    let mut svc = WorkspaceService::new();
    svc.workspace_dir = Some(dir.to_path_buf());
    svc
}

#[test]
fn skills_dir_matches_case_insensitively() {
    for name in ["skills", "Skills", "SKILLS", "sKiLlS"] {
        let ws = temp_dir(&format!("case-{name}"));
        let skills = ws.join(name);
        std::fs::create_dir_all(&skills).unwrap();
        let got = block_on(svc_bound(&ws).on_get_skill_dirs());
        assert_eq!(got, vec![skills.clone()], "{name} 应被识别");
        let _ = std::fs::remove_dir_all(&ws);
    }
}

#[test]
fn no_matching_dir_answers_empty() {
    let ws = temp_dir("absent");
    std::fs::create_dir_all(ws.join("other")).unwrap();
    let got = block_on(svc_bound(&ws).on_get_skill_dirs());
    assert!(got.is_empty(), "无 skills 目录 → 空列表: {got:?}");
    let _ = std::fs::remove_dir_all(&ws);
}

#[test]
fn unbound_workspace_answers_empty() {
    let svc = WorkspaceService::new();
    let got = block_on(svc.on_get_skill_dirs());
    assert!(got.is_empty(), "未绑定工作区 → 空列表: {got:?}");
}

#[test]
fn file_named_skills_is_ignored() {
    let ws = temp_dir("file");
    std::fs::write(ws.join("skills"), "not a dir").unwrap();
    let got = block_on(svc_bound(&ws).on_get_skill_dirs());
    assert!(got.is_empty(), "同名普通文件应被忽略: {got:?}");
    let _ = std::fs::remove_dir_all(&ws);
}

#[test]
fn multiple_case_variants_all_returned_in_deterministic_order() {
    let ws = temp_dir("multi");
    std::fs::create_dir_all(ws.join("skills")).unwrap();
    std::fs::create_dir_all(ws.join("Skills")).unwrap();
    // 大小写不敏感文件系统（macOS/Windows 默认）只能落一个目录 —— 仅在
    // 盘上确实存在两个不同条目时验证多命中；排序稳定性无论如何都验。
    let both = std::fs::read_dir(&ws).unwrap().flatten().count() == 2;
    let got = block_on(svc_bound(&ws).on_get_skill_dirs());
    let got_again = block_on(svc_bound(&ws).on_get_skill_dirs());
    assert_eq!(got, got_again, "两次查询顺序一致");
    if both {
        assert_eq!(got.len(), 2, "多命中应全部返回: {got:?}");
        assert_eq!(
            got,
            vec![ws.join("Skills"), ws.join("skills")],
            "按文件名排序"
        );
    } else {
        assert_eq!(got.len(), 1, "大小写不敏感 fs 只能命中一个: {got:?}");
    }
    let _ = std::fs::remove_dir_all(&ws);
}

#[test]
fn adapter_returns_bound_workspace_skills() {
    let ws = temp_dir("adapter");
    crate::lifecycle::create_workspace_files(&ws).expect("测试根写 marker");
    let skills = ws.join("Skills");
    std::fs::create_dir_all(&skills).unwrap();
    block_on(async {
        let handle = app_core::tokio::runtime::Handle::current();
        let actor = spawn_service(&handle, || {}).expect("直起 workspace");
        let adapter = WorkspaceServiceAdapter(actor.clone());
        adapter
            .open(ws.clone())
            .await
            .expect("Open 合法工作区应成功");
        let skills_adapter = WorkspaceSkillsAdapter(actor.clone());
        let got = skills_adapter.skill_dirs().await;
        assert_eq!(got, vec![skills.clone()], "绑定后应回答 Skills 目录");
        actor.kill();
        // 不可达 → 空列表不报错（D2/D7：注入失败不阻断建会话）
        let empty = skills_adapter.skill_dirs().await;
        assert!(empty.is_empty(), "actor 停止后应折为空列表: {empty:?}");
    });
    let _ = std::fs::remove_dir_all(&ws);
}
