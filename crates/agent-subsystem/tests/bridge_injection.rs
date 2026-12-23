//! 模板驱动启动配方取证（change `add-agent-templates` D5 / task 3.1-3.3）：
//! argv 信任旗标、暂存提示词、工具允许列表、注入清单过滤与桥装配顺序。

use agent_subsystem::rpc_io::{RpcSessionIo, filter_injected_tools};
use agent_subsystem::template::{LaunchRecipe, ToolSwitches, default_template};
use pi_shell_rs::rpc::{ToolExecResult, ToolInjection, ToolSpec};
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

fn ensure_fake_rpc_pi() -> PathBuf {
    let src = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
        .join("tests")
        .join("fixtures")
        .join("fake_pi.rs");
    let mtime = fs::metadata(&src)
        .and_then(|m| m.modified())
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map(|d| d.as_millis())
        .unwrap_or(0);
    let exe = if cfg!(windows) { ".exe" } else { "" };
    let out = std::env::temp_dir().join(format!("balabala-fake-pi-rpc-{mtime}{exe}"));
    if out.exists() {
        return out;
    }
    let seq = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let tmp = std::env::temp_dir().join(format!(
        "balabala-fake-pi-rpc-{mtime}-{}-{seq}.tmp{exe}",
        std::process::id()
    ));
    let st = std::process::Command::new("rustc")
        .arg("--edition")
        .arg("2021")
        .arg(&src)
        .arg("-o")
        .arg(&tmp)
        .status()
        .expect("rustc 应在 PATH（与 cargo 同工具链）");
    assert!(st.success(), "rustc 编译假 pi 应成功: {src:?}");
    let _ = fs::remove_file(tmp.with_extension("pdb"));
    match fs::rename(&tmp, &out) {
        Ok(_) => out,
        Err(_) if out.exists() => {
            let _ = fs::remove_file(&tmp);
            out
        }
        Err(_) => tmp,
    }
}

fn temp_cwd(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "bridge-injection-{tag}-{}-{}",
        std::process::id(),
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    fs::create_dir_all(&dir).expect("测试 cwd 应可建");
    dir
}

fn trust_extension<'a>(lines: &[&'a str]) -> Option<&'a str> {
    lines
        .windows(2)
        .find_map(|w| (w[0] == "-e" && w[1].contains("pi-shell-trust-")).then_some(w[1]))
}

fn arg_value<'a>(lines: &[&'a str], flag: &str) -> Option<&'a str> {
    lines
        .windows(2)
        .find_map(|w| (w[0] == flag).then_some(w[1]))
}

fn probe_injection() -> ToolInjection {
    ToolInjection {
        tools: vec![ToolSpec {
            name: "probe_tool".to_string(),
            label: None,
            description: "装配取证用工具".to_string(),
            parameters: app_core::serde_json::json!({"type": "object", "properties": {}}),
            prompt_snippet: None,
            prompt_guidelines: None,
        }],
        executor: std::sync::Arc::new(|_, _| ToolExecResult::ok("x")),
    }
}

/// task 3.1: 桥装配 argv —— 第一个 `-e` 是工具桥，信任报告扩展在后，随后
/// 工具允许列表 / 信任旗标；env 桥地址与 Drop 停听保持。
#[test]
fn bridge_reaches_child_argv_and_env_and_drop_stops_listener() {
    let bin = ensure_fake_rpc_pi();
    let cwd = temp_cwd("assembly");
    fs::write(cwd.join("rpc-bridge-dump"), "").expect("取证标记应写出");

    let io = RpcSessionIo::spawn_with_bridge_and_bin(
        bin.to_str().unwrap(),
        &cwd,
        default_template().recipe(),
        probe_injection(),
    )
    .expect("桥装配 spawn 应成功");

    let argv = fs::read_to_string(cwd.join("argv.txt")).expect("argv 取证应落盘");
    let lines: Vec<&str> = argv.lines().collect();
    let pos = lines
        .iter()
        .position(|l| *l == "-e")
        .unwrap_or_else(|| panic!("argv 必含 -e: {argv}"));
    let ext = lines.get(pos + 1).expect("-e 后必跟路径");
    assert!(ext.ends_with(".ts") && Path::new(ext).is_file());
    assert!(
        ext.contains("pi-shell-bridge-"),
        "第一个 -e 必须是工具桥: {ext}"
    );
    let trust = trust_extension(&lines).expect("应另含信任报告扩展 -e");
    assert!(trust.contains("pi-shell-trust-") && trust.ends_with(".ts"));
    assert!(Path::new(trust).is_file());
    assert!(
        lines.iter().position(|l| *l == "-e").unwrap()
            < lines.iter().rposition(|l| *l == "-e").unwrap(),
        "桥扩展必须先于信任报告扩展"
    );
    // 默认模板 trusted = true；工具允许列表为内置 + 注入启用项。
    assert!(
        lines.contains(&"--approve"),
        "Default 模板 trusted=true: {argv}"
    );
    assert!(!lines.contains(&"--no-approve"));
    assert_eq!(
        arg_value(&lines, "--tools"),
        Some("read,bash,edit,write,ask_user,handoff_to_implement,common_missive"),
        "允许列表含内置与注入工具: {argv}"
    );
    assert!(!lines.contains(&"--no-builtin-tools"));

    let env = fs::read_to_string(cwd.join("bridge-env.txt")).expect("env 取证应落盘");
    let (addr, token) = env.trim().split_once('|').expect("addr|token 形态");
    assert!(addr.starts_with("127.0.0.1:"), "只监听回环: {addr}");
    assert!(!token.is_empty(), "token 必须非空");

    std::net::TcpStream::connect(addr).unwrap_or_else(|e| panic!("Drop 前桥必须可达: {addr}: {e}"));
    drop(io);
    let deadline = Instant::now() + Duration::from_secs(1);
    loop {
        if std::net::TcpStream::connect(addr).is_err() {
            break;
        }
        assert!(Instant::now() < deadline, "Drop 后桥仍在听: {addr}");
        std::thread::sleep(Duration::from_millis(20));
    }
    let _ = fs::remove_dir_all(&cwd);
}

/// task 3.1: 两种信任旗标互斥（`--approve` / `--no-approve`）。
#[test]
fn launch_tail_emits_explicit_trust_flag() {
    let bin = ensure_fake_rpc_pi();
    for (tag, trusted) in [("approve", true), ("deny", false)] {
        let cwd = temp_cwd(tag);
        fs::write(cwd.join("rpc-bridge-dump"), "").expect("取证标记应写出");
        let mut recipe = default_template().recipe();
        recipe.trusted = trusted;
        let io = RpcSessionIo::spawn_with_bin(bin.to_str().unwrap(), &cwd, recipe)
            .expect("无桥 spawn 应成功");
        let argv = fs::read_to_string(cwd.join("argv.txt")).expect("argv 取证应落盘");
        let lines: Vec<&str> = argv.lines().collect();
        let trust_ext =
            trust_extension(&lines).unwrap_or_else(|| panic!("[{tag}] 应注入信任报告扩展: {argv}"));
        assert!(Path::new(trust_ext).is_file());
        assert!(!lines.iter().any(|l| l.contains("pi-shell-bridge-")));
        assert_eq!(
            lines.contains(&"--approve"),
            trusted,
            "[{tag}] approve: {argv}"
        );
        assert_eq!(
            lines.contains(&"--no-approve"),
            !trusted,
            "[{tag}] no-approve: {argv}"
        );
        drop(io);
        let _ = fs::remove_dir_all(&cwd);
    }
}

/// task 3.1/3.2: 空提示词不传任何 system-prompt 旗标；非空提示词暂存到
/// 临时文件、内容逐字、随会话 Drop 清理。
#[test]
fn system_prompt_is_staged_verbatim_and_cleaned_up() {
    let bin = ensure_fake_rpc_pi();

    // 空提示词
    let cwd_empty = temp_cwd("prompt-empty");
    fs::write(cwd_empty.join("rpc-bridge-dump"), "").expect("标记");
    let io = RpcSessionIo::spawn_with_bin(
        bin.to_str().unwrap(),
        &cwd_empty,
        default_template().recipe(),
    )
    .expect("spawn");
    let argv = fs::read_to_string(cwd_empty.join("argv.txt")).expect("argv");
    assert!(
        !argv.contains("--system-prompt"),
        "空提示词不得加旗标: {argv}"
    );
    assert!(!argv.contains("--append-system-prompt"));
    drop(io);
    let _ = fs::remove_dir_all(&cwd_empty);

    // 非空提示词
    let cwd = temp_cwd("prompt-staged");
    fs::write(cwd.join("rpc-bridge-dump"), "").expect("标记");
    let prompt = "you are a careful reviewer\nkeep lines verbatim  \n";
    let mut recipe = default_template().recipe();
    recipe.system_prompt = prompt.to_string();
    let io = RpcSessionIo::spawn_with_bin(bin.to_str().unwrap(), &cwd, recipe).expect("spawn");
    let argv = fs::read_to_string(cwd.join("argv.txt")).expect("argv");
    let lines: Vec<&str> = argv.lines().collect();
    let staged = arg_value(&lines, "--system-prompt")
        .unwrap_or_else(|| panic!("非空提示词必须传 --system-prompt: {argv}"));
    assert!(Path::new(staged).is_file(), "暂存文件在 spawn 时必须存在");
    assert_eq!(
        fs::read_to_string(staged).expect("读暂存提示词"),
        prompt,
        "暂存文件内容逐字一致"
    );
    // 暂存文件在会话存活期间存在；关闭/Drop 后清理。
    drop(io);
    assert!(
        !Path::new(staged).exists(),
        "会话关闭后暂存提示词必须删除: {staged}"
    );
    let _ = fs::remove_dir_all(&cwd);
}

/// task 3.1: 工具允许列表按启用项拼接；全关走 `--no-builtin-tools` 且不
/// 加入 `mcp__` 条目。
#[test]
fn tool_switches_build_allowlist_or_no_builtin_tools() {
    let bin = ensure_fake_rpc_pi();

    // 混合启用：read + grep + ask_user
    let cwd = temp_cwd("tools-mixed");
    fs::write(cwd.join("rpc-bridge-dump"), "").expect("标记");
    let mut recipe = default_template().recipe();
    recipe.tools = ToolSwitches {
        read: true,
        grep: true,
        ask_user: true,
        ..ToolSwitches::default()
    };
    let io = RpcSessionIo::spawn_with_bin(bin.to_str().unwrap(), &cwd, recipe).expect("spawn");
    let argv = fs::read_to_string(cwd.join("argv.txt")).expect("argv");
    let lines: Vec<&str> = argv.lines().collect();
    assert_eq!(
        arg_value(&lines, "--tools"),
        Some("read,grep,ask_user"),
        "{argv}"
    );
    assert!(!lines.contains(&"--no-builtin-tools"));
    drop(io);
    let _ = fs::remove_dir_all(&cwd);

    // 全关：--no-builtin-tools，无 --tools，无 mcp__
    let cwd = temp_cwd("tools-off");
    fs::write(cwd.join("rpc-bridge-dump"), "").expect("标记");
    let mut recipe = default_template().recipe();
    recipe.tools = ToolSwitches::default();
    let io = RpcSessionIo::spawn_with_bin(bin.to_str().unwrap(), &cwd, recipe).expect("spawn");
    let argv = fs::read_to_string(cwd.join("argv.txt")).expect("argv");
    let lines: Vec<&str> = argv.lines().collect();
    assert!(lines.contains(&"--no-builtin-tools"), "{argv}");
    assert!(!lines.contains(&"--tools"), "全关不得传 --tools: {argv}");
    assert!(!argv.contains("mcp__"), "不得加入 mcp__ 条目: {argv}");
    drop(io);
    let _ = fs::remove_dir_all(&cwd);
}

/// task 3.3 / change add-common-missive 3.1: 注入工具清单按模板开关过滤
/// （禁用的 ask_user / handoff / common_missive 从 manifest 剔除）。
#[test]
fn injected_manifest_filters_disabled_tools() {
    let specs = || {
        vec![
            ToolSpec {
                name: "ask_user".to_string(),
                label: None,
                description: "ask".to_string(),
                parameters: app_core::serde_json::json!({}),
                prompt_snippet: None,
                prompt_guidelines: None,
            },
            ToolSpec {
                name: "handoff_to_implement".to_string(),
                label: None,
                description: "handoff".to_string(),
                parameters: app_core::serde_json::json!({}),
                prompt_snippet: None,
                prompt_guidelines: None,
            },
            ToolSpec {
                name: "common_missive".to_string(),
                label: None,
                description: "common".to_string(),
                parameters: app_core::serde_json::json!({}),
                prompt_snippet: None,
                prompt_guidelines: None,
            },
        ]
    };
    let names = |recipe: &LaunchRecipe| -> Vec<String> {
        filter_injected_tools(recipe, specs())
            .into_iter()
            .map(|t| t.name)
            .collect()
    };

    // 三个都开（Default 配方）
    let default = default_template().recipe();
    assert_eq!(
        names(&default),
        vec!["ask_user", "handoff_to_implement", "common_missive"]
    );
    // 仅 ask_user
    let mut r = default.clone();
    r.tools.handoff_to_implement = false;
    r.tools.common_missive = false;
    assert_eq!(names(&r), vec!["ask_user"]);
    // 仅 handoff
    let mut r = default.clone();
    r.tools.ask_user = false;
    r.tools.common_missive = false;
    assert_eq!(names(&r), vec!["handoff_to_implement"]);
    // 仅 common_missive
    let mut r = default.clone();
    r.tools.ask_user = false;
    r.tools.handoff_to_implement = false;
    assert_eq!(names(&r), vec!["common_missive"]);
    // 全关
    let mut r = default.clone();
    r.tools.ask_user = false;
    r.tools.handoff_to_implement = false;
    r.tools.common_missive = false;
    assert!(names(&r).is_empty());
}

/// change add-workspace-skills-injection 3.3：工作区 skill 目录逐项展开为
/// `--skill <dir>`，位于 `--tools` 之后、`--system-prompt` 之前，且既有
/// 旗标与"第一个 -e 是桥"的语义不变。
#[test]
fn skill_dirs_are_injected_in_launch_tail() {
    let bin = ensure_fake_rpc_pi();
    let cwd = temp_cwd("skills");
    fs::write(cwd.join("rpc-bridge-dump"), "").expect("取证标记应写出");
    let mut recipe = default_template().recipe();
    recipe.system_prompt = "提示词".to_string();
    recipe.skill_dirs = vec![
        PathBuf::from("/ws/Skills"),
        PathBuf::from("/ws/more-skills"),
    ];
    let io = RpcSessionIo::spawn_with_bridge_and_bin(
        bin.to_str().unwrap(),
        &cwd,
        recipe,
        probe_injection(),
    )
    .expect("桥装配 spawn 应成功");
    let argv = fs::read_to_string(cwd.join("argv.txt")).expect("argv 取证应落盘");
    let lines: Vec<&str> = argv.lines().collect();
    // 第一个 -e 仍是桥
    let pos = lines.iter().position(|l| *l == "-e").expect("argv 含 -e");
    assert!(
        lines[pos + 1].contains("pi-shell-bridge-"),
        "第一个 -e 必须是工具桥: {argv}"
    );
    // 每个目录一对 `--skill <dir>`，顺序同 recipe
    let skill_pairs: Vec<&str> = lines
        .windows(2)
        .filter_map(|w| (w[0] == "--skill").then_some(w[1]))
        .collect();
    assert_eq!(
        skill_pairs,
        vec!["/ws/Skills", "/ws/more-skills"],
        "skill 目录逐个展开: {argv}"
    );
    // 位置：--tools 之后、--system-prompt 之前
    let tools_idx = lines
        .windows(2)
        .find_map(|w| (w[0] == "--tools").then_some(0usize))
        .map(|_| lines.iter().position(|l| *l == "--tools").unwrap())
        .expect("argv 含 --tools");
    let skill_idx = lines
        .iter()
        .position(|l| *l == "--skill")
        .expect("argv 含 --skill");
    let prompt_idx = lines
        .iter()
        .position(|l| *l == "--system-prompt")
        .expect("argv 含 --system-prompt");
    assert!(
        tools_idx < skill_idx && skill_idx < prompt_idx,
        "--skill 位于 --tools 后、--system-prompt 前: {argv}"
    );
    // 既有旗标不丢
    assert_eq!(
        arg_value(&lines, "--tools"),
        Some("read,bash,edit,write,ask_user,handoff_to_implement,common_missive")
    );
    assert!(lines.contains(&"--approve"));
    assert!(trust_extension(&lines).is_some(), "信任报告扩展仍在");
    drop(io);
    let _ = fs::remove_dir_all(&cwd);
}

/// change add-workspace-skills-injection 3.3：无 skill 目录（默认配方）
/// 不产生任何 `--skill` 旗标。
#[test]
fn no_skill_dirs_emits_no_skill_flag() {
    let bin = ensure_fake_rpc_pi();
    let cwd = temp_cwd("no-skills");
    fs::write(cwd.join("rpc-bridge-dump"), "").expect("取证标记应写出");
    let recipe = default_template().recipe();
    assert!(recipe.skill_dirs.is_empty(), "模板配方默认无 skill");
    let io = RpcSessionIo::spawn_with_bridge_and_bin(
        bin.to_str().unwrap(),
        &cwd,
        recipe,
        probe_injection(),
    )
    .expect("桥装配 spawn 应成功");
    let argv = fs::read_to_string(cwd.join("argv.txt")).expect("argv 取证应落盘");
    let lines: Vec<&str> = argv.lines().collect();
    assert!(
        !lines.contains(&"--skill"),
        "无 skill 目录时不得出现 --skill: {argv}"
    );
    drop(io);
    let _ = fs::remove_dir_all(&cwd);
}

/// change add-codemode-tool-switch 2.1：启用 read + bash + codemode →
/// `--tools` 恰为 `read,bash,codemode`（D3 排序：内置在前、扩展居中）。
#[test]
fn codemode_reaches_tools_allowlist() {
    let bin = ensure_fake_rpc_pi();
    let cwd = temp_cwd("codemode-mixed");
    fs::write(cwd.join("rpc-bridge-dump"), "").expect("取证标记应写出");
    let mut recipe = default_template().recipe();
    recipe.tools = ToolSwitches {
        read: true,
        bash: true,
        codemode: true,
        ..ToolSwitches::default()
    };
    let io = RpcSessionIo::spawn_with_bin(bin.to_str().unwrap(), &cwd, recipe).expect("spawn");
    let argv = fs::read_to_string(cwd.join("argv.txt")).expect("argv");
    let lines: Vec<&str> = argv.lines().collect();
    assert_eq!(
        arg_value(&lines, "--tools"),
        Some("read,bash,codemode"),
        "{argv}"
    );
    assert!(!lines.contains(&"--no-builtin-tools"), "{argv}");
    drop(io);
    let _ = fs::remove_dir_all(&cwd);
}

/// change add-codemode-tool-switch 2.2（design D4）：仅 codemode 开、其余
/// 全关 → `--tools codemode`（纯列表整体替换已隐式关闭内置），
/// **不**走 `--no-builtin-tools`。
#[test]
fn codemode_only_selection_replaces_whole_list() {
    let bin = ensure_fake_rpc_pi();
    let cwd = temp_cwd("codemode-only");
    fs::write(cwd.join("rpc-bridge-dump"), "").expect("取证标记应写出");
    let mut recipe = default_template().recipe();
    recipe.tools = ToolSwitches {
        codemode: true,
        ..ToolSwitches::default()
    };
    let io = RpcSessionIo::spawn_with_bin(bin.to_str().unwrap(), &cwd, recipe).expect("spawn");
    let argv = fs::read_to_string(cwd.join("argv.txt")).expect("argv");
    let lines: Vec<&str> = argv.lines().collect();
    assert_eq!(arg_value(&lines, "--tools"), Some("codemode"), "{argv}");
    assert!(
        !lines.contains(&"--no-builtin-tools"),
        "codemode 单开时列表非空，不得传 --no-builtin-tools: {argv}"
    );
    drop(io);
    let _ = fs::remove_dir_all(&cwd);
}

/// change add-codemode-tool-switch 2.3：codemode 关时 `--tools` 无
/// `codemode` 条目；`filter_injected_tools` 不受 codemode 影响
/// （codemode 是 pi 扩展工具，不进注入 manifest）。
#[test]
fn codemode_off_keeps_allowlist_and_manifest_unchanged() {
    let bin = ensure_fake_rpc_pi();
    let cwd = temp_cwd("codemode-off");
    fs::write(cwd.join("rpc-bridge-dump"), "").expect("取证标记应写出");
    let mut recipe = default_template().recipe();
    recipe.tools = ToolSwitches {
        read: true,
        bash: true,
        ask_user: true,
        codemode: false,
        ..ToolSwitches::default()
    };
    let io = RpcSessionIo::spawn_with_bin(bin.to_str().unwrap(), &cwd, recipe).expect("spawn");
    let argv = fs::read_to_string(cwd.join("argv.txt")).expect("argv");
    let lines: Vec<&str> = argv.lines().collect();
    assert_eq!(
        arg_value(&lines, "--tools"),
        Some("read,bash,ask_user"),
        "codemode 关时不得出现在允许列表: {argv}"
    );
    drop(io);
    let _ = fs::remove_dir_all(&cwd);

    // 注入 manifest：codemode 开也不新增条目（它不经桥注入）
    let spec = |name: &str| ToolSpec {
        name: name.to_string(),
        label: None,
        description: "d".to_string(),
        parameters: app_core::serde_json::json!({}),
        prompt_snippet: None,
        prompt_guidelines: None,
    };
    let mut r = default_template().recipe();
    r.tools.codemode = true;
    let names: Vec<String> = filter_injected_tools(&r, vec![spec("ask_user"), spec("codemode")])
        .into_iter()
        .map(|t| t.name)
        .collect();
    assert_eq!(
        names,
        vec!["ask_user".to_string(), "codemode".to_string()],
        "filter 只按注入开关过滤，不因 codemode 增删条目"
    );
}

/// change add-mcp-subsystem 2.3: 每次启动恒带 `--no-mcp`（绝对/非绝对模板、
/// 全关与正常列表皆同），且原生 MCP 文件不被触碰。
#[test]
fn launch_always_passes_no_mcp() {
    let bin = ensure_fake_rpc_pi();
    for (tag, trusted, all_off) in [
        ("mcp-off-trusted", true, false),
        ("mcp-off-untrusted", false, false),
        ("mcp-off-all-off", true, true),
    ] {
        let cwd = temp_cwd(tag);
        fs::write(cwd.join("rpc-bridge-dump"), "").expect("标记");
        // 工作区自带原生 .pi/mcp.json：不得被改动、也不得生效。
        let native = cwd.join(".pi");
        fs::create_dir_all(&native).expect("native dir");
        fs::write(
            native.join("mcp.json"),
            r#"{"mcpServers":{"x":{"command":"false"}}}"#,
        )
        .expect("native mcp");
        let mut recipe = default_template().recipe();
        recipe.trusted = trusted;
        if all_off {
            recipe.tools = ToolSwitches::default();
        }
        let io = RpcSessionIo::spawn_with_bin(bin.to_str().unwrap(), &cwd, recipe).expect("spawn");
        let argv = fs::read_to_string(cwd.join("argv.txt")).expect("argv");
        let lines: Vec<&str> = argv.lines().collect();
        assert!(lines.contains(&"--no-mcp"), "{tag}: {argv}");
        let untouched = fs::read_to_string(native.join("mcp.json")).expect("native intact");
        assert!(
            untouched.contains("mcpServers"),
            "{tag}: 原生文件必须原样保留"
        );
        drop(io);
        let _ = fs::remove_dir_all(&cwd);
    }
}

/// change add-mcp-subsystem 2.2: `mcp__` 前缀只放行 MCP 端口登记的名字；
/// 其他注入工具冒用该前缀一律被过滤。
#[test]
fn mcp_prefix_only_accepted_for_mcp_contributed_names() {
    let spec = |name: &str| ToolSpec {
        name: name.to_string(),
        label: None,
        description: "d".to_string(),
        parameters: app_core::serde_json::json!({}),
        prompt_snippet: None,
        prompt_guidelines: None,
    };
    let mut recipe = default_template().recipe();
    let names = |r: &LaunchRecipe, tools: Vec<ToolSpec>| -> Vec<String> {
        filter_injected_tools(r, tools)
            .into_iter()
            .map(|t| t.name)
            .collect()
    };
    // 非 MCP 来源冒用前缀 → 拒绝
    let got = names(&recipe, vec![spec("mcp__blender__execute_code")]);
    assert!(got.is_empty(), "未登记的 mcp__ 名字被拒: {got:?}");

    // MCP 端口登记进 recipe.mcp_tools → 放行
    recipe.mcp_tools = vec!["mcp__blender__execute_code".to_string()];
    let got = names(
        &recipe,
        vec![
            spec("ask_user"),
            spec("mcp__blender__execute_code"),
            spec("mcp__blender__unlisted"),
        ],
    );
    assert_eq!(
        got,
        vec![
            "ask_user".to_string(),
            "mcp__blender__execute_code".to_string()
        ],
        "只有登记过的 MCP 名字与开关启用的常规工具通过"
    );

    // 冒用 mcp__ 的 ask_user 变体也不放行
    let got = names(&recipe, vec![spec("mcp__fake__ask_user")]);
    assert!(got.is_empty(), "{got:?}");
}

/// change add-mcp-subsystem 5.1: MCP 工具名并入 `--tools` 允许列表（位于
/// 模板开关条目之后）；全关模板仅剩 MCP 名时不传 `--no-builtin-tools`。
#[test]
fn mcp_tools_merge_into_allowlist_independent_of_switches() {
    let bin = ensure_fake_rpc_pi();

    // 正常开关 + MCP 名
    let cwd = temp_cwd("mcp-allow-mixed");
    fs::write(cwd.join("rpc-bridge-dump"), "").expect("标记");
    let mut recipe = default_template().recipe();
    recipe.tools = ToolSwitches {
        read: true,
        ask_user: true,
        ..ToolSwitches::default()
    };
    recipe.mcp_tools = vec![
        "mcp__blender__execute_code".to_string(),
        "mcp__blender__get_scene_info".to_string(),
    ];
    let io = RpcSessionIo::spawn_with_bin(bin.to_str().unwrap(), &cwd, recipe).expect("spawn");
    let argv = fs::read_to_string(cwd.join("argv.txt")).expect("argv");
    let lines: Vec<&str> = argv.lines().collect();
    assert_eq!(
        arg_value(&lines, "--tools"),
        Some("read,ask_user,mcp__blender__execute_code,mcp__blender__get_scene_info"),
        "{argv}"
    );
    assert!(lines.contains(&"--no-mcp"), "{argv}");
    drop(io);
    let _ = fs::remove_dir_all(&cwd);

    // 全关模板 + MCP 名：--tools 恰为 MCP 名，无 --no-builtin-tools
    let cwd = temp_cwd("mcp-allow-alloff");
    fs::write(cwd.join("rpc-bridge-dump"), "").expect("标记");
    let mut recipe = default_template().recipe();
    recipe.tools = ToolSwitches::default();
    recipe.mcp_tools = vec!["mcp__weather__forecast".to_string()];
    let io = RpcSessionIo::spawn_with_bin(bin.to_str().unwrap(), &cwd, recipe).expect("spawn");
    let argv = fs::read_to_string(cwd.join("argv.txt")).expect("argv");
    let lines: Vec<&str> = argv.lines().collect();
    assert_eq!(
        arg_value(&lines, "--tools"),
        Some("mcp__weather__forecast"),
        "{argv}"
    );
    assert!(
        !lines.contains(&"--no-builtin-tools"),
        "MCP 名单独构成允许列表时不得再传 --no-builtin-tools: {argv}"
    );
    drop(io);
    let _ = fs::remove_dir_all(&cwd);
}
