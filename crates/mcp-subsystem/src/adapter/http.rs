//! MCP `streamable-http` 适配器：JSON-RPC POST（最小 HTTP/1.1 客户端，仅
//! `http://`；每请求短连接）。

use std::collections::BTreeMap;
use std::io::{Read, Write};
use std::net::TcpStream;
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use app_core::serde_json::{Value, json};

use super::{Adapter, RemoteTool};

const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);
const IO_TIMEOUT: Duration = Duration::from_secs(120);

pub struct StreamableHttpAdapter {
    url: String,
    headers: BTreeMap<String, String>,
    initialized: Mutex<bool>,
    session_id: Mutex<Option<String>>,
    next_id: AtomicU64,
}

impl StreamableHttpAdapter {
    pub fn new(url: &str, headers: &BTreeMap<String, String>) -> Self {
        Self {
            url: url.to_string(),
            headers: headers.clone(),
            initialized: Mutex::new(false),
            session_id: Mutex::new(None),
            next_id: AtomicU64::new(1),
        }
    }

    fn endpoint(&self) -> Result<(String, u16, String), String> {
        let rest = self
            .url
            .strip_prefix("http://")
            .ok_or_else(|| format!("unsupported url (only http:// in v1): {}", self.url))?;
        let (authority, path) = match rest.split_once('/') {
            Some((a, p)) => (a, format!("/{p}")),
            None => (rest, "/".to_string()),
        };
        let (host, port) = match authority.rsplit_once(':') {
            Some((h, p)) => (
                h.to_string(),
                p.parse::<u16>().map_err(|e| format!("bad port: {e}"))?,
            ),
            None => (authority.to_string(), 80),
        };
        Ok((host, port, path))
    }

    fn post(&self, payload: &Value) -> Result<(BTreeMap<String, String>, String), String> {
        let (host, port, path) = self.endpoint()?;
        let addr = format!("{host}:{port}");
        let sock_addr = std::net::ToSocketAddrs::to_socket_addrs(&addr)
            .map_err(|e| format!("resolve {addr}: {e}"))?
            .next()
            .ok_or_else(|| format!("resolve {addr}: no address"))?;
        let mut stream = TcpStream::connect_timeout(&sock_addr, CONNECT_TIMEOUT)
            .map_err(|e| format!("connect {addr}: {e}"))?;
        let _ = stream.set_read_timeout(Some(IO_TIMEOUT));
        let _ = stream.set_write_timeout(Some(IO_TIMEOUT));

        let body = app_core::serde_json::to_string(payload).map_err(|e| e.to_string())?;
        let mut req = String::new();
        req.push_str(&format!("POST {path} HTTP/1.1\r\n"));
        req.push_str(&format!("Host: {host}:{port}\r\n"));
        req.push_str("Content-Type: application/json\r\n");
        req.push_str("Accept: application/json, text/event-stream\r\n");
        req.push_str("Connection: close\r\n");
        if let Some(sid) = self.session_id.lock().expect("session id").clone() {
            req.push_str(&format!("Mcp-Session-Id: {sid}\r\n"));
        }
        for (k, v) in &self.headers {
            req.push_str(&format!("{k}: {v}\r\n"));
        }
        req.push_str(&format!("Content-Length: {}\r\n\r\n", body.len()));
        req.push_str(&body);
        stream
            .write_all(req.as_bytes())
            .and_then(|_| stream.flush())
            .map_err(|e| format!("write http: {e}"))?;

        let mut raw = Vec::new();
        stream
            .read_to_end(&mut raw)
            .map_err(|e| format!("read http: {e}"))?;
        let text = String::from_utf8_lossy(&raw).into_owned();
        let (head, _body) = text
            .split_once("\r\n\r\n")
            .ok_or_else(|| "malformed http response".to_string())?;
        let mut lines = head.lines();
        let status_line = lines.next().unwrap_or("");
        let status: u16 = status_line
            .split_whitespace()
            .nth(1)
            .and_then(|s| s.parse().ok())
            .ok_or_else(|| format!("bad status line: {status_line}"))?;
        let mut headers = BTreeMap::new();
        for line in lines {
            if let Some((k, v)) = line.split_once(':') {
                headers.insert(k.trim().to_ascii_lowercase(), v.trim().to_string());
            }
        }
        if let Some(sid) = headers.get("mcp-session-id") {
            *self.session_id.lock().expect("session id") = Some(sid.clone());
        }
        if !(200..300).contains(&status) {
            return Err(format!("http {status} from {addr}{path}"));
        }
        // 响应体按 Content-Length 截取（Connection: close 下尾部即 body）。
        let body = match headers
            .get("content-length")
            .and_then(|s| s.parse::<usize>().ok())
        {
            Some(n) => {
                let full = &text;
                let start = full.len() - _body.len();
                full[start..].chars().take(n).collect::<String>()
            }
            None => _body.to_string(),
        };
        Ok((headers, body))
    }

    fn parse_response(
        &self,
        headers: &BTreeMap<String, String>,
        body: &str,
        id: u64,
    ) -> Result<Value, String> {
        let content_type = headers
            .get("content-type")
            .map(String::as_str)
            .unwrap_or("application/json");
        if content_type.contains("text/event-stream") {
            for line in body.lines() {
                let Some(data) = line.strip_prefix("data:") else {
                    continue;
                };
                let Ok(msg) = app_core::serde_json::from_str::<Value>(data.trim()) else {
                    continue;
                };
                if msg.get("id").and_then(Value::as_u64) == Some(id) {
                    return extract_result(msg);
                }
            }
            return Err("no matching response in event stream".to_string());
        }
        let msg: Value = app_core::serde_json::from_str(body.trim())
            .map_err(|e| format!("bad json response: {e}"))?;
        extract_result(msg)
    }

    fn rpc(&self, method: &str, params: Value) -> Result<Value, String> {
        let id = self.next_id.fetch_add(1, Ordering::Relaxed);
        let payload = json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params});
        let (headers, body) = self.post(&payload)?;
        self.parse_response(&headers, &body, id)
    }

    fn notify(&self, method: &str, params: Value) -> Result<(), String> {
        let payload = json!({"jsonrpc": "2.0", "method": method, "params": params});
        let _ = self.post(&payload)?;
        Ok(())
    }

    fn ensure_initialized(&self) -> Result<(), String> {
        let mut init = self.initialized.lock().expect("http init");
        if *init {
            return Ok(());
        }
        self.rpc(
            "initialize",
            json!({
                "protocolVersion": "2025-03-26",
                "capabilities": {},
                "clientInfo": {"name": "balabala-agent-gui", "version": env!("CARGO_PKG_VERSION")}
            }),
        )?;
        self.notify("notifications/initialized", json!({}))?;
        *init = true;
        Ok(())
    }
}

fn extract_result(msg: Value) -> Result<Value, String> {
    if let Some(err) = msg.get("error") {
        let text = err
            .get("message")
            .and_then(Value::as_str)
            .unwrap_or("json-rpc error");
        return Err(text.to_string());
    }
    Ok(msg.get("result").cloned().unwrap_or(Value::Null))
}

impl Adapter for StreamableHttpAdapter {
    fn list_tools(&self) -> Result<Vec<RemoteTool>, String> {
        self.ensure_initialized()?;
        let mut out = Vec::new();
        let mut cursor: Option<String> = None;
        loop {
            let params = match &cursor {
                Some(c) => json!({"cursor": c}),
                None => json!({}),
            };
            let result = self.rpc("tools/list", params)?;
            if let Some(tools) = result.get("tools").and_then(Value::as_array) {
                for t in tools {
                    let Some(name) = t.get("name").and_then(Value::as_str) else {
                        continue;
                    };
                    out.push(RemoteTool {
                        name: name.to_string(),
                        description: t
                            .get("description")
                            .and_then(Value::as_str)
                            .unwrap_or("")
                            .to_string(),
                        parameters: t
                            .get("inputSchema")
                            .cloned()
                            .unwrap_or_else(|| json!({"type": "object"})),
                    });
                }
            }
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
        let result = self.rpc("tools/call", json!({"name": tool, "arguments": args}))?;
        let text = call_text(&result);
        if result.get("isError").and_then(Value::as_bool) == Some(true) {
            return Err(text);
        }
        Ok(text)
    }
}

fn call_text(result: &Value) -> String {
    let mut parts = Vec::new();
    if let Some(items) = result.get("content").and_then(Value::as_array) {
        for item in items {
            if let Some(t) = item.get("text").and_then(Value::as_str) {
                parts.push(t.to_string());
            }
        }
    }
    if parts.is_empty() {
        result.to_string()
    } else {
        parts.join("\n")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{BufRead, BufReader};
    use std::net::TcpListener;
    #[allow(unused_imports)]
    use std::sync::Arc;

    fn spawn_fake_http() -> (String, std::sync::Arc<std::sync::atomic::AtomicBool>) {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
        let addr = listener.local_addr().expect("addr");
        let stop = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let stop2 = stop.clone();
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                if stop2.load(Ordering::Relaxed) {
                    break;
                }
                let Ok(mut stream) = stream else { break };
                let mut reader = BufReader::new(stream.try_clone().expect("clone"));
                let mut len = 0usize;
                loop {
                    let mut line = String::new();
                    if reader.read_line(&mut line).unwrap_or(0) == 0 {
                        break;
                    }
                    if let Some(v) = line.to_ascii_lowercase().strip_prefix("content-length:") {
                        len = v.trim().parse().unwrap_or(0);
                    }
                    if line == "\r\n" {
                        break;
                    }
                }
                let mut body = vec![0u8; len];
                let _ = std::io::Read::read_exact(&mut reader, &mut body);
                let req: Value = app_core::serde_json::from_slice(&body).unwrap_or(Value::Null);
                let method = req.get("method").and_then(Value::as_str).unwrap_or("");
                let id = req.get("id").cloned().unwrap_or(Value::Null);
                let reply = match method {
                    "initialize" => {
                        json!({"jsonrpc":"2.0","id":id,"result":{"protocolVersion":"2025-03-26","capabilities":{}}})
                    }
                    "tools/list" => {
                        json!({"jsonrpc":"2.0","id":id,"result":{"tools":[{"name":"ping","description":"ping tool","inputSchema":{"type":"object"}}]}})
                    }
                    "tools/call" => {
                        json!({"jsonrpc":"2.0","id":id,"result":{"content":[{"type":"text","text":"pong"}]}})
                    }
                    _ => json!({"jsonrpc":"2.0","id":id,"result":{}}),
                };
                if method == "notifications/initialized" {
                    let resp =
                        "HTTP/1.1 202 Accepted\r\nContent-Length: 0\r\nConnection: close\r\n\r\n";
                    let _ = stream.write_all(resp.as_bytes());
                    continue;
                }
                let text = app_core::serde_json::to_string(&reply).unwrap();
                let resp = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nMcp-Session-Id: test-session\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                    text.len(),
                    text
                );
                let _ = stream.write_all(resp.as_bytes());
            }
        });
        (format!("http://{addr}/mcp"), stop)
    }

    #[test]
    fn http_list_and_call() {
        let (url, stop) = spawn_fake_http();
        let adapter = StreamableHttpAdapter::new(&url, &BTreeMap::new());
        let tools = adapter.list_tools().expect("list");
        assert_eq!(tools.len(), 1);
        assert_eq!(tools[0].name, "ping");
        let text = adapter.call_tool("ping", &json!({})).expect("call");
        assert_eq!(text, "pong");
        stop.store(true, Ordering::Relaxed);
    }

    #[test]
    fn http_failure_is_err() {
        let adapter = StreamableHttpAdapter::new("http://127.0.0.1:1/mcp", &BTreeMap::new());
        let err = adapter.list_tools().expect_err("connect fails");
        assert!(err.contains("connect") || err.contains("resolve"), "{err}");
        let https = StreamableHttpAdapter::new("https://example.com/mcp", &BTreeMap::new());
        assert!(https.list_tools().is_err());
    }
}
