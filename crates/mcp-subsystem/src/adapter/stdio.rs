//! MCP `stdio` 适配器：子进程 + stdin/stdout 上的行分隔 JSON-RPC。

use std::collections::BTreeMap;
use std::io::{BufRead, BufReader, Write};
use std::path::Path;
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};

use app_core::serde_json::{Value, json};

use super::{Adapter, RemoteTool};

struct Io {
    stdin: ChildStdin,
    stdout: BufReader<ChildStdout>,
}

pub struct StdioAdapter {
    command: String,
    args: Vec<String>,
    env: BTreeMap<String, String>,
    cwd: Option<std::path::PathBuf>,
    child: Mutex<Option<Child>>,
    io: Mutex<Option<Io>>,
    next_id: AtomicU64,
    initialized: Mutex<bool>,
}

impl StdioAdapter {
    pub fn new(
        command: &str,
        args: &[String],
        env: &BTreeMap<String, String>,
        cwd: Option<&Path>,
    ) -> Self {
        Self {
            command: command.to_string(),
            args: args.to_vec(),
            env: env.clone(),
            cwd: cwd.map(|p| p.to_path_buf()),
            child: Mutex::new(None),
            io: Mutex::new(None),
            next_id: AtomicU64::new(1),
            initialized: Mutex::new(false),
        }
    }

    fn ensure_spawned(&self) -> Result<(), String> {
        if self.io.lock().expect("stdio io").is_some() {
            return Ok(());
        }
        let mut cmd = Command::new(&self.command);
        cmd.args(&self.args)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
        for (k, v) in &self.env {
            cmd.env(k, v);
        }
        if let Some(cwd) = &self.cwd {
            cmd.current_dir(cwd);
        }
        let mut child = cmd
            .spawn()
            .map_err(|e| format!("spawn {}: {e}", self.command))?;
        let stdin = child
            .stdin
            .take()
            .ok_or_else(|| "no child stdin".to_string())?;
        let stdout = child
            .stdout
            .take()
            .ok_or_else(|| "no child stdout".to_string())?;
        *self.child.lock().expect("stdio child") = Some(child);
        *self.io.lock().expect("stdio io") = Some(Io {
            stdin,
            stdout: BufReader::new(stdout),
        });
        Ok(())
    }

    fn ensure_initialized(&self) -> Result<(), String> {
        let mut init = self.initialized.lock().expect("stdio init");
        if *init {
            return Ok(());
        }
        self.ensure_spawned()?;
        let params = json!({
            "protocolVersion": "2025-03-26",
            "capabilities": {},
            "clientInfo": {"name": "balabala-agent-gui", "version": env!("CARGO_PKG_VERSION")}
        });
        let _ = self.request("initialize", params)?;
        self.notify("notifications/initialized", json!({}))?;
        *init = true;
        Ok(())
    }

    fn write_line(&self, v: &Value) -> Result<(), String> {
        let mut io = self.io.lock().expect("stdio io");
        let Some(io) = io.as_mut() else {
            return Err("stdio server not spawned".to_string());
        };
        let mut line = app_core::serde_json::to_string(v).map_err(|e| e.to_string())?;
        line.push('\n');
        io.stdin
            .write_all(line.as_bytes())
            .and_then(|_| io.stdin.flush())
            .map_err(|e| format!("write stdio: {e}"))
    }

    fn notify(&self, method: &str, params: Value) -> Result<(), String> {
        self.write_line(&json!({"jsonrpc": "2.0", "method": method, "params": params}))
    }

    fn request(&self, method: &str, params: Value) -> Result<Value, String> {
        let id = self.next_id.fetch_add(1, Ordering::Relaxed);
        self.write_line(&json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params}))?;
        let mut io = self.io.lock().expect("stdio io");
        let Some(io) = io.as_mut() else {
            return Err("stdio server not spawned".to_string());
        };
        loop {
            let mut line = String::new();
            let n = io
                .stdout
                .read_line(&mut line)
                .map_err(|e| format!("read stdio: {e}"))?;
            if n == 0 {
                return Err(format!("stdio server closed during {method}"));
            }
            let trimmed = line.trim();
            if trimmed.is_empty() {
                continue;
            }
            let Ok(msg) = app_core::serde_json::from_str::<Value>(trimmed) else {
                continue;
            };
            if msg.get("id").and_then(Value::as_u64) != Some(id) {
                continue; // 通知或其他响应
            }
            if let Some(err) = msg.get("error") {
                let msg = err
                    .get("message")
                    .and_then(Value::as_str)
                    .unwrap_or("json-rpc error");
                return Err(msg.to_string());
            }
            return Ok(msg.get("result").cloned().unwrap_or(Value::Null));
        }
    }
}

impl Drop for StdioAdapter {
    fn drop(&mut self) {
        if let Ok(mut guard) = self.io.lock() {
            *guard = None;
        }
        if let Ok(mut child) = self.child.lock() {
            if let Some(mut c) = child.take() {
                let _ = c.kill();
                let _ = c.wait();
            }
        }
    }
}

fn parse_tools(result: &Value) -> Vec<RemoteTool> {
    result
        .get("tools")
        .and_then(Value::as_array)
        .map(|arr| {
            arr.iter()
                .filter_map(|t| {
                    let name = t.get("name")?.as_str()?.to_string();
                    let description = t
                        .get("description")
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .to_string();
                    let parameters = t
                        .get("inputSchema")
                        .cloned()
                        .unwrap_or_else(|| json!({"type": "object"}));
                    Some(RemoteTool {
                        name,
                        description,
                        parameters,
                    })
                })
                .collect()
        })
        .unwrap_or_default()
}

fn text_of_call_result(result: &Value) -> String {
    let mut parts = Vec::new();
    if let Some(items) = result.get("content").and_then(Value::as_array) {
        for item in items {
            if let Some(t) = item.get("text").and_then(Value::as_str) {
                parts.push(t.to_string());
            } else if let Some(ty) = item.get("type").and_then(Value::as_str) {
                parts.push(format!("[{ty}]"));
            }
        }
    }
    if parts.is_empty() {
        result.to_string()
    } else {
        parts.join("\n")
    }
}

impl Adapter for StdioAdapter {
    fn list_tools(&self) -> Result<Vec<RemoteTool>, String> {
        self.ensure_initialized()?;
        let mut out = Vec::new();
        let mut cursor: Option<String> = None;
        loop {
            let params = match &cursor {
                Some(c) => json!({"cursor": c}),
                None => json!({}),
            };
            let result = self.request("tools/list", params)?;
            out.extend(parse_tools(&result));
            cursor = result
                .get("nextCursor")
                .and_then(Value::as_str)
                .map(str::to_string);
            if cursor.is_none() {
                break;
            }
        }
        Ok(out)
    }

    fn call_tool(&self, tool: &str, args: &Value) -> Result<String, String> {
        self.ensure_initialized()?;
        let result = self.request("tools/call", json!({"name": tool, "arguments": args}))?;
        let text = text_of_call_result(&result);
        if result.get("isError").and_then(Value::as_bool) == Some(true) {
            return Err(text);
        }
        Ok(text)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 写一个最小 Python stdio MCP 假服务器（initialize / tools/list / tools/call）。
    fn fake_server_script(tag: &str) -> std::path::PathBuf {
        let path =
            std::env::temp_dir().join(format!("mcp-fake-stdio-{tag}-{}.py", std::process::id()));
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
            {"name": "echo", "description": "echo text", "inputSchema": {"type": "object", "properties": {"text": {"type": "string"}}}},
            {"name": "boom", "description": "always errors", "inputSchema": {"type": "object"}}
        ]}
    elif method == "tools/call":
        name = msg["params"]["name"]
        args = msg["params"].get("arguments", {})
        if name == "echo":
            res = {"content": [{"type": "text", "text": "echo:" + str(args.get("text", ""))}]}
        elif name == "boom":
            res = {"content": [{"type": "text", "text": "kaboom"}], "isError": True}
        else:
            res = {"content": [{"type": "text", "text": "unknown"}], "isError": True}
    else:
        res = {}
    print(json.dumps({"jsonrpc": "2.0", "id": mid, "result": res}), flush=True)
"#;
        std::fs::write(&path, script).expect("write fake server");
        path
    }

    #[test]
    fn stdio_list_call_error_and_shutdown() {
        let script = fake_server_script("ok");
        let adapter = StdioAdapter::new(
            "python3",
            &[script.to_string_lossy().into_owned()],
            &BTreeMap::new(),
            None,
        );
        let tools = adapter.list_tools().expect("list tools");
        let names: Vec<&str> = tools.iter().map(|t| t.name.as_str()).collect();
        assert_eq!(names, vec!["echo", "boom"]);
        assert_eq!(tools[0].description, "echo text");

        let text = adapter
            .call_tool("echo", &json!({"text": "hi"}))
            .expect("call echo");
        assert_eq!(text, "echo:hi");

        let err = adapter
            .call_tool("boom", &json!({}))
            .expect_err("boom is error");
        assert_eq!(err, "kaboom");

        drop(adapter);
        let _ = std::fs::remove_file(&script);
    }

    #[test]
    fn stdio_spawn_failure_is_err() {
        let adapter = StdioAdapter::new(
            "/nonexistent/definitely-not-a-binary-xyz",
            &[],
            &BTreeMap::new(),
            None,
        );
        let err = adapter.list_tools().expect_err("spawn fails");
        assert!(err.contains("spawn"), "{err}");
    }
}
