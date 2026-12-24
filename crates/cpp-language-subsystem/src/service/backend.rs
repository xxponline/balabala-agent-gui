//! 后端抽象 + clangd 进程实现（change cpp-language-subsystem design D3/D4）：
//! 私有 [`Backend`] trait 之后是 **LSP 客户端**（`Content-Length` 分帧，
//! 手写 ~50 行——design D9 确认无新依赖，`lsp-types` 不引入）与
//! **进程监督**（spawn / 握手 / EOF → Failed / 代际丢弃陈旧应答）。
//!
//! spec: Public API exposes backend-neutral types — 本模块的 wire JSON
//! 手解手组，任何 LSP/协议库类型都不出 crate。
//!
//! **线程形态（clean-batch design D4）**：每实例一条 `cpp-lsp-reader`
//! 读线程独占子进程 stdout——应答/诊断/握手/EOF 经 [`ReaderPort`] 投
//! typed 消息回 actor（pending 配对、状态累积、Failed 落定全在 actor）；
//! 写侧（握手与请求）由 actor handler 经子进程 stdin 直写
//! （`Arc<Mutex<Child>>` 串行化），查询路径永不阻塞在进程上
//! （spec: Analysis runs off the UI thread）。读线程与 opener 线程共享
//! 代际原子（陈旧早退）与首推门集合（wire 级协调，非域状态）。

use std::collections::HashSet;
use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdout, Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use app_core::serde_json::{Value, json};

use crate::types::{ClangdSource, CppDiagnostic, DiagnosticSeverity, SymbolHit, SymbolKind};

/// initialize 应答的 JSON-RPC id（搜索请求 id 从 1 起，互不冲突）。
const HANDSHAKE_ID: u64 = 0;

// ---------- 解析 (design D5; task 2.1) ----------

/// 一次解析结果：可执行文件 + 来源 + 回落提示。
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Resolution {
    /// clangd 可执行文件绝对路径。
    pub bin: PathBuf,
    /// 来源（Configured / Path）。
    pub source: ClangdSource,
    /// 配置路径被跳过时的提示（回落不静默，spec）。
    pub hint: Option<String>,
}

/// 候选文件名（`clangd` / `clangd.exe` 双拼写，平台优先序——task 2.1）。
fn candidate_names() -> [&'static str; 2] {
    if cfg!(windows) {
        ["clangd.exe", "clangd"]
    } else {
        ["clangd", "clangd.exe"]
    }
}

/// 可执行判定：存在 + 是文件 +（unix）任一执行位。
pub(crate) fn is_executable(p: &Path) -> bool {
    let Ok(md) = std::fs::metadata(p) else {
        return false;
    };
    if !md.is_file() {
        return false;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        md.permissions().mode() & 0o111 != 0
    }
    #[cfg(not(unix))]
    {
        true // Windows: 存在即可 spawn（扩展名由候选表保证）
    }
}

/// 目录中找 clangd（双拼写）。
pub(crate) fn find_clangd_in(dir: &Path) -> Option<PathBuf> {
    candidate_names()
        .into_iter()
        .map(|n| dir.join(n))
        .find(|p| is_executable(p))
}

/// 解析顺序（spec: clangd binary resolution prefers configuration then
/// PATH）：配置目录命中 → `Configured`；配置目录缺失/未配置/无产物 →
/// 回落 PATH（带 hint，回落不静默）；两处全落空 → `Err`（"clangd not
/// found" 风格）。
///
/// `path_var` 作参数注入（design D12）：纯函数可测，不碰进程环境。
pub(crate) fn resolve_clangd(
    configured: Option<&Path>,
    path_var: &str,
) -> Result<Resolution, String> {
    let mut missed: Option<PathBuf> = None;
    if let Some(dir) = configured {
        if let Some(bin) = find_clangd_in(dir) {
            return Ok(Resolution {
                bin,
                source: ClangdSource::Configured,
                hint: None,
            });
        }
        missed = Some(dir.to_path_buf());
    }
    let sep = if cfg!(windows) { ';' } else { ':' };
    for dir in path_var.split(sep).filter(|d| !d.is_empty()) {
        if let Some(bin) = find_clangd_in(Path::new(dir)) {
            let hint = missed
                .as_ref()
                .map(|d| format!("configured path {} missed, fell back to PATH", d.display()));
            return Ok(Resolution {
                bin,
                source: ClangdSource::Path,
                hint,
            });
        }
    }
    Err(match missed {
        Some(d) => format!(
            "clangd not found: configured path {} missed and no clangd on PATH",
            d.display()
        ),
        None => "clangd not found on PATH".to_string(),
    })
}

// ---------- URI 编解码 (file:// <-> 路径) ----------

/// 路径 → `file://` URI（百分号编码非 unreserved 字节；`:` 保留供
/// Windows 盘符）。
pub(crate) fn path_to_uri(path: &Path) -> String {
    let raw = path.to_string_lossy();
    let mut out = String::from("file://");
    for b in raw.bytes() {
        match b {
            b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9' | b'-' | b'.' | b'_' | b'~' | b'/' | b':' => {
                out.push(b as char)
            }
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

/// `file://` URI → 路径（解百分号；Windows `file:///C:/...` 去盘符前斜杠）。
pub(crate) fn uri_to_path(uri: &str) -> PathBuf {
    let mut rest = uri.strip_prefix("file://").unwrap_or(uri);
    if let Some(stripped) = rest.strip_prefix('/') {
        let b = stripped.as_bytes();
        if b.len() >= 2 && b[0].is_ascii_alphabetic() && b[1] == b':' {
            rest = stripped; // Windows 盘符形态
        }
    }
    let cb = rest.as_bytes();
    let mut bytes: Vec<u8> = Vec::with_capacity(cb.len());
    let mut i = 0;
    while i < cb.len() {
        if cb[i] == b'%' && i + 2 < cb.len() {
            if let (Some(h), Some(l)) = (
                (cb[i + 1] as char).to_digit(16),
                (cb[i + 2] as char).to_digit(16),
            ) {
                bytes.push((h * 16 + l) as u8);
                i += 3;
                continue;
            }
        }
        bytes.push(cb[i]);
        i += 1;
    }
    PathBuf::from(String::from_utf8_lossy(&bytes).into_owned())
}

// ---------- workspace 源文件清点 (file_count) ----------

const SOURCE_EXTS: [&str; 11] = [
    "c", "cc", "cpp", "cxx", "h", "hh", "hpp", "hxx", "inc", "ipp", "tcc",
];

/// 注入 roots 下的 C/C++ 源文件清单（隐藏项跳过——`.git` 等）。
/// **didOpen 集合与 file_count 同源**（D2 翻转: 诊断覆盖与计数一致）。
pub(crate) fn collect_sources(roots: &[PathBuf]) -> Vec<PathBuf> {
    fn walk(dir: &Path, out: &mut Vec<PathBuf>) {
        let Ok(rd) = std::fs::read_dir(dir) else {
            return;
        };
        for entry in rd.flatten() {
            let name = entry.file_name();
            if name.to_string_lossy().starts_with('.') {
                continue; // 隐藏文件/目录 (.git 等)
            }
            let path = entry.path();
            match entry.file_type() {
                Ok(t) if t.is_dir() => walk(&path, out),
                Ok(t) if t.is_file() => {
                    if path
                        .extension()
                        .and_then(|e| e.to_str())
                        .is_some_and(|e| SOURCE_EXTS.contains(&e))
                    {
                        out.push(path);
                    }
                }
                _ => {}
            }
        }
    }
    let mut out = Vec::new();
    for r in roots {
        walk(r, &mut out);
    }
    out
}

/// didOpen 的 languageId（`.c` → c，其余按 C++ 处理）。
fn language_id(p: &Path) -> &'static str {
    if p.extension().and_then(|e| e.to_str()) == Some("c") {
        "c"
    } else {
        "cpp"
    }
}

// ---------- wire JSON 映射 (spec 字段完备) ----------

/// LSP SymbolKind 数字 → 本 crate 分类（后端中立边界）。
fn map_symbol_kind(lsp: Option<u64>) -> SymbolKind {
    match lsp {
        Some(12) | Some(6) => SymbolKind::Function, // Function / Method
        Some(13) | Some(14) => SymbolKind::Variable, // Variable / Constant
        Some(7) | Some(8) => SymbolKind::Field,     // Property / Field
        Some(2) | Some(3) => SymbolKind::Module,    // Module / Namespace
        _ => SymbolKind::Unknown,
    }
}

/// `workspace/symbol` 结果 → 命中（spec: name, kind, file, line,
/// column），精确 > 前缀 > 子串分级排序（lua 同款排序契约）。
pub(crate) fn map_symbols(result: Option<&Value>, query: &str) -> Vec<SymbolHit> {
    let Some(arr) = result.and_then(Value::as_array) else {
        return Vec::new();
    };
    let lower = query.to_lowercase();
    let rank_of = |name: &str| -> Option<u8> {
        let n = name.to_lowercase();
        if n == lower {
            Some(0)
        } else if n.starts_with(&lower) {
            Some(1)
        } else if n.contains(&lower) {
            Some(2)
        } else {
            None
        }
    };
    let mut ranked: Vec<(u8, SymbolHit)> = arr
        .iter()
        .filter_map(|item| {
            let name = item.get("name")?.as_str()?.to_string();
            let rank = rank_of(&name)?;
            let loc = item.get("location")?;
            let file = uri_to_path(loc.get("uri")?.as_str()?);
            let start = loc.get("range")?.get("start")?;
            let line = start.get("line")?.as_u64()? as u32 + 1; // LSP 0-based → 1-based
            let col = start.get("character")?.as_u64()? as u32 + 1;
            Some((
                rank,
                SymbolHit {
                    name,
                    kind: map_symbol_kind(item.get("kind").and_then(Value::as_u64)),
                    file,
                    line,
                    col,
                },
            ))
        })
        .collect();
    ranked.sort_by(|a, b| {
        a.0.cmp(&b.0)
            .then_with(|| a.1.name.cmp(&b.1.name))
            .then_with(|| a.1.file.cmp(&b.1.file))
            .then_with(|| a.1.line.cmp(&b.1.line))
    });
    ranked.into_iter().map(|(_, h)| h).collect()
}

/// LSP 严重度数字 → 本 crate 枚举（缺省 = 由客户端解释 → Info）。
fn map_severity(lsp: Option<u64>) -> DiagnosticSeverity {
    match lsp {
        Some(1) => DiagnosticSeverity::Error,
        Some(2) => DiagnosticSeverity::Warning,
        Some(3) => DiagnosticSeverity::Info,
        Some(4) => DiagnosticSeverity::Hint,
        _ => DiagnosticSeverity::Info,
    }
}

/// `publishDiagnostics` params → 该文件的诊断全量（按文件替换累积）。
pub(crate) fn map_diagnostics(file: PathBuf, params: &Value) -> Vec<CppDiagnostic> {
    let Some(arr) = params.get("diagnostics").and_then(Value::as_array) else {
        return Vec::new();
    };
    arr.iter()
        .filter_map(|d| {
            let message = d.get("message")?.as_str()?.to_string();
            let start = d.get("range")?.get("start")?;
            let line = start.get("line")?.as_u64()? as u32 + 1;
            let col = start.get("character")?.as_u64()? as u32 + 1;
            Some(CppDiagnostic {
                file: file.clone(),
                line,
                col,
                severity: map_severity(d.get("severity").and_then(Value::as_u64)),
                message,
            })
        })
        .collect()
}

// ---------- Content-Length 分帧 ----------

/// 写一帧（`Content-Length: N\r\n\r\n` + body）。
fn write_frame(out: &mut impl Write, v: &Value) -> std::io::Result<()> {
    let body = v.to_string();
    write!(out, "Content-Length: {}\r\n\r\n{body}", body.len())?;
    out.flush()
}

/// 读一帧：`Ok(None)` = 干净 EOF；头部缺失/坏 JSON = `Err`。
fn read_frame(reader: &mut BufReader<impl Read>) -> std::io::Result<Option<Value>> {
    let mut len: Option<usize> = None;
    loop {
        let mut line = String::new();
        if reader.read_line(&mut line)? == 0 {
            return Ok(None); // EOF（半帧也算退出）
        }
        let line = line.trim_end();
        if line.is_empty() {
            break; // 头部段结束
        }
        if let Some(v) = line.strip_prefix("Content-Length:") {
            len = Some(v.trim().parse().map_err(|e| {
                std::io::Error::new(std::io::ErrorKind::InvalidData, format!("bad length: {e}"))
            })?);
        }
        // 其余头（Content-Type 等）忽略
    }
    let Some(len) = len else {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            "missing Content-Length",
        ));
    };
    let mut buf = vec![0u8; len];
    reader.read_exact(&mut buf)?;
    app_core::serde_json::from_slice(&buf)
        .map(Some)
        .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, format!("bad json: {e}")))
}

// ---------- 后端缝 (clean-batch design D3/D4) ----------

/// 读线程 → actor 的 typed 事件（读线程留任进程 IO，状态归 actor）。
pub(crate) enum ReaderEvent {
    /// initialize 应答到达 → Idle（file_count + elapsed 由 actor 落）。
    HandshakeDone { gen_id: u64, file_count: usize },
    /// 非空诊断推送（按文件累积；空推送只计首推门，不入域状态）。
    Diagnostics {
        gen_id: u64,
        file: PathBuf,
        diags: Vec<CppDiagnostic>,
    },
    /// 搜索应答（actor 按 id 配对 pending + 嵌入式回执直答）。
    SearchResponse {
        gen_id: u64,
        id: u64,
        /// Ok = result 载荷；Err = 服务端错误帧（降级空表）。
        result: Result<Value, String>,
    },
    /// 进程退出（EOF/读错）→ actor 摘本代 pending 回空 + 当前代落 Failed。
    Exit { gen_id: u64, reason: String },
}

/// 读线程投递口（actor 侧实现；进程 IO 线程不认识 actor 类型）。
pub(crate) trait ReaderPort: Send + Sync + 'static {
    fn post(&self, ev: ReaderEvent);
}

impl ReaderPort for app_core::kameo::actor::ActorRef<crate::service::CppIndexService> {
    fn post(&self, ev: ReaderEvent) {
        // fail-fast: 满即弃 + 留痕（actor 已死 = 实例卸载, 进程随 Drop 收尸）。
        if self.tell(ev).try_send().is_err() {
            app_core::log::warn!("cpp reader event dropped (mailbox full/stopped)");
        }
    }
}

/// 换后端缝：壳侧（service actor）只依赖这两个操作 (Drop 即停止)。
pub(crate) trait Backend: Send + Sync {
    /// 起进程：spawn + 写握手 + 起读线程/opener。返回即不阻塞（握手应答
    /// 由读线程异步投 `HandshakeDone`）。`generation` 原子与读/opener 线程
    /// 共享（陈旧早退）；`port` 回投 actor。
    fn start(
        res: &Resolution,
        roots: &[PathBuf],
        generation: Arc<AtomicU64>,
        port: Arc<dyn ReaderPort>,
    ) -> Result<Self, String>
    where
        Self: Sized;

    /// 写一帧 JSON-RPC 请求（search 的 wire 侧）。
    fn request(&self, id: u64, method: &str, params: &Value) -> Result<(), String>;
}

/// clangd 进程 + 分帧 IO（crate 私有实现）。**停止 = Drop**（杀 + 收尸）。
pub(crate) struct ClangdBackend {
    child: Arc<Mutex<Option<Child>>>,
}

impl Backend for ClangdBackend {
    fn start(
        res: &Resolution,
        roots: &[PathBuf],
        generation: Arc<AtomicU64>,
        port: Arc<dyn ReaderPort>,
    ) -> Result<Self, String> {
        let mut child = Command::new(&res.bin)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|e| format!("spawn {}: {e}", res.bin.display()))?;
        let stdout = child
            .stdout
            .take()
            .ok_or_else(|| "clangd stdout unavailable".to_string())?;
        let child = Arc::new(Mutex::new(Some(child)));

        let folders: Vec<Value> = roots
            .iter()
            .map(|r| {
                json!({
                    "uri": path_to_uri(r),
                    "name": r.file_name().map(|n| n.to_string_lossy().into_owned())
                        .unwrap_or_else(|| r.display().to_string()),
                })
            })
            .collect();
        let init = json!({
            "jsonrpc": "2.0", "id": HANDSHAKE_ID, "method": "initialize",
            "params": {
                "processId": std::process::id(),
                "workspaceFolders": folders,
                "capabilities": {}
            }
        });
        let initialized = json!({"jsonrpc": "2.0", "method": "initialized", "params": {}});
        write_child_frame(&child, &init).map_err(|e| format!("initialize write: {e}"))?;
        write_child_frame(&child, &initialized).map_err(|e| format!("initialized write: {e}"))?;

        let files = collect_sources(roots);
        let file_count = files.len();
        // 首推门共享集（读线程记每文件首推含空, opener 轮询后关）——
        // wire 级协调, 读/opener 直接共享, 不经 actor 往返。
        let seen = Arc::new(Mutex::new(HashSet::new()));

        let child_open = Arc::clone(&child);
        let gen_open = Arc::clone(&generation);
        let seen_open = Arc::clone(&seen);
        let roots = roots.to_vec();
        std::thread::Builder::new()
            .name("cpp-lsp-opener".into())
            .spawn(move || opener_loop(child_open, gen_open, roots, seen_open))
            .map_err(|e| format!("spawn opener: {e}"))?;

        std::thread::Builder::new()
            .name("cpp-lsp-reader".into())
            .spawn(move || reader_loop(stdout, port, generation, file_count, seen))
            .map_err(|e| format!("spawn reader: {e}"))?;
        Ok(Self { child })
    }

    fn request(&self, id: u64, method: &str, params: &Value) -> Result<(), String> {
        let v = json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params});
        write_child_frame(&self.child, &v).map_err(|e| format!("write {method}: {e}"))
    }
}

impl Drop for ClangdBackend {
    fn drop(&mut self) {
        kill_child(&self.child);
    }
}

fn kill_child(child: &Arc<Mutex<Option<Child>>>) {
    let mut guard = child.lock().unwrap_or_else(|p| p.into_inner());
    if let Some(mut c) = guard.take() {
        let _ = c.kill();
        let _ = c.wait();
    }
}

fn write_child_frame(child: &Arc<Mutex<Option<Child>>>, v: &Value) -> Result<(), String> {
    let mut guard = child.lock().unwrap_or_else(|p| p.into_inner());
    let c = guard.as_mut().ok_or_else(|| "clangd stopped".to_string())?;
    let stdin = c
        .stdin
        .as_mut()
        .ok_or_else(|| "clangd stdin closed".to_string())?;
    write_frame(stdin, v).map_err(|e| e.to_string())
}

// ---------- opener 线程 (design D2 option B: didOpen → 首推门 → didClose) ----------

const CLOSE_GATE_TIMEOUT: Duration = Duration::from_secs(30);

/// 代际仍当前？（共享原子比对 —— 陈旧早退）。
fn is_current(generation: &AtomicU64, gen_id: u64) -> bool {
    generation.load(Ordering::SeqCst) == gen_id
}

fn opener_loop(
    child: Arc<Mutex<Option<Child>>>,
    generation: Arc<AtomicU64>,
    roots: Vec<PathBuf>,
    seen: Arc<Mutex<HashSet<PathBuf>>>,
) {
    let gen_id = generation.load(Ordering::SeqCst);
    let mut docs: Vec<(PathBuf, String)> = Vec::new();
    for path in collect_sources(&roots) {
        if !is_current(&generation, gen_id) {
            return;
        }
        if let Ok(text) = std::fs::read_to_string(&path) {
            docs.push((path, text));
        }
    }
    for (path, text) in &docs {
        if !is_current(&generation, gen_id) {
            return;
        }
        let frame = json!({
            "jsonrpc": "2.0", "method": "textDocument/didOpen",
            "params": {"textDocument": {
                "uri": path_to_uri(path),
                "languageId": language_id(path),
                "version": 1,
                "text": text,
            }}
        });
        if write_child_frame(&child, &frame).is_err() {
            return;
        }
    }
    let sent: HashSet<PathBuf> = docs.iter().map(|(p, _)| p.clone()).collect();
    let deadline = Instant::now() + CLOSE_GATE_TIMEOUT;
    loop {
        if !is_current(&generation, gen_id) {
            return;
        }
        {
            let se = seen.lock().unwrap_or_else(|e| e.into_inner());
            if sent.iter().all(|f| se.contains(f)) {
                break;
            }
        }
        if Instant::now() >= deadline {
            break;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    let to_close: Vec<PathBuf> = {
        let se = seen.lock().unwrap_or_else(|e| e.into_inner());
        sent.iter().filter(|f| se.contains(*f)).cloned().collect()
    };
    for path in &to_close {
        if !is_current(&generation, gen_id) {
            return;
        }
        let frame = json!({
            "jsonrpc": "2.0", "method": "textDocument/didClose",
            "params": {"textDocument": {"uri": path_to_uri(path)}}
        });
        if write_child_frame(&child, &frame).is_err() {
            return;
        }
    }
}

// ---------- 读线程（投 typed 事件回 actor） ----------

fn reader_loop(
    stdout: ChildStdout,
    port: Arc<dyn ReaderPort>,
    generation: Arc<AtomicU64>,
    file_count: usize,
    seen: Arc<Mutex<HashSet<PathBuf>>>,
) {
    let gen_id = generation.load(Ordering::SeqCst);
    let mut reader = BufReader::new(stdout);
    loop {
        match read_frame(&mut reader) {
            Ok(None) => {
                port.post(ReaderEvent::Exit {
                    gen_id,
                    reason: "clangd exited".into(),
                });
                return;
            }
            Err(e) => {
                port.post(ReaderEvent::Exit {
                    gen_id,
                    reason: format!("clangd read error: {e}"),
                });
                return;
            }
            Ok(Some(v)) => {
                if let Some(reason) = on_message(&port, &generation, gen_id, &v, file_count, &seen)
                {
                    port.post(ReaderEvent::Exit { gen_id, reason });
                    return;
                }
            }
        }
    }
}

/// 处理一帧；`Some(reason)` = 读线程应退出（投 Exit）。
fn on_message(
    port: &Arc<dyn ReaderPort>,
    generation: &AtomicU64,
    gen_id: u64,
    v: &Value,
    file_count: usize,
    seen: &Arc<Mutex<HashSet<PathBuf>>>,
) -> Option<String> {
    let Some(id) = v.get("id").and_then(Value::as_u64) else {
        if v.get("method").and_then(Value::as_str) == Some("textDocument/publishDiagnostics") {
            accumulate_diag(port, generation, gen_id, v, seen);
        }
        return None;
    };
    if id == HANDSHAKE_ID {
        if let Some(err) = v.get("error").and_then(Value::as_str) {
            return Some(format!("initialize failed: {err}"));
        }
        port.post(ReaderEvent::HandshakeDone { gen_id, file_count });
        return None;
    }
    // 搜索应答：投回 actor 按 id 配对（pending 在 actor 侧）。
    let result = match v.get("error") {
        Some(e) => Err(e.to_string()),
        None => Ok(v.get("result").cloned().unwrap_or(Value::Null)),
    };
    port.post(ReaderEvent::SearchResponse { gen_id, id, result });
    None
}

/// `publishDiagnostics`：首推门计数（含空，读线程直接共享 seen）+
/// 非空诊断投 actor 累积。空推送不覆盖域状态（design D2 option B）。
fn accumulate_diag(
    port: &Arc<dyn ReaderPort>,
    generation: &AtomicU64,
    gen_id: u64,
    v: &Value,
    seen: &Arc<Mutex<HashSet<PathBuf>>>,
) {
    let Some(params) = v.get("params") else {
        return;
    };
    let Some(uri) = params.get("uri").and_then(Value::as_str) else {
        return;
    };
    let file = uri_to_path(uri);
    if !is_current(generation, gen_id) {
        return;
    }
    seen.lock()
        .unwrap_or_else(|e| e.into_inner())
        .insert(file.clone());
    let diags = map_diagnostics(file.clone(), params);
    if diags.is_empty() {
        return;
    }
    port.post(ReaderEvent::Diagnostics {
        gen_id,
        file,
        diags,
    });
}

/// 后端纯函数测试（task 2.1/2.3 — 解析三路 / URI / 清点 / wire 映射）。
#[cfg(test)]
#[path = "backend_tests.rs"]
mod tests;
