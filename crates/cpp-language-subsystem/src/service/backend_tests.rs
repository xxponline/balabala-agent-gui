//! 后端纯函数测试（task 2.1 解析三路 / URI 编解码 / 源文件清点 /
//! wire 映射字段完备 — design D5/D9）。
//!
//! 解析测试不 spawn、不碰进程环境（PATH 作参数注入, design D12）——
//! 跨平台；执行位判定 unix 语义由 `make_stub` 补 chmod 覆盖。

use std::path::{Path, PathBuf};

use super::*;

/// 临时目录（pid 隔离）。
fn temp_dir(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("cpp-be-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("mkdir");
    dir
}

/// 造一个"可执行 clangd"（unix chmod +x；Windows 存在即可）。
fn make_stub(dir: &Path, name: &str) -> PathBuf {
    let p = dir.join(name);
    std::fs::write(&p, "#!/bin/sh\nexit 0\n").expect("write stub");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o755)).expect("chmod");
    }
    p
}

// ---------- task 2.1: 解析三路 ----------

#[test]
fn resolve_prefers_configured_dir() {
    let cfg = temp_dir("cfg-hit");
    let bin = make_stub(&cfg, "clangd");
    let got = resolve_clangd(Some(&cfg), "").expect("配置命中");
    assert_eq!(got.source, ClangdSource::Configured, "配置目录优先");
    assert_eq!(got.bin, bin);
    assert!(got.hint.is_none(), "命中无回落提示");
    let _ = std::fs::remove_dir_all(&cfg);
}

#[test]
fn resolve_falls_back_to_path_with_hint() {
    let missing = temp_dir("cfg-miss");
    let _ = std::fs::remove_dir_all(&missing); // 不存在的配置目录
    let path_dir = temp_dir("path-hit");
    let bin = make_stub(&path_dir, "clangd");

    let got = resolve_clangd(Some(&missing), path_dir.to_str().unwrap()).expect("回落 PATH");
    assert_eq!(got.source, ClangdSource::Path, "配置未命中 → PATH");
    assert_eq!(got.bin, bin);
    let hint = got.hint.expect("回落必须带提示 (spec: NOT be silent)");
    assert!(
        hint.contains("missed") && hint.contains("PATH"),
        "提示点名跳过: {hint}"
    );

    // 未配置（None）→ 同样 PATH, 但无提示。
    let got = resolve_clangd(None, path_dir.to_str().unwrap()).expect("纯 PATH");
    assert_eq!(got.source, ClangdSource::Path);
    assert!(got.hint.is_none(), "未配置不产生提示");

    let _ = std::fs::remove_dir_all(&path_dir);
}

#[test]
fn resolve_total_miss_errors() {
    let empty = temp_dir("empty");
    // 全落空: 无配置 + PATH 无产物。
    let err = resolve_clangd(None, empty.to_str().unwrap()).expect_err("应当失败");
    assert!(err.contains("clangd not found"), "错误文案风格: {err}");

    // 配置也落空: 错误点名两处。
    let missing = temp_dir("cfg-gone");
    let _ = std::fs::remove_dir_all(&missing);
    let err = resolve_clangd(Some(&missing), empty.to_str().unwrap()).expect_err("应当失败");
    assert!(
        err.contains("clangd not found") && err.contains("configured"),
        "错误点名配置与 PATH 双落空: {err}"
    );

    let _ = std::fs::remove_dir_all(&empty);
}

#[test]
fn resolve_supports_both_spellings() {
    // 双拼写: 只有 clangd.exe 也要找到 (task 2.1)。
    let dir = temp_dir("exe-spelling");
    let bin = make_stub(&dir, "clangd.exe");
    let got = resolve_clangd(Some(&dir), "").expect("双拼写");
    assert_eq!(got.bin, bin);
    // 无执行位 (unix) → 不算命中。
    #[cfg(unix)]
    {
        let noexec = temp_dir("noexec");
        std::fs::write(noexec.join("clangd"), "x").unwrap(); // 默认 644
        let err =
            resolve_clangd(Some(&noexec), noexec.to_str().unwrap()).expect_err("无执行位不可用");
        assert!(err.contains("clangd not found"), "{err}");
        let _ = std::fs::remove_dir_all(&noexec);
    }
    let _ = std::fs::remove_dir_all(&dir);
}

// ---------- URI 编解码 ----------

#[test]
fn uri_roundtrips_paths() {
    for raw in ["/ws/src/net.cpp", "/tmp/a b/c%d.cpp", "/tmp/中文/文件.cpp"] {
        let p = PathBuf::from(raw);
        let uri = path_to_uri(&p);
        assert!(uri.starts_with("file://"), "{uri}");
        assert!(!uri.contains(' '), "空白须编码: {uri}");
        assert_eq!(uri_to_path(&uri), p, "roundtrip: {raw}");
    }
    // Windows 形态解码。
    assert_eq!(
        uri_to_path("file:///C:/ws/a.cpp"),
        PathBuf::from("C:/ws/a.cpp")
    );
}

// ---------- 源文件清点 ----------

#[test]
fn collect_sources_counts_c_cpp_and_skips_hidden() {
    let dir = temp_dir("count");
    std::fs::create_dir_all(dir.join("src")).unwrap();
    std::fs::create_dir_all(dir.join(".git")).unwrap();
    std::fs::write(dir.join("src/a.cpp"), "x").unwrap();
    std::fs::write(dir.join("src/b.h"), "x").unwrap();
    std::fs::write(dir.join("c.c"), "x").unwrap();
    std::fs::write(dir.join("README.md"), "x").unwrap(); // 非源文件
    std::fs::write(dir.join(".hidden.cpp"), "x").unwrap(); // 隐藏文件跳过
    std::fs::write(dir.join(".git/config"), "x").unwrap(); // 隐藏目录跳过
    assert_eq!(collect_sources(&[dir.clone()]).len(), 3, "3 个源文件");
    assert!(collect_sources(&[]).is_empty(), "空 roots = 0");
    let _ = std::fs::remove_dir_all(&dir);
}

// ---------- wire 映射 (task 2.3 字段完备) ----------

#[test]
fn map_symbols_covers_fields_and_ranks() {
    let result: app_core::serde_json::Value = app_core::serde_json::from_str(
        r#"[
          {"name":"connect_extra","kind":12,"location":{"uri":"file:///ws/b.cpp","range":{"start":{"line":9,"character":0}}}},
          {"name":"connect","kind":12,"location":{"uri":"file:///ws/a.cpp","range":{"start":{"line":4,"character":9}}}},
          {"name":"CONNECT","kind":13,"location":{"uri":"file:///ws/c.cpp","range":{"start":{"line":0,"character":0}}}},
          {"name":"skip_me","kind":12,"location":{"uri":"file:///ws/d.cpp","range":{"start":{"line":1,"character":0}}}}
        ]"#,
    )
    .unwrap();
    let hits = map_symbols(Some(&result), "connect");
    // 字段完备: name/kind/file/line/col (LSP 0-based → 1-based)。
    let names: Vec<&str> = hits.iter().map(|h| h.name.as_str()).collect();
    // 精确级 (大小写不敏感) 两名并列在前, 前缀随后, 不匹配滤除。
    let mut top: Vec<&str> = names[..2].to_vec();
    top.sort();
    assert_eq!(top, vec!["CONNECT", "connect"], "精确级优先: {names:?}");
    assert_eq!(names[2], "connect_extra", "前缀随后: {names:?}");
    assert!(!names.contains(&"skip_me"), "{names:?}");
    let exact = hits
        .iter()
        .find(|h| h.name == "connect")
        .expect("connect 在场");
    assert_eq!(exact.kind, SymbolKind::Function, "kind 12 → Function");
    assert!(exact.file.ends_with("a.cpp"), "{:?}", exact.file);
    assert_eq!((exact.line, exact.col), (5, 10), "1-based 行列");

    // kind 分类覆盖: 13 → Variable, 2 → Module, 未知 → Unknown。
    let k = |n: u64| map_symbol_kind(Some(n));
    assert_eq!(k(13), SymbolKind::Variable);
    assert_eq!(k(2), SymbolKind::Module);
    assert_eq!(k(99), SymbolKind::Unknown);

    // 无 result / 空 → 空表。
    assert!(map_symbols(None, "x").is_empty());
    assert!(map_symbols(Some(&app_core::serde_json::json!([])), "x").is_empty());
}

#[test]
fn map_diagnostics_covers_fields_and_severity() {
    let params: app_core::serde_json::Value = app_core::serde_json::from_str(
        r#"{"uri":"file:///ws/a.cpp","diagnostics":[
          {"range":{"start":{"line":2,"character":7},"end":{"line":2,"character":8}},"severity":1,"message":"expected ';'",
           "extra":"ignored"},
          {"range":{"start":{"line":4,"character":0}},"severity":2,"message":"warn"},
          {"range":{"start":{"line":0,"character":0}},"message":"no severity"}
        ]}"#,
    )
    .unwrap();
    let diags = map_diagnostics(PathBuf::from("/ws/a.cpp"), &params);
    assert_eq!(diags.len(), 3, "三条全收");
    let d = &diags[0];
    assert_eq!(d.file, PathBuf::from("/ws/a.cpp"));
    assert_eq!((d.line, d.col), (3, 8), "1-based 行列");
    assert_eq!(d.severity, DiagnosticSeverity::Error, "1 → Error");
    assert_eq!(d.message, "expected ';'");
    assert_eq!(
        diags[1].severity,
        DiagnosticSeverity::Warning,
        "2 → Warning"
    );
    assert_eq!(
        diags[2].severity,
        DiagnosticSeverity::Info,
        "缺省 → Info (LSP: 由客户端解释)"
    );

    // 缺 uri / 缺 diagnostics → 空 (不 panic)。
    assert!(map_diagnostics(PathBuf::from("/x"), &app_core::serde_json::json!({})).is_empty());
}
