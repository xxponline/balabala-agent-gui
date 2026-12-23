//! change add-mcp-subsystem 7.1：端到端集成验证（假 pi + 假 stdio MCP
//! server + 假 blender-lab listener）：
//! - 建会话（默认模板被三台服务器反向勾选）→ argv 含 `--no-mcp` 与
//!   `mcp__` 允许列表；
//! - shared 调用直接成功；
//! - exclusive 调用在授予前被闸门拒绝（不触达上游），授予后成功；
//! - 授予另一会话 = 直接转交，旧持有者下一次调用被拒为 `revoked`。

use std::fs;
use std::io::{Read, Write};
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use agent_subsystem::contract::{Create, CreateOk, SessionLocation, TemplateId};
use agent_subsystem::session::LaunchOpts;
use app_core::contract::mcp::{McpServicePort, ServerId};
use app_core::skeleton::Skeleton;
use app_core::vocab::SessionId;
use pi_shell_rs::rpc::{ToolExecResult, ToolInjection, ToolSpec};

fn fake_pi() -> PathBuf {
    let src = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
        .join("tests")
        .join("fixtures")
        .join("fake_pi.rs");
    let out = std::env::temp_dir().join(format!(
        "balabala-fake-pi-rpc-mcp-e2e-{}",
        std::process::id()
    ));
    if out.exists() {
        return out;
    }
    let st = std::process::Command::new("rustc")
        .arg("--edition")
        .arg("2021")
        .arg(&src)
        .arg("-o")
        .arg(&out)
        .status()
        .expect("rustc");
    assert!(st.success(), "compile fake pi");
    out
}

fn temp_ws(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "mcp-e2e-{tag}-{}-{}",
        std::process::id(),
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    fs::create_dir_all(&dir).expect("ws");
    dir
}

fn write_fake_stdio(tag: &str) -> PathBuf {
    let path = std::env::temp_dir().join(format!("mcp-e2e-stdio-{tag}-{}.py", std::process::id()));
    let script = r#"
import sys, json
for line in sys.stdin:
    line = line.strip()
    if not line:
        continue
    msg = json.loads(line)
    if "id" not in msg:
        continue
    method = msg.get("method")
    mid = msg["id"]
    if method == "initialize":
        res = {"protocolVersion": "2025-03-26", "capabilities": {}, "serverInfo": {"name": "fake"}}
    elif method == "tools/list":
        res = {"tools": [
            {"name": "echo", "description": "echo", "inputSchema": {"type": "object", "properties": {"text": {"type": "string"}}}}
        ]}
    elif method == "tools/call":
        args = msg["params"].get("arguments", {})
        res = {"content": [{"type": "text", "text": "echo:" + str(args.get("text", ""))}]}
    else:
        res = {}
    print(json.dumps({"jsonrpc": "2.0", "id": mid, "result": res}), flush=True)
"#;
    fs::write(&path, script).expect("write stdio fake");
    path
}

fn spawn_fake_blender() -> (u16, std::sync::Arc<std::sync::atomic::AtomicBool>) {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
    let port = listener.local_addr().unwrap().port();
    let stop = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let stop2 = stop.clone();
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            if stop2.load(std::sync::atomic::Ordering::Relaxed) {
                break;
            }
            let Ok(mut stream) = stream else { break };
            let mut buf = Vec::new();
            let mut chunk = [0u8; 1024];
            loop {
                let Ok(n) = stream.read(&mut chunk) else {
                    break;
                };
                if n == 0 {
                    break;
                }
                if let Some(pos) = chunk[..n].iter().position(|b| *b == 0) {
                    buf.extend_from_slice(&chunk[..pos]);
                    break;
                }
                buf.extend_from_slice(&chunk[..n]);
            }
            let resp = app_core::serde_json::json!({"status": "ok", "result": {"scene": "Cube"}});
            let mut out = app_core::serde_json::to_vec(&resp).unwrap();
            out.push(0);
            let _ = stream.write_all(&out);
        }
    });
    (port, stop)
}

fn rt() -> app_core::tokio::runtime::Handle {
    static RT: std::sync::OnceLock<app_core::tokio::runtime::Runtime> = std::sync::OnceLock::new();
    RT.get_or_init(|| {
        app_core::tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .build()
            .expect("rt")
    })
    .handle()
    .clone()
}

#[app_core::tokio::test(crate = "app_core::tokio", flavor = "multi_thread", worker_threads = 2)]
async fn session_exposure_lease_gate_and_transfer_end_to_end() {
    let ws = temp_ws("main");
    let stdio = write_fake_stdio("main");
    let (blender_port, blender_stop) = spawn_fake_blender();

    // 配置文件：shared(stdio) / exclusive(stdio) / blender-lab，全反向勾选模板 0。
    let cfg = app_core::serde_json::json!({
        "version": 1,
        "value": {"servers": [
            {"id": "shared-srv", "name": "Shared", "mode": "shared", "enabled": true, "templates": [0],
             "transport": {"type": "stdio", "command": "python3", "args": [stdio.to_string_lossy()]}},
            {"id": "ex", "name": "Exclusive", "mode": "exclusive", "enabled": true, "templates": [0],
             "transport": {"type": "stdio", "command": "python3", "args": [stdio.to_string_lossy()]}},
            {"id": "blender", "name": "Blender", "mode": "shared", "enabled": true, "templates": [0],
             "transport": {"type": "blender-lab", "host": "127.0.0.1", "port": blender_port, "connect_timeout_s": 2, "timeout_s": 5}}
        ]}
    });
    fs::write(
        ws.join(".balabala.mcp.json"),
        app_core::serde_json::to_string_pretty(&cfg).unwrap(),
    )
    .expect("write mcp cfg");
    fs::write(ws.join("rpc-bridge-dump"), "").expect("dump marker");

    let handle = rt();
    let mcp_actor = mcp_subsystem::service::spawn_service(&handle, || {}).expect("mcp actor");
    let mcp = Arc::new(mcp_subsystem::service::McpServiceAdapter(mcp_actor));
    assert!(mcp.bind_workspace(ws.clone()));
    {
        let m = mcp.clone();
        let deadline = std::time::Instant::now() + Duration::from_secs(10);
        let mut ready = false;
        while std::time::Instant::now() < deadline {
            let snap = m.snapshot().await;
            if snap.servers.len() == 3
                && snap
                    .servers
                    .iter()
                    .all(|s| matches!(s.state, app_core::contract::mcp::ServerState::Connected))
            {
                ready = true;
                break;
            }
            app_core::tokio::time::sleep(Duration::from_millis(20)).await;
        }
        assert!(ready, "三台 MCP 服务器应全部 connected");
    }

    // 假 pi 会话工厂：走真实 RpcSessionIo 启动尾部（argv 取证）+ 真实
    // filter_injected_tools（MCP 声明进桥清单）。
    let bin = fake_pi();
    let factory: agent_subsystem::session::SessionFactory =
        Arc::new(move |_name, opts: LaunchOpts| {
            let specs: Vec<ToolSpec> = opts
                .recipe
                .mcp_tool_defs
                .iter()
                .map(|d| ToolSpec {
                    name: d.name.clone(),
                    label: d.label.clone(),
                    description: d.description.clone(),
                    parameters: d.parameters.clone(),
                    prompt_snippet: None,
                    prompt_guidelines: None,
                })
                .collect();
            let tools = agent_subsystem::rpc_io::filter_injected_tools(&opts.recipe, specs);
            let injection = ToolInjection {
                tools,
                executor: Arc::new(|_n: &str, _a: app_core::serde_json::Value| {
                    ToolExecResult::error("not called in e2e")
                }),
            };
            let io = agent_subsystem::rpc_io::RpcSessionIo::spawn_with_bridge_and_bin(
                bin.to_str().unwrap(),
                &opts.root,
                opts.recipe.clone(),
                injection,
            )?;
            Ok(Box::new(io) as Box<dyn agent_subsystem::session::SessionIo>)
        });
    let agent_actor = agent_subsystem::service::spawn_service_with(
        &handle,
        || {},
        factory,
        None,
        None,
        Some(mcp.clone() as Arc<dyn McpServicePort>),
    )
    .expect("agent actor");

    let create = || {
        let root = ws.clone();
        let agent = agent_actor.clone();
        async move {
            let CreateOk(id) = agent
                .ask(Create {
                    root: root.clone(),
                    template_id: TemplateId::DEFAULT,
                    location: SessionLocation::from_working_dir(root),
                })
                .await
                .expect("create ok");
            id
        }
    };

    let session_a = create().await;
    // argv：--no-mcp + mcp__ 允许列表（含 shared / ex / blender 名）。
    let argv = fs::read_to_string(ws.join("argv.txt")).expect("argv dump");
    let lines: Vec<&str> = argv.lines().collect();
    assert!(lines.contains(&"--no-mcp"), "argv 必须含 --no-mcp: {argv}");
    let tools = lines
        .windows(2)
        .find_map(|w| (w[0] == "--tools").then_some(w[1]))
        .expect("--tools");
    for expect in [
        "mcp__shared-srv__echo",
        "mcp__ex__echo",
        "mcp__blender__execute_code",
    ] {
        assert!(tools.contains(expect), "--tools 应含 {expect}: {tools}");
    }
    assert!(
        tools.contains("read") && tools.contains("ask_user"),
        "模板开关条目仍在: {tools}"
    );

    // shared 调用直接成功。
    let r = mcp
        .call_tool(
            session_a,
            "mcp__shared-srv__echo".into(),
            app_core::serde_json::json!({"text": "hi"}),
        )
        .await;
    assert!(!r.is_error, "shared 调用应成功: {:?}", r);
    assert_eq!(r.text, "echo:hi");

    // blender-lab 适配器调用成功。
    let r = mcp
        .call_tool(
            session_a,
            "mcp__blender__get_scene_info".into(),
            app_core::serde_json::json!({}),
        )
        .await;
    assert!(!r.is_error, "blender 调用应成功: {:?}", r);

    // exclusive 未授予：闸门拒绝（不触达上游）。
    let r = mcp
        .call_tool(
            session_a,
            "mcp__ex__echo".into(),
            app_core::serde_json::json!({"text": "no"}),
        )
        .await;
    assert!(r.is_error, "exclusive 无租约应被拒: {:?}", r);
    assert!(
        r.text.contains("No lease") && r.text.contains("ask the user"),
        "{}",
        r.text
    );

    // 授予 A → 成功。
    assert!(mcp.grant(ServerId::new("ex"), session_a));
    let deadline = std::time::Instant::now() + Duration::from_secs(5);
    let mut r = mcp
        .call_tool(
            session_a,
            "mcp__ex__echo".into(),
            app_core::serde_json::json!({"text": "a"}),
        )
        .await;
    while r.is_error && std::time::Instant::now() < deadline {
        app_core::tokio::time::sleep(Duration::from_millis(20)).await;
        r = mcp
            .call_tool(
                session_a,
                "mcp__ex__echo".into(),
                app_core::serde_json::json!({"text": "a"}),
            )
            .await;
    }
    assert!(!r.is_error, "授予后应成功: {:?}", r);
    assert_eq!(r.text, "echo:a");

    // 第二个会话：授予 ex 给 B = 直接转交。
    let session_b = create().await;
    assert_ne!(session_a, session_b);
    assert!(mcp.grant(ServerId::new("ex"), session_b));
    // 等转交落地（tell 异步）
    let deadline = std::time::Instant::now() + Duration::from_secs(5);
    let mut b_ok = false;
    while std::time::Instant::now() < deadline {
        let r = mcp
            .call_tool(
                session_b,
                "mcp__ex__echo".into(),
                app_core::serde_json::json!({"text": "b"}),
            )
            .await;
        if !r.is_error {
            b_ok = true;
            break;
        }
        app_core::tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert!(b_ok, "B 转交后应成功");

    let a_after = mcp
        .call_tool(
            session_a,
            "mcp__ex__echo".into(),
            app_core::serde_json::json!({"text": "a2"}),
        )
        .await;
    assert!(a_after.is_error, "A 被剥夺后应被拒: {:?}", a_after);
    assert!(
        a_after.text.contains("revoked"),
        "拒绝文案应点名 revoked: {}",
        a_after.text
    );

    // 关闭会话自动释放租约：B 关掉后 ex 变为无持有者（可再授予 A）。
    let _ = agent_actor
        .ask(agent_subsystem::contract::Close(session_b))
        .await
        .expect("close ok");
    let deadline = std::time::Instant::now() + Duration::from_secs(5);
    let mut released = false;
    while std::time::Instant::now() < deadline {
        let snap = mcp.snapshot().await;
        if snap
            .servers
            .iter()
            .find(|s| s.id == ServerId::new("ex"))
            .map(|s| s.holders.is_empty())
            .unwrap_or(false)
        {
            released = true;
            break;
        }
        app_core::tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert!(released, "关闭会话应释放独占租约");

    let _ = session_a;
    let _ = SessionId(0);
    blender_stop.store(true, std::sync::atomic::Ordering::Relaxed);
    let _ = Skeleton::new(rt());
    let _ = ws;
}
