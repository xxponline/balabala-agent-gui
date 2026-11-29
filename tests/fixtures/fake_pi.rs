//! 假 pi 跨平台夹具（change fix-windows-test-baseline A）。
//!
//! 与被替换的 `fake-pi.sh` 行为对齐：启动时把 cwd 写进 `./pwd.txt`，
//! 然后循环读一行 JSON，抽 `"id":"…"` 回 success 响应。sleepy 变体由
//! **自身可执行文件名**含 `sleepy` 触发（产品 spawn 参数写死
//! `--mode rpc`，塞不进自定义 flag）。
//!
//! 由测试侧按需 `rustc` 编译（各测试站点的 `ensure_fake_pi`）——
//! 不把二进制进 git，也不依赖平台 shell。
use std::io::{BufRead, Write};

fn main() {
    let sleepy = std::env::current_exe()
        .ok()
        .and_then(|p| p.file_name().map(|n| n.to_string_lossy().into_owned()))
        .is_some_and(|n| n.contains("sleepy"));

    // 与 sh 版 `pwd > file` 等价：内容 = 启动时 cwd，位置 = cwd。
    let cwd = std::env::current_dir().unwrap_or_default();
    let mut f = std::fs::File::create("pwd.txt").expect("pwd.txt 应可创建");
    writeln!(f, "{}", cwd.display()).expect("pwd 应写出");
    drop(f);

    let stdin = std::io::stdin();
    for line in stdin.lock().lines() {
        let Ok(line) = line else { break };
        if sleepy {
            std::thread::sleep(std::time::Duration::from_secs(1));
        }
        let id = extract_id(&line);
        let resp =
            format!("{{\"type\":\"response\",\"id\":\"{id}\",\"success\":true,\"data\":{{}}}}");
        let stdout = std::io::stdout();
        let mut out = stdout.lock();
        writeln!(out, "{resp}").expect("响应应写出");
        out.flush().expect("响应应刷出");
    }
}

/// 与 sh 版 sed 同语义：`.*"id":"\([^"]*\)".*` → 取到下一个引号为止。
fn extract_id(line: &str) -> &str {
    const MARK: &str = "\"id\":\"";
    match line.find(MARK) {
        Some(i) => {
            let rest = &line[i + MARK.len()..];
            &rest[..rest.find('"').unwrap_or(rest.len())]
        }
        None => "",
    }
}
