//! 假 pi 跨平台夹具（change fix-windows-test-baseline A）。
//!
//! 与被替换的 `fake-pi.sh` 行为对齐：启动时把 cwd 写进 `./pwd.txt`，
//! 然后循环读一行 JSON，抽 `"id":"…"` 回 success 响应。sleepy 变体由
//! **自身可执行文件名**含 `sleepy` 触发（产品 spawn 参数写死
//! `--mode rpc`，塞不进自定义 flag）。
//!
//! rpc 模式（文件名含 `rpc`；change fix-nonmacos-embed-test-compile
//! 返工——原 `fake-pi-rpc.sh` 系 POSIX 脚本，Windows spawn 报
//! os error 193）：四个 sh 变体（plain/tagged/restore/selection）逐字
//! 协议移植到本 exe。行为由**会话根（cwd）标记文件**配置，测试侧
//! writer 写标记 + 返回本 exe 路径进 `.rpc_bin`：
//! - `rpc-mode`: `restore` | `selection` | `streaming` | `idle` |
//!   `natural-exit`（缺省 = plain/tagged；`streaming` 的 get_state 恒回
//!   `isStreaming:true`——活动位探活种子用；`idle` 的 get_state 回双 false——
//!   退出意图 e2e 零弹框用；`natural-exit` 收到 prompt 即进程结束——
//!   "pi 自退"场景用）
//! - `rpc-tag`: 标签（tagged 的 delta/end、restore 的 state 命名）
//! - `rpc-pairs`: restore 的 get_messages 历史对数
//! - `rpc-slow`: 存在 = 慢尾（tagged 主循环内联 sleep1；restore 后台 2s）
//!
//! 由测试侧按需 `rustc` 编译（各测试站点的 `ensure_fake_pi`）——
//! 不把二进制进 git，也不依赖平台 shell。
use std::io::{BufRead, Write};

fn main() {
    let is_rpc = std::env::current_exe()
        .ok()
        .and_then(|p| p.file_name().map(|n| n.to_string_lossy().into_owned()))
        .is_some_and(|n| n.contains("rpc"));
    if is_rpc {
        rpc_main();
        return;
    }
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

/// RPC 模式主循环（协议对齐原 `.sh` 四变体：sed 贪婪抽**最后一个**
/// id/type、行 JSON 应答、prompt 流式序列与慢尾时序）。
fn rpc_main() {
    let cwd = std::env::current_dir().unwrap_or_default();
    let marker = |name: &str| std::fs::read_to_string(cwd.join(name)).ok();
    let mode = marker("rpc-mode")
        .map(|s| s.trim().to_string())
        .unwrap_or_default();
    let tag = marker("rpc-tag")
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());
    let pairs: usize = marker("rpc-pairs")
        .and_then(|s| s.trim().parse().ok())
        .unwrap_or(0);
    let slow = cwd.join("rpc-slow").exists();
    // 工具桥装配取证 (change add-agent-ask-tool task 2.2): 标记存在 = 先把
    // argv 与桥 env 落盘 (argv.txt / bridge-env.txt) 再进应答循环 ——
    // spawn 的探活要等应答, 故探活返回时取证必已落盘 (时序确定)。
    if cwd.join("rpc-bridge-dump").exists() {
        let argv = std::env::args().collect::<Vec<_>>().join("\n");
        let _ = std::fs::write(cwd.join("argv.txt"), argv);
        let addr = std::env::var("PI_SHELL_TOOL_BRIDGE_ADDR").unwrap_or_default();
        let token = std::env::var("PI_SHELL_TOOL_BRIDGE_TOKEN").unwrap_or_default();
        let _ = std::fs::write(cwd.join("bridge-env.txt"), format!("{addr}|{token}"));
    }
    // spawn 环境取证 (change fix-agent-spawn-path): 标记存在 = 把子进程
    // 实收 PATH 落盘 (path-env.txt) —— 时序保证同上 (探活应答前已落盘)。
    if cwd.join("rpc-env-dump").exists() {
        let path = std::env::var("PATH").unwrap_or_default();
        let _ = std::fs::write(cwd.join("path-env.txt"), path);
    }
    if mode == "restore" || mode == "selection" {
        // 原 `echo $$ > pi.pid`（进程未重启判据：会话内稳定、重启变值）
        let _ = std::fs::write(cwd.join("pi.pid"), std::process::id().to_string());
    }
    let mut log = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(cwd.join("pi-cmds.log"))
        .ok();
    let mut state_n: u32 = 0;
    // 会话内 prompt 轮次（selection 变体用：每轮流式文本唯一，
    // 测试才能用固定标记判定"本轮输出已落地"）。
    let mut turn_n: u32 = 0;
    let stdin = std::io::stdin();
    for line in stdin.lock().lines() {
        let Ok(line) = line else { break };
        if let Some(l) = log.as_mut() {
            let _ = writeln!(l, "{line}");
            let _ = l.flush();
        }
        let id = greedy(&line, "\"id\":\"");
        let cmd = greedy(&line, "\"type\":\"");
        match mode.as_str() {
            "streaming" => {
                // 活动位探活种子（change activity-badge-and-quit-intent
                // task 1.3）：get_state 恒 isStreaming=true → 上游
                // Activity::from_probe 播种为忙；其余命令空 data 应答。
                match cmd.as_str() {
                    "get_state" => emit(&resp(
                        &id,
                        r#"{"isStreaming":true,"isCompacting":false}"#,
                    )),
                    _ => emit(&resp(&id, "{}")),
                }
            }
            // 退出意图 e2e 种子（task 4.4）：get_state 双 false → 宿主
            // ask_idle 回 Some(true) → 退出路径零弹框；其余命令走 plain。
            "idle" if cmd == "get_state" => emit(&resp(
                &id,
                r#"{"model":{"name":"StubModel-9"},"isStreaming":false,"isCompacting":false}"#,
            )),
            // 自然自退（task 5.2 场景: Subprocess exits on its own）：
            // 收到 prompt 即进程结束 —— pi 自退同途（Closed → exited）。
            "natural-exit" => match cmd.as_str() {
                "get_state" => emit(&resp(
                    &id,
                    r#"{"model":{"name":"StubModel-9"},"isStreaming":false,"isCompacting":false}"#,
                )),
                "prompt" => std::process::exit(0),
                _ => emit(&resp(&id, "{}")),
            },
            "restore" => match cmd.as_str() {
                "get_state" => {
                    state_n += 1;
                    emit(&resp(
                        &id,
                        &format!(
                            r#"{{"model":{{"name":"{}-state-{state_n}"}}}}"#,
                            tag.as_deref().unwrap_or("")
                        ),
                    ));
                }
                "get_messages" => {
                    emit(&resp(
                        &id,
                        &format!(r#"{{"messages":[{}]}}"#, restore_msgs(pairs)),
                    ));
                }
                "prompt" => {
                    let tag = tag.as_deref().unwrap_or("");
                    emit(START);
                    emit(&update(&format!("{tag}-p1")));
                    let p2 = update("-p2");
                    let end = end(&format!("{tag}-p1-p2"));
                    if slow {
                        // 原 sh 后台子 shell：主循环保持应答，尾段押 2s
                        std::thread::spawn(move || {
                            std::thread::sleep(std::time::Duration::from_secs(2));
                            emit(&p2);
                            emit(&end);
                        });
                    } else {
                        emit(&p2);
                        emit(&end);
                    }
                }
                _ => emit(&resp(&id, "{}")),
            },
            "selection" => match cmd.as_str() {
                "get_messages" => emit(&resp(&id, SELECTION_MSGS)),
                "prompt" => {
                    // 原 sh: prompt 先回无 data 的 response 再开流
                    //
                    // 文本带轮次号（`-t{n}`）：同一会话的每轮流式内容互不相同，
                    // 测试才能用固定标记判定"本轮输出已落地"。同文（历史实现）
                    // 下无法区分，且上游对迟到收束会复用末条 assistant 条目，
                    // 条目数不随轮次增长 —— 两种手段都会失效。
                    turn_n += 1;
                    let turn = turn_n;
                    emit(&format!(
                        r#"{{"type":"response","id":"{id}","success":true}}"#
                    ));
                    emit(START);
                    emit(&update(&format!("流式 in-flight-t{turn}")));
                    std::thread::spawn(move || {
                        std::thread::sleep(std::time::Duration::from_secs(1));
                        emit(&update(&format!("-tail-t{turn}")));
                        emit(&end(&format!("流式 in-flight-tail-t{turn}")));
                    });
                }
                _ => emit(&resp(&id, "{}")),
            },
            _ => {
                // plain/tagged：所有命令先回 model 探针
                emit(&resp(
                    &id,
                    &format!(
                        r#"{{"model":{{"name":"{}"}}}}"#,
                        tag.as_deref().unwrap_or("StubModel-9")
                    ),
                ));
                if cmd == "prompt" {
                    emit(START);
                    let d1 = match &tag {
                        Some(t) => format!("{t}-1"),
                        None => "hello-back-42".to_string(),
                    };
                    emit(&update(&d1));
                    if let Some(t) = &tag {
                        if slow {
                            // 原 sh tagged-slow：主循环内联 sleep1（非后台）
                            std::thread::sleep(std::time::Duration::from_secs(1));
                        }
                        emit(&update(&format!("{t}-2")));
                        emit(&end(&format!("{t}-1{t}-2")));
                    }
                }
            }
        }
    }
}

const START: &str = r#"{"type":"message_start","message":{"role":"assistant","content":[]}}"#;

/// restore 的 get_messages 载荷：`pairs` 对 q/a（原 sh 生成式）。
fn restore_msgs(pairs: usize) -> String {
    (0..pairs)
        .flat_map(|i| {
            [
                format!(r#"{{"role":"user","content":[{{"type":"text","text":"q{i}"}}]}}"#),
                format!(r#"{{"role":"assistant","content":[{{"type":"text","text":"a{i}"}}]}}"#),
            ]
        })
        .collect::<Vec<_>>()
        .join(",")
}

/// 选区复制 stub 的固定四类可选中内容载荷（原 sh 单行 JSONL）。
const SELECTION_MSGS: &str = r#"{"messages":[{"role":"user","content":[{"type":"text","text":"消息文本 hello"}]},{"role":"assistant","content":[{"type":"text","text":"回答 answer"},{"type":"toolCall","id":"t1","name":"read_file","arguments":"{}"}]},{"role":"toolResult","toolCallId":"t1","content":"file contents"},{"role":"bashExecution","command":"ls","output":"bash output"},{"role":"assistant","content":[],"errorMessage":"通知 notice"}]}"#;

/// sed 贪婪语义（`.*marker…`）= 最后一个出现位置。
fn greedy(line: &str, marker: &str) -> String {
    match line.rfind(marker) {
        Some(i) => {
            let rest = &line[i + marker.len()..];
            rest[..rest.find('"').unwrap_or(rest.len())].to_string()
        }
        None => String::new(),
    }
}

fn resp(id: &str, data: &str) -> String {
    format!(r#"{{"type":"response","id":"{id}","success":true,"data":{data}}}"#)
}

fn update(delta: &str) -> String {
    format!(
        r#"{{"type":"message_update","assistantMessageEvent":{{"type":"text_delta","contentIndex":0,"delta":"{delta}"}}}}"#
    )
}

fn end(text: &str) -> String {
    format!(
        r#"{{"type":"message_end","message":{{"role":"assistant","content":[{{"type":"text","text":"{text}"}}]}}}}"#
    )
}

/// 行输出 + 刷出（后台慢尾线程共用 stdout，行级锁原子）。
fn emit(line: &str) {
    let stdout = std::io::stdout();
    let mut out = stdout.lock();
    let _ = writeln!(out, "{line}");
    let _ = out.flush();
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
