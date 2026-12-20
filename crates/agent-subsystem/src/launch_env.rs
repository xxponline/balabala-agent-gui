//! 会话 spawn 环境装配（change `fix-agent-spawn-path`；spec `agent-spawn-env`）。
//!
//! 背景：打包 `.app` 从 Finder 启动时 GUI 进程只有 launchd 最小 PATH，
//! 不含 nvm/bun 等用户工具链目录；pi 入口若是 `#!/usr/bin/env node` 脚本，
//! 子进程 shebang 解析找不到解释器立即退出，探活只看到
//! `transport: stdout closed`（真实死因在子进程 stderr，上游不透传）。
//!
//! 职责：spawn pi 前算出**补全后的 PATH**（[`augment`] 是唯一对外口）：
//! 1. **按需发现**（design D2）：仅当二进制是 `#!/usr/bin/env <interp>`
//!    脚本且 `interp` 在继承 PATH 中不可解析时，才跑用户 shell
//!    （`$SHELL -ilc`，design D3）取 login+interactive 的 PATH ——
//!    原生二进制（含测试假 pi）零 shell 副作用、零环境漂移；
//! 2. **合并**（design D4）：shell 目录在前、继承 PATH 去重追加、bin
//!    所在目录（含 symlink 真实目标目录）尾部去重；
//! 3. **降级**（design D5）：shell 发现任何失败只 `app_core::log::warn!` 一条
//!    （探测每进程至多一次、失败不重试），spawn 以继承环境照常进行。
//!
//! Windows 不走本路径（spec: Windows spawn path unchanged ——
//! [`augment`] 恒空，既有 `find_pi_on_path` 语义不受影响）。

use std::path::{Path, PathBuf};
use std::time::Duration;

/// PATH 分隔符（平台语义；Windows 测试也按此拼预期）。
fn sep() -> char {
    if cfg!(windows) {
        ';'
    } else {
        ':'
    }
}

/// 解析 `#!/usr/bin/env <interp>` 首行 shebang（纯函数，design D2）。
///
/// 功能: 只认首行恰为 `#!/usr/bin/env <单 token>` 的形态（前后可有
///       空白），其余一律回 `None`：多 token（如 `#!/usr/bin/env -S
///       node --flags`）、非 `/usr/bin/env` 路径（如 `#!/bin/sh`）、
///       无 shebang/二进制内容 —— 判据保守，宁可退化为今天行为
///       （不触发发现）也不误触发。
/// 输入: bytes —— 目标文件头部字节（调用方读 512B 足够）。
/// 输出: 解释器名（如 `node`）；形态不认回 `None`。
pub fn shebang_interpreter(bytes: &[u8]) -> Option<&str> {
    let first = bytes.split(|&b| b == b'\n').next().unwrap_or_default();
    let line = std::str::from_utf8(first).ok()?.trim_end_matches('\r');
    let rest = line.strip_prefix("#!")?.trim_start();
    // `/usr/bin/env` 后必须是空白分隔（`envnode` 不算）。
    let rest = rest.strip_prefix("/usr/bin/env")?;
    if !rest.starts_with([' ', '\t']) {
        return None;
    }
    let mut tokens = rest.split_whitespace();
    let interp = tokens.next()?;
    if tokens.next().is_some() {
        return None; // 多 token（-S 形态等）不认
    }
    Some(interp)
}

/// shebang 解释器是否在继承 PATH 中可解析（纯路径判据）。
fn interpreter_resolvable(interp: &str, inherited_path: &str) -> bool {
    inherited_path
        .split(sep())
        .filter(|d| !d.is_empty())
        .any(|dir| Path::new(dir).join(interp).is_file())
}

/// 是否需要 shell PATH 发现（design D2 按需判据）。
///
/// 功能: 只有「脚本形态且其 shebang 解释器在继承 PATH 中找不到」才
///       需要发现；原生二进制（含测试假 pi）、非 env-shebang、解释器
///       已可解析 → `false`（零 shell 副作用）。
/// 输入: bin_path —— 解析出的 pi 二进制（读文件自动跟 symlink）；
///       inherited_path —— GUI 进程继承的 PATH。
/// 输出: `true` = 应触发 shell 发现；读不到文件/无 shebang → `false`。
pub fn needs_shell_path(bin_path: &Path, inherited_path: &str) -> bool {
    let Ok(head) = read_head(bin_path) else {
        return false;
    };
    match shebang_interpreter(&head) {
        Some(interp) => !interpreter_resolvable(interp, inherited_path),
        None => false,
    }
}

/// 读文件头部 512B（shebang 判定足够；跟随 symlink 是 `fs::read` 语义）。
fn read_head(path: &Path) -> std::io::Result<Vec<u8>> {
    use std::io::Read;
    let mut buf = Vec::new();
    std::fs::File::open(path)?.take(512).read_to_end(&mut buf)?;
    Ok(buf)
}

/// pi 二进制自身目录集（spec: PATH augmentation includes the pi
/// binary's own directory）。
/// 功能: bin 所在目录 + symlink 逐层解出的真实目标所在目录（含中间
///       跳的目录——兄弟工具可能住任一跳旁）。
/// 输入: bin_path —— 解析出的 pi 二进制路径。
/// 输出: 去重后的目录序列（出现顺序：bin 目录先、链上目标依次；
///       跳数封顶 32 防环；解不出的层安全跳过）。
pub fn bin_dirs(bin_path: &Path) -> Vec<PathBuf> {
    let mut out: Vec<PathBuf> = Vec::new();
    let mut push = |p: &Path| {
        if let Some(dir) = p.parent()
            && !dir.as_os_str().is_empty()
            && !out.contains(&dir.to_path_buf())
        {
            out.push(dir.to_path_buf());
        }
    };
    push(bin_path);
    // symlink 逐层解（canonicalize 一步到位但丢失中间跳目录，故手解）。
    let mut cur = bin_path.to_path_buf();
    for _ in 0..32 {
        let Ok(target) = std::fs::read_link(&cur) else {
            break; // 非 symlink（或解不出）= 链终
        };
        // 相对链接目标相对链接所在目录解析。
        let target = if target.is_absolute() {
            target
        } else {
            cur.parent().unwrap_or(Path::new("")).join(target)
        };
        push(&target);
        cur = target;
    }
    out
}

// ---------- shell PATH 发现（IO 面，design D3；每进程至多一次） ----------

/// 哨兵：RS（`\x1e`，不可见控制符）—— shell 启动文件可往 stdout 打噪音，
/// 哨兵间内容才是 PATH（不用 NUL：`printf '\0'` 各 shell 语义不一）。
const SENTINEL_TAG: &str = "PI_PATH";

/// 从探测输出提取哨兵间的 PATH（纯函数；噪音隔离）。
///
/// 输入: stdout 全文（含 shell 启动文件噪音）。
/// 输出: 哨兵包裹的 PATH 串；哨兵缺失/空内容/多义（未闭合）回 `None`。
fn extract_payload(stdout: &str) -> Option<String> {
    let open = format!("\x1e{SENTINEL_TAG}\x1e");
    let start = stdout.find(&open)? + open.len();
    let rest = &stdout[start..];
    let end = rest.find('\x1e')?;
    let payload = &rest[..end];
    (!payload.is_empty()).then(|| payload.to_string())
}

/// 跑一次探测子进程（注入式：生产注入 `$SHELL -ilc`，测试注入假命令）。
///
/// 功能: 起子进程（stdin 空、stdout 捕获、stderr 丢弃），限时等退出
///       （超时 kill）；退出码非零/超时/产出不可用 → `None`。
/// 输入: cmd —— 已带参数的命令；timeout —— 等待上限。
/// 输出: 提取出的 PATH；任何失败回 `None`（调用方按设计降级）。
fn run_probe(mut cmd: std::process::Command, timeout: Duration) -> Option<String> {
    use std::io::Read;
    use std::process::Stdio;
    use std::time::Instant;

    let mut child = cmd
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    // try_wait 轮询 + 超时 kill（无 wait_timeout 依赖）。
    let deadline = Instant::now() + timeout;
    loop {
        match child.try_wait() {
            Ok(Some(status)) => {
                if !status.success() {
                    return None;
                }
                break;
            }
            Ok(None) if Instant::now() < deadline => {
                std::thread::sleep(Duration::from_millis(10));
            }
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                return None;
            }
        }
    }
    let mut out = String::new();
    child.stdout.take()?.read_to_string(&mut out).ok()?;
    extract_payload(&out)
}

/// shell 文件名是否 POSIX 族（纯函数；`zsh-5.9` 等带版本尾也认）。
///
/// fish/nushell 等 `-ilc`/`$PATH` 语义不同，猜错比不猜危险 ——
/// 非 POSIX 族直接判失败走降级（design D3）。
fn is_posix_family(shell: &Path) -> bool {
    let name = shell
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let base = name.split('-').next().unwrap_or_default();
    matches!(base, "sh" | "bash" | "zsh" | "dash" | "ksh" | "ash")
}

fn is_executable(path: &Path) -> bool {
    let Ok(meta) = std::fs::metadata(path) else {
        return false;
    };
    if !meta.is_file() {
        return false;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        meta.permissions().mode() & 0o111 != 0
    }
    #[cfg(not(unix))]
    {
        true
    }
}

/// 选定探测用 shell（纯决策 + 存在性判据；`shell_env` 注入 $SHELL 值）。
///
/// 功能: `$SHELL` 非空且 POSIX 族且可执行 → 用它；`$SHELL` 空/不可
///       执行 → 回退（macOS `/bin/zsh`，其余 `/bin/sh`，由调用方给）；
///       非 POSIX 族 → `None`（判失败走降级，不回退）。
fn pick_shell(shell_env: Option<&str>, fallback: &Path) -> Option<PathBuf> {
    if let Some(s) = shell_env.filter(|s| !s.is_empty()) {
        let p = PathBuf::from(s);
        if !is_posix_family(&p) {
            return None;
        }
        if is_executable(&p) {
            return Some(p);
        }
    }
    is_executable(fallback).then(|| fallback.to_path_buf())
}

/// 探测超时（design D3：5s 封顶 + kill）。
const PROBE_TIMEOUT: Duration = Duration::from_secs(5);

/// 跑一次 shell PATH 发现（进程内**至多一次**，含失败）——[ `probe_cached` ]
/// 的生产探针；结果由 [`augment`] 消费。
fn probe_shell_path() -> Option<String> {
    let shell_env = std::env::var("SHELL").ok();
    let fallback = if cfg!(target_os = "macos") {
        Path::new("/bin/zsh")
    } else {
        Path::new("/bin/sh")
    };
    let shell = pick_shell(shell_env.as_deref(), fallback)?;
    let mut cmd = std::process::Command::new(&shell);
    cmd.arg("-ilc").arg(format!(
        "printf '\\036{SENTINEL_TAG}\\036%s\\036' \"$PATH\""
    ));
    run_probe(cmd, PROBE_TIMEOUT)
}

/// 探测结果缓存（含失败——`get_or_init` 恰好初始化一次，失败也记住，
/// 不重试；spec: Discovery failure is remembered）。
///
/// 泛化探针注入：生产走 [`probe_shell_path`] + 静态槽，测试自带槽计数。
fn probe_cached(
    cell: &std::sync::OnceLock<Option<String>>,
    probe: impl FnOnce() -> Option<String>,
) -> Option<String> {
    cell.get_or_init(probe).clone()
}

/// 进程内唯一 shell PATH 槽（design D3）。
static SHELL_PATH: std::sync::OnceLock<Option<String>> = std::sync::OnceLock::new();

/// 对外观测口（spec: at most once 的取证缝）：返回是否已探测过。
pub fn shell_path_probed() -> bool {
    SHELL_PATH.get().is_some()
}

/// spawn 环境装配唯一对外口（spec `agent-spawn-env`）。
///
/// 功能: 按需（design D2）算出注入子进程的 env 对。
/// 输入: bin —— 解析出的 pi 二进制路径。
/// 输出: 追加到 spawn env 的 `(名, 值)` 对：Windows 恒空（spec:
///       Windows spawn path unchanged）；非 Windows 至多一个
///       `("PATH", merged)`。不碰进程全局 env。
pub fn augment(bin: &str) -> Vec<(String, String)> {
    augment_inner(
        Path::new(bin),
        &std::env::var("PATH").unwrap_or_default(),
        || probe_cached(&SHELL_PATH, probe_shell_path),
    )
}

/// [`augment`] 的注入核心（纯判据 + 注入探针，测试零副作用面）。
///
/// 三分支（spec）：不需要发现 → 不跑探针、只补 bin 目录；发现成功 →
/// shell+继承+bin 目录合并；发现失败 → `app_core::log::warn!` 一条 + 同降级合并
/// （spec: 只进日志不弹 notice）。探针至多调一次（调用方缓存负责）。
fn augment_inner(
    bin: &Path,
    inherited_path: &str,
    probe: impl FnOnce() -> Option<String>,
) -> Vec<(String, String)> {
    if cfg!(windows) {
        return Vec::new();
    }
    let dirs = bin_dirs(bin);
    let shell_path = if needs_shell_path(bin, inherited_path) {
        match probe() {
            Some(sp) => sp,
            None => {
                app_core::log::warn!(
                    "shell PATH 发现失败（{} 解释器不在继承 PATH）：会话以继承环境 spawn，agent 工具链可能找不到",
                    bin.display()
                );
                String::new()
            }
        }
    } else {
        String::new()
    };
    let merged = merge_path(&shell_path, inherited_path, &dirs);
    vec![("PATH".to_string(), merged)]
}

/// 合并补全后的 PATH（纯函数，design D4）。
///
/// 功能: 产出注入子进程的 PATH 字符串。
/// 输入: shell_path —— 用户 shell 发现的 PATH（失败/未触发传空串）；
///       inherited_path —— GUI 进程继承的 PATH；bin_dirs —— pi 二进制
///       所在目录（含 symlink 真实目标目录，[`bin_dirs`]）。
/// 输出: 目录序列 = shell 目录在前 → 继承目录追加 → bin 目录尾部；
///       全程按**字符串首次出现胜出**去重、空段丢弃。
pub fn merge_path(shell_path: &str, inherited_path: &str, bin_dirs: &[PathBuf]) -> String {
    let mut out: Vec<String> = Vec::new();
    let push = |dir: &str, out: &mut Vec<String>| {
        if !dir.is_empty() && !out.iter().any(|d| d == dir) {
            out.push(dir.to_string());
        }
    };
    for dir in shell_path.split(sep()) {
        push(dir, &mut out);
    }
    for dir in inherited_path.split(sep()) {
        push(dir, &mut out);
    }
    for dir in bin_dirs {
        push(&dir.to_string_lossy(), &mut out);
    }
    out.join(&sep().to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn s(list: &[&str]) -> String {
        list.join(&sep().to_string())
    }

    /// 顺序：shell 在前、继承追加、bin 尾部；去重首次出现胜出。
    #[test]
    fn merge_orders_shell_then_inherited_then_bin_dirs() {
        let dirs = vec![PathBuf::from("/bin-dir"), PathBuf::from("/shell/a")];
        let got = merge_path(
            &s(&["/shell/a", "/shell/b"]),
            &s(&["/inherited", "/shell/a"]),
            &dirs,
        );
        assert_eq!(got, s(&["/shell/a", "/shell/b", "/inherited", "/bin-dir"]));
    }

    /// 空输入：三源全空 → 空串；单源空不影响其余。
    #[test]
    fn merge_handles_empty_inputs() {
        assert_eq!(merge_path("", "", &[]), "");
        let dirs = vec![PathBuf::from("/d")];
        assert_eq!(merge_path("", &s(&["/a"]), &dirs), s(&["/a", "/d"]));
        assert_eq!(merge_path("/s", "", &[]), s(&["/s"]));
    }

    /// 空段丢弃（`::` / 首尾分隔符不产生空目录项）。
    #[test]
    fn merge_drops_empty_segments() {
        let got = merge_path(
            &s(&["", "/a", "", ""]),
            &s(&["", "/b", ""]),
            &[],
        );
        assert_eq!(got, s(&["/a", "/b"]));
    }

    // ---------- shebang 判定（task 1.2） ----------

    /// 认 `#!/usr/bin/env <单 token>`（含空白宽容），回解释器名。
    #[test]
    fn shebang_recognizes_env_single_token() {
        assert_eq!(
            shebang_interpreter(b"#!/usr/bin/env node\nconsole.log(1)\n"),
            Some("node")
        );
        assert_eq!(
            shebang_interpreter(b"#! /usr/bin/env   bun\r\nrest"),
            Some("bun")
        );
    }

    /// 其余形态回 None：-S 多 token、非 env 路径、无 shebang、二进制。
    #[test]
    fn shebang_rejects_other_forms() {
        assert_eq!(
            shebang_interpreter(b"#!/usr/bin/env -S node --flags\n"),
            None
        );
        assert_eq!(shebang_interpreter(b"#!/bin/sh\necho hi\n"), None);
        assert_eq!(shebang_interpreter(b"console.log(1)\n"), None);
        assert_eq!(shebang_interpreter(&[0x7f, b'E', b'L', b'F', 0, 1, 2]), None);
        assert_eq!(shebang_interpreter(b"#!/usr/bin/envnode\n"), None);
    }

    /// 每测独享目录（pid + 纳秒）。
    fn temp_dir(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "launch-env-{tag}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    /// 缺解释器 → 需要发现；解释器在继承 PATH 中 → 不需要。
    #[test]
    fn needs_shell_path_depends_on_interpreter_resolvability() {
        let dir = temp_dir("needs");
        let script = dir.join("pi");
        std::fs::write(&script, b"#!/usr/bin/env pi-test-interp\n").unwrap();
        let empty = temp_dir("empty");
        let empty_path = empty.to_str().unwrap();

        // 解释器不在继承 PATH → 需要发现
        assert!(needs_shell_path(&script, empty_path));

        // 把解释器放进继承 PATH → 不需要发现
        std::fs::write(empty.join("pi-test-interp"), b"#!/bin/sh\n").unwrap();
        assert!(!needs_shell_path(&script, empty_path));
    }

    /// 原生二进制 / 非 env 形态 / 文件缺失 → 不触发。
    #[test]
    fn needs_shell_path_skips_native_and_unknown_forms() {
        let dir = temp_dir("skip");
        let native = dir.join("native-pi");
        std::fs::write(&native, [0x7f, b'E', b'L', b'F', 0, 1, 2]).unwrap();
        assert!(!needs_shell_path(&native, "/nonexistent-xyz"));

        let sh = dir.join("sh-pi");
        std::fs::write(&sh, b"#!/bin/sh\necho hi\n").unwrap();
        assert!(!needs_shell_path(&sh, "/nonexistent-xyz"));

        assert!(!needs_shell_path(&dir.join("missing"), "/nonexistent-xyz"));
    }

    /// shebang 判定跟 symlink 读真实目标首行（读文件即跟链）。
    #[test]
    fn needs_shell_path_reads_through_symlink() {
        let real_dir = temp_dir("real");
        let link_dir = temp_dir("link");
        let real = real_dir.join("cli.js");
        std::fs::write(&real, b"#!/usr/bin/env pi-test-interp-2\n").unwrap();
        #[cfg(unix)]
        std::os::unix::fs::symlink(&real, link_dir.join("pi")).unwrap();
        #[cfg(windows)]
        std::os::windows::fs::symlink_file(&real, link_dir.join("pi")).unwrap();

        assert!(needs_shell_path(&link_dir.join("pi"), "/nonexistent-xyz"));
    }

    // ---------- bin 目录集（task 1.3） ----------

    /// 直接路径：只有 bin 自身目录。
    #[test]
    fn bin_dirs_direct_path_yields_own_dir() {
        let dir = temp_dir("bindirs");
        let bin = dir.join("pi");
        std::fs::write(&bin, b"#!/usr/bin/env node\n").unwrap();
        assert_eq!(bin_dirs(&bin), vec![dir.clone()]);
    }

    /// 两级 symlink：bin 目录 + 两跳目标目录都在、顺序在前、去重。
    #[test]
    fn bin_dirs_two_level_symlink_covers_all_hop_dirs() {
        let a = temp_dir("hop-a");
        let b = temp_dir("hop-b");
        let c = temp_dir("hop-c");
        let real = c.join("cli.js");
        std::fs::write(&real, b"#!/usr/bin/env node\n").unwrap();
        // a/pi -> b/mid -> c/cli.js（绝对链接）
        let link = |from: &Path, to: &Path| {
            #[cfg(unix)]
            std::os::unix::fs::symlink(to, from).unwrap();
            #[cfg(windows)]
            std::os::windows::fs::symlink_file(to, from).unwrap();
        };
        link(&b.join("mid"), &real);
        link(&a.join("pi"), &b.join("mid"));

        assert_eq!(bin_dirs(&a.join("pi")), vec![a.clone(), b.clone(), c.clone()]);
    }

    /// 相对链接目标相对链接目录解析。
    #[test]
    fn bin_dirs_resolves_relative_symlink_against_link_dir() {
        let a = temp_dir("rel-a");
        let b = temp_dir("rel-b");
        std::fs::create_dir_all(&b).unwrap();
        std::fs::write(b.join("cli.js"), b"#!/usr/bin/env node\n").unwrap();
        #[cfg(unix)]
        std::os::unix::fs::symlink("../rel-b-inner/cli.js", a.join("pi")).unwrap();
        #[cfg(windows)]
        std::os::windows::fs::symlink_file("../rel-b-inner/cli.js", a.join("pi")).unwrap();
        // 目标不存在也没关系：目录集只看路径形态（跳到 rel-b-inner）。
        let got = bin_dirs(&a.join("pi"));
        assert_eq!(got.first(), Some(&a.clone()));
        // 相对解出的路径带 `..` 不做归一化，按尾段判（跳目录在场）。
        assert!(got.iter().any(|d| d.ends_with("rel-b-inner")), "got: {got:?}");
        let _ = b; // 锚定 temp 基目录存在
    }

    // ---------- shell PATH 发现（task 2.1） ----------

    /// 哨兵提取：包裹内容提出；未闭合/缺失/空 → None。
    #[test]
    fn extract_payload_pulls_sentinel_wrapped_path() {
        assert_eq!(
            extract_payload("\x1ePI_PATH\x1e/a:/b\x1e"),
            Some("/a:/b".to_string())
        );
        assert_eq!(extract_payload("no sentinel here"), None);
        assert_eq!(extract_payload("\x1ePI_PATH\x1e/a"), None); // 未闭合
        assert_eq!(extract_payload("\x1ePI_PATH\x1e\x1e"), None); // 空内容
    }

    /// 噪音隔离：哨兵外的 stdout（启动文件打印）不污染提取。
    #[test]
    fn extract_payload_isolates_noise_around_sentinel() {
        let noisy = "Last login: Mon\nwelcome to zsh\n\x1ePI_PATH\x1e/x:/y\x1e\nmore noise";
        assert_eq!(extract_payload(noisy), Some("/x:/y".to_string()));
    }

    /// 注入假命令跑通 run_probe：提取 + 非零退出 → None。
    #[test]
    fn run_probe_extracts_and_rejects_nonzero_exit() {
        let mut ok = std::process::Command::new("sh");
        ok.arg("-c")
            .arg("printf 'noise\\n'; printf '\\036PI_PATH\\036/p1:/p2\\036'");
        assert_eq!(
            run_probe(ok, Duration::from_secs(5)),
            Some("/p1:/p2".to_string())
        );

        let mut bad = std::process::Command::new("sh");
        bad.arg("-c")
            .arg("printf '\\036PI_PATH\\036/x\\036'; exit 3");
        assert_eq!(run_probe(bad, Duration::from_secs(5)), None);
    }

    /// 超时 kill：慢命令到点被杀回 None（且不拖住测试）。
    #[test]
    fn run_probe_kills_on_timeout() {
        let mut slow = std::process::Command::new("sh");
        slow.arg("-c").arg("sleep 30");
        let t0 = std::time::Instant::now();
        assert_eq!(run_probe(slow, Duration::from_millis(200)), None);
        assert!(t0.elapsed() < Duration::from_secs(5), "应被超时 kill");
    }

    /// 失败缓存：探针失败也只跑一次（不重试）。
    #[test]
    fn probe_cached_remembers_failure_without_retry() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        let cell = std::sync::OnceLock::new();
        let calls = AtomicUsize::new(0);
        let probe = || {
            calls.fetch_add(1, Ordering::SeqCst);
            None
        };
        assert_eq!(probe_cached(&cell, probe), None);
        assert_eq!(
            probe_cached(&cell, || -> Option<String> { unreachable!("不应重试") }),
            None
        );
        assert_eq!(calls.load(Ordering::SeqCst), 1, "失败也只探一次");
    }

    /// 成功缓存：第二次拿同一值不再跑探针。
    #[test]
    fn probe_cached_reuses_success() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        let cell = std::sync::OnceLock::new();
        let calls = AtomicUsize::new(0);
        let probe = || {
            calls.fetch_add(1, Ordering::SeqCst);
            Some("/s".to_string())
        };
        assert_eq!(probe_cached(&cell, probe), Some("/s".to_string()));
        assert_eq!(
            probe_cached(&cell, || -> Option<String> { unreachable!("不应重探") }),
            Some("/s".to_string())
        );
        assert_eq!(calls.load(Ordering::SeqCst), 1);
    }

    /// shell 选定：POSIX 族可用则用，空/不可执行回退，非 POSIX 判失败。
    #[test]
    fn pick_shell_falls_back_and_rejects_non_posix() {
        let dir = temp_dir("shell");
        let fallback = dir.join("fallback-sh");
        std::fs::write(&fallback, b"#!/bin/sh\n").unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mut p = std::fs::metadata(&fallback).unwrap().permissions();
            p.set_mode(0o755);
            std::fs::set_permissions(&fallback, p).unwrap();
        }

        // $SHELL 指向可执行 POSIX shell → 用它
        let sh = dir.join("zsh");
        std::fs::write(&sh, b"#!/bin/sh\n").unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mut p = std::fs::metadata(&sh).unwrap().permissions();
            p.set_mode(0o755);
            std::fs::set_permissions(&sh, p).unwrap();
        }
        assert_eq!(
            pick_shell(Some(sh.to_str().unwrap()), &fallback),
            Some(sh.clone())
        );

        // $SHELL 空 → 回退
        assert_eq!(pick_shell(Some(""), &fallback), Some(fallback.clone()));
        assert_eq!(pick_shell(None, &fallback), Some(fallback.clone()));

        // fish → 判失败（不回退）
        let fish = dir.join("fish");
        std::fs::write(&fish, b"#!/bin/sh\n").unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mut p = std::fs::metadata(&fish).unwrap().permissions();
            p.set_mode(0o755);
            std::fs::set_permissions(&fish, p).unwrap();
        }
        assert_eq!(pick_shell(Some(fish.to_str().unwrap()), &fallback), None);

        // 不可执行（文件名仍 POSIX 族）→ 回退
        let noexec = dir.join("bash-noexec");
        std::fs::write(&noexec, b"#!/bin/sh\n").unwrap();
        #[cfg(unix)]
        assert_eq!(
            pick_shell(Some(noexec.to_str().unwrap()), &fallback),
            Some(fallback.clone())
        );
    }

    /// 版本尾 shell 名也认（zsh-5.9）。
    #[test]
    fn posix_family_accepts_versioned_names() {
        assert!(is_posix_family(Path::new("/usr/local/bin/zsh-5.9")));
        assert!(is_posix_family(Path::new("/bin/bash")));
        assert!(!is_posix_family(Path::new("/usr/local/bin/fish")));
        assert!(!is_posix_family(Path::new("/opt/nu")));
    }

    // ---------- 组装对外口（task 2.2） ----------

    /// 不触发分支：原生二进制 → 探针零调用，仍补 bin 目录。
    #[test]
    fn augment_skips_probe_when_no_discovery_needed() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        let dir = temp_dir("aug-skip");
        let bin = dir.join("native-pi");
        std::fs::write(&bin, [0x7f, b'E', b'L', b'F']).unwrap();
        let calls = AtomicUsize::new(0);

        let env = augment_inner(&bin, &s(&["/inherited"]), || {
            calls.fetch_add(1, Ordering::SeqCst);
            Some("/shell".to_string())
        });

        assert_eq!(calls.load(Ordering::SeqCst), 0, "原生二进制不跑探针");
        assert_eq!(env.len(), 1);
        assert_eq!(env[0].0, "PATH");
        assert_eq!(env[0].1, s(&["/inherited", &dir.to_string_lossy()]));
    }

    /// 触发+成功：shell PATH 在前、继承追加、bin 目录尾部。
    #[test]
    fn augment_merges_shell_path_when_discovery_succeeds() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        let dir = temp_dir("aug-merge");
        let bin = dir.join("pi");
        std::fs::write(&bin, b"#!/usr/bin/env aug-test-interp\n").unwrap();
        let calls = AtomicUsize::new(0);

        let env = augment_inner(&bin, &s(&["/inherited"]), || {
            calls.fetch_add(1, Ordering::SeqCst);
            Some(s(&["/toolchain", "/inherited"]))
        });

        assert_eq!(calls.load(Ordering::SeqCst), 1, "探针恰一次");
        assert_eq!(env.len(), 1);
        assert_eq!(
            env[0].1,
            s(&[
                "/toolchain",
                "/inherited",
                &dir.to_string_lossy(),
            ])
        );
    }

    /// 触发+降级：探针失败 → 同样补 bin 目录、继承不丢（warn 走日志）。
    #[test]
    fn augment_degrades_to_inherited_when_discovery_fails() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        let dir = temp_dir("aug-degrade");
        let bin = dir.join("pi");
        std::fs::write(&bin, b"#!/usr/bin/env aug-test-interp-2\n").unwrap();
        let calls = AtomicUsize::new(0);

        let env = augment_inner(&bin, &s(&["/inherited"]), || {
            calls.fetch_add(1, Ordering::SeqCst);
            None
        });

        assert_eq!(calls.load(Ordering::SeqCst), 1);
        assert_eq!(env.len(), 1);
        assert_eq!(
            env[0].1,
            s(&["/inherited", &dir.to_string_lossy()])
        );
    }
}
