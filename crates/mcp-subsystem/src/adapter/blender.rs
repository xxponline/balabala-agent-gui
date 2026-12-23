//! `blender-lab` 原生适配器：Blender lab MCP 插件 socket 协议
//! （裸 TCP，JSON + `\0` 帧；`{"type":"execute","code":...,"strict_json":false}`）。
//!
//! 插件本身不是 MCP 工具服务器，而是 Python 执行口；本适配器把它转成四条
//! 固定工具（对齐既有桥接脚本）：`execute_code` / `get_scene_info` /
//! `list_objects` / `get_object_info`。每次请求新建连接（插件行为）。

use std::io::{Read, Write};
use std::net::{TcpStream, ToSocketAddrs};
use std::time::Duration;

use app_core::serde_json::{Value, json};

use super::{Adapter, RemoteTool};

pub struct BlenderLabAdapter {
    host: String,
    port: u16,
    connect_timeout: Duration,
    timeout: Duration,
}

impl BlenderLabAdapter {
    pub fn new(host: &str, port: u16, connect_timeout_s: u64, timeout_s: u64) -> Self {
        Self {
            host: host.to_string(),
            port,
            connect_timeout: Duration::from_secs(connect_timeout_s.max(1)),
            timeout: Duration::from_secs(timeout_s.max(1)),
        }
    }

    /// 发送一次 `execute` 请求，返回 `result` 字段。
    pub fn execute(&self, code: &str) -> Result<Value, String> {
        let addr = format!("{}:{}", self.host, self.port);
        let sock = addr
            .to_socket_addrs()
            .map_err(|e| format!("resolve {addr}: {e}"))?
            .next()
            .ok_or_else(|| format!("resolve {addr}: no address"))?;
        let mut stream = TcpStream::connect_timeout(&sock, self.connect_timeout)
            .map_err(|e| format!("connect {addr}: {e}"))?;
        let _ = stream.set_read_timeout(Some(self.timeout));
        let _ = stream.set_write_timeout(Some(self.timeout));
        let payload = json!({"type": "execute", "code": code, "strict_json": false});
        let mut bytes = app_core::serde_json::to_vec(&payload).map_err(|e| e.to_string())?;
        bytes.push(0);
        stream
            .write_all(&bytes)
            .and_then(|_| stream.flush())
            .map_err(|e| format!("write {addr}: {e}"))?;

        let mut buf = Vec::new();
        let mut chunk = [0u8; 4096];
        loop {
            let n = stream
                .read(&mut chunk)
                .map_err(|e| format!("read {addr}: {e}"))?;
            if n == 0 {
                return Err("blender-lab closed connection without terminator".to_string());
            }
            if let Some(pos) = chunk[..n].iter().position(|b| *b == 0) {
                buf.extend_from_slice(&chunk[..pos]);
                break;
            }
            buf.extend_from_slice(&chunk[..n]);
        }
        let text = String::from_utf8_lossy(&buf).into_owned();
        let resp: Value = app_core::serde_json::from_str(&text)
            .map_err(|e| format!("bad blender-lab response: {e}: {text}"))?;
        match resp.get("status").and_then(Value::as_str) {
            Some("ok") => Ok(resp.get("result").cloned().unwrap_or(Value::Null)),
            Some("error") => Err(resp
                .get("message")
                .and_then(Value::as_str)
                .unwrap_or("blender-lab error")
                .to_string()),
            _ => Err(format!("unexpected blender-lab response: {text}")),
        }
    }
}

fn result_text(v: &Value) -> String {
    match v {
        Value::String(s) => s.clone(),
        other => {
            app_core::serde_json::to_string_pretty(other).unwrap_or_else(|_| other.to_string())
        }
    }
}

const TOOLS: [(&str, &str, &str); 4] = [
    (
        "execute_code",
        "Execute arbitrary Python code in Blender (import bpy inside the code).",
        r#"{"type":"object","properties":{"code":{"type":"string","description":"Python code to execute in Blender"}},"required":["code"]}"#,
    ),
    (
        "get_scene_info",
        "Get a summary of the current Blender scene (name, object count, objects).",
        r#"{"type":"object","properties":{},"additionalProperties":false}"#,
    ),
    (
        "list_objects",
        "List the names of all objects in the current Blender scene.",
        r#"{"type":"object","properties":{},"additionalProperties":false}"#,
    ),
    (
        "get_object_info",
        "Get detailed info (type, location, dimensions, materials) of one Blender object by name.",
        r#"{"type":"object","properties":{"name":{"type":"string","description":"Object name"}},"required":["name"],"additionalProperties":false}"#,
    ),
];

const SCENE_INFO_CODE: &str = "import bpy, json\nscene = bpy.context.scene\nobjects = [{'name': o.name, 'type': o.type} for o in scene.objects]\nprint(json.dumps({'scene': scene.name, 'object_count': len(objects), 'objects': objects[:50]}))";

const LIST_OBJECTS_CODE: &str =
    "import bpy, json\nprint(json.dumps([o.name for o in bpy.context.scene.objects]))";

const OBJECT_INFO_CODE_TEMPLATE: &str = "import bpy, json\no = bpy.data.objects.get(__NAME__)\nif o is None:\n    print(json.dumps({'error': 'object not found'}))\nelse:\n    print(json.dumps({'name': o.name, 'type': o.type, 'location': list(o.location), 'dimensions': list(o.dimensions), 'materials': [m.name for m in o.data.materials] if hasattr(o.data, 'materials') else []}))";

impl Adapter for BlenderLabAdapter {
    fn list_tools(&self) -> Result<Vec<RemoteTool>, String> {
        // 轻探活：发一次空执行，确认插件在听（并验证协议）。
        let _ = self.execute("print('ok')")?;
        Ok(TOOLS
            .iter()
            .map(|(name, description, schema)| RemoteTool {
                name: (*name).to_string(),
                description: (*description).to_string(),
                parameters: app_core::serde_json::from_str(schema)
                    .unwrap_or_else(|_| json!({"type": "object"})),
            })
            .collect())
    }

    fn call_tool(&self, tool: &str, args: &Value) -> Result<String, String> {
        match tool {
            "execute_code" => {
                let code = args
                    .get("code")
                    .and_then(Value::as_str)
                    .ok_or_else(|| "execute_code requires string field `code`".to_string())?;
                let out = self.execute(code)?;
                Ok(result_text(&out))
            }
            "get_scene_info" => Ok(result_text(&self.execute(SCENE_INFO_CODE)?)),
            "list_objects" => Ok(result_text(&self.execute(LIST_OBJECTS_CODE)?)),
            "get_object_info" => {
                let name = args
                    .get("name")
                    .and_then(Value::as_str)
                    .ok_or_else(|| "get_object_info requires string field `name`".to_string())?;
                let code = OBJECT_INFO_CODE_TEMPLATE.replace(
                    "__NAME__",
                    &app_core::serde_json::to_string(name).unwrap_or_else(|_| "\"\"".to_string()),
                );
                Ok(result_text(&self.execute(&code)?))
            }
            other => Err(format!("unknown blender-lab tool: {other}")),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::TcpListener;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, Ordering};

    /// 假 Blender lab 插件：按 JSON + `\0` 回 `status: ok/error`。
    fn spawn_fake_blender(mode: &'static str) -> (u16, Arc<AtomicBool>) {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
        let port = listener.local_addr().expect("addr").port();
        let stop = Arc::new(AtomicBool::new(false));
        let stop2 = stop.clone();
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                if stop2.load(Ordering::Relaxed) {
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
                let req: Value = app_core::serde_json::from_slice(&buf).unwrap_or(Value::Null);
                let ty = req.get("type").and_then(Value::as_str).unwrap_or("");
                let mut resp = if ty != "execute" {
                    json!({"status":"error","message":"only execute supported"})
                } else if mode == "error" {
                    json!({"status":"error","message":"Traceback: boom"})
                } else {
                    json!({"status":"ok","result":{"executed": req.get("code").and_then(Value::as_str).unwrap_or("")}})
                };
                let mut out = app_core::serde_json::to_vec(&resp).unwrap();
                out.push(0);
                let _ = stream.write_all(&out);
                resp = Value::Null;
                let _ = resp;
            }
        });
        (port, stop)
    }

    #[test]
    fn blender_lists_four_tools_and_calls() {
        let (port, stop) = spawn_fake_blender("ok");
        let adapter = BlenderLabAdapter::new("127.0.0.1", port, 2, 2);
        let tools = adapter.list_tools().expect("list");
        let names: Vec<&str> = tools.iter().map(|t| t.name.as_str()).collect();
        assert_eq!(
            names,
            vec![
                "execute_code",
                "get_scene_info",
                "list_objects",
                "get_object_info"
            ]
        );
        let text = adapter
            .call_tool("execute_code", &json!({"code": "print(1)"}))
            .expect("call");
        assert!(text.contains("print(1)"), "{text}");
        stop.store(true, Ordering::Relaxed);
    }

    #[test]
    fn blender_error_response_and_closed_port() {
        let (port, stop) = spawn_fake_blender("error");
        let adapter = BlenderLabAdapter::new("127.0.0.1", port, 2, 2);
        let err = adapter
            .call_tool("list_objects", &json!({}))
            .expect_err("error");
        assert!(err.contains("Traceback: boom"), "{err}");
        stop.store(true, Ordering::Relaxed);

        // 关闭端口：连接失败。
        let closed = BlenderLabAdapter::new("127.0.0.1", 1, 1, 1);
        let err = closed.list_tools().expect_err("closed port");
        assert!(err.contains("connect") || err.contains("resolve"), "{err}");
    }
}
