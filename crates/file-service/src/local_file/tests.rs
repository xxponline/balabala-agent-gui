//! task 1.2 测试：读文件 + 有效性校验并入回执口径。
//!
//! - 小文本 → `Ok`（三态回执 Ready 的内容面）
//! - 缺失 / 目录 / 权限 / 非文本 → 点名原因（Failed{reason} 的词汇面）

use super::read_text;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering};

/// 唯一临时文件（进程内计数防串；Drop 清理，权限位先复原）。
struct TempFile(PathBuf);

impl TempFile {
    fn new(name: &str, bytes: &[u8]) -> Self {
        static N: AtomicU32 = AtomicU32::new(0);
        let path = std::env::temp_dir().join(format!(
            "filesvc-{name}-{}-{}",
            std::process::id(),
            N.fetch_add(1, Ordering::Relaxed)
        ));
        std::fs::write(&path, bytes).expect("write temp file");
        Self(path)
    }
}

impl Drop for TempFile {
    fn drop(&mut self) {
        // 权限用例会置 0o000 —— 清理前复原（root 亦可删）
        let _ = std::fs::set_permissions(
            &self.0,
            std::fs::Permissions::from_mode(0o644),
        );
        let _ = std::fs::remove_file(&self.0);
    }
}

use std::os::unix::fs::PermissionsExt;

/// 唯一临时目录。
struct TempDir(PathBuf);

impl TempDir {
    fn new(name: &str) -> Self {
        static N: AtomicU32 = AtomicU32::new(0);
        let path = std::env::temp_dir().join(format!(
            "filesvc-{name}-{}-{}",
            std::process::id(),
            N.fetch_add(1, Ordering::Relaxed)
        ));
        std::fs::create_dir_all(&path).expect("mkdir temp dir");
        Self(path)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn no_progress(_: u8) {}

/// 小文本 → Ok（Ready 内容面）。
#[test]
fn small_text_reads_ok() {
    let f = TempFile::new("small", "hello, 世界\n".as_bytes());
    let got = read_text(&f.0, no_progress).expect("small text must read");
    assert_eq!(got, "hello, 世界\n");
}

/// 缺失 → 点名 `file not found`（Failed{reason} 词汇）。
#[test]
fn missing_file_names_reason() {
    let path = std::env::temp_dir().join("filesvc-definitely-missing-xyz");
    let err = read_text(&path, no_progress).expect_err("missing must fail");
    assert!(err.contains("file not found"), "got: {err}");
}

/// 目录 → `not a file`。
#[test]
fn directory_names_reason() {
    let d = TempDir::new("dir");
    let err = read_text(&d.0, no_progress).expect_err("dir must fail");
    assert!(err.contains("not a file"), "got: {err}");
}

/// 含 NUL → `not a text file`（绝不伪装空内容）。
#[test]
fn nul_byte_names_not_text() {
    let f = TempFile::new("nul", b"abc\x00def");
    let err = read_text(&f.0, no_progress).expect_err("nul must fail");
    assert!(err.contains("not a text file"), "got: {err}");
}

/// 非法 UTF-8 → `not a text file`。
#[test]
fn invalid_utf8_names_not_text() {
    let f = TempFile::new("utf8", &[0xff, 0xfe, 0x41]);
    let err = read_text(&f.0, no_progress).expect_err("bad utf8 must fail");
    assert!(err.contains("not a text file"), "got: {err}");
}

/// 权限拒绝 → `permission denied`（root 环境绕过 ACL ⇒ 读成功即退场）。
#[test]
fn permission_denied_names_reason() {
    let f = TempFile::new("perm", b"secret");
    std::fs::set_permissions(&f.0, std::fs::Permissions::from_mode(0o000))
        .expect("chmod 000");
    match read_text(&f.0, no_progress) {
        Err(err) => assert!(err.contains("permission denied"), "got: {err}"),
        // root 环境（ACL 被绕过）：chmod 探测不生效，退场不断言
        Ok(_) => {}
    }
}

/// 大文件（> 64 KiB 分块）→ 真实进度上报，单调不减、止于 99。
#[test]
fn large_file_reports_progress() {
    let payload = vec![b'a'; 300 * 1024];
    let f = TempFile::new("large", &payload);
    let mut pcts: Vec<u8> = Vec::new();
    let got = read_text(&f.0, |p| pcts.push(p)).expect("large must read");
    assert_eq!(got.len(), 300 * 1024);
    assert!(!pcts.is_empty(), "multi-chunk read must report progress");
    assert!(pcts.iter().all(|&p| p <= 99), "pcts: {pcts:?}");
    assert!(pcts.windows(2).all(|w| w[0] <= w[1]), "monotonic: {pcts:?}");
}

/// 小文件不报进度（快读无进度拍，Progress 仅 Pending 面）。
#[test]
fn small_file_no_progress() {
    let f = TempFile::new("small-p", b"tiny");
    let mut seen = 0u32;
    read_text(&f.0, |_| seen += 1).expect("read");
    assert_eq!(seen, 0, "small file must not emit progress");
}
