//! 后端抽象 + clangd 进程实现（change cpp-language-service design D3/D4）：
//! 私有 [`Backend`] trait 之后是 **LSP 客户端**（`Content-Length` 分帧，
//! 手写 ~50 行——design D9 确认无新依赖，`lsp-types` 不引入）与
//! **进程监督**（spawn / 握手 / EOF → Failed / 代际丢弃陈旧应答）。
//!
//! spec: Public API exposes backend-neutral types — 本模块的 wire JSON
//! 手解手组，任何 LSP/协议库类型都不出 crate。
//!
//! **线程形态（design D4）**：每实例一条 `cpp-lsp-reader` 读线程独占
//! 子进程 stdout——应答按 pending map 配对回执、推送按代际累积进共享
//! 状态、EOF 落 Failed；写侧（握手与请求）由 `handle()` 经子进程 stdin
//! 直写（`Arc<Mutex<Child>>` 串行化），查询路径永不阻塞在进程上
//! （spec: Analysis runs off the UI thread）。

use std::collections::HashSet;
use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdout, Command, Stdio};
use std::sync::{Arc, Mutex, RwLock};
use std::time::{Duration, Instant};

use serde_json::{Value, json};
use service_core::{Messaging, Payload};

use crate::contract::{KIND_CPP_SEARCH_REPLY, SearchHits};
use crate::service::{Pending, ServiceState, flush_trailing, push_if_due, read_of, write_of};
use crate::types::{
    ClangdSource, CppDiagnostic, DiagnosticSeverity, IndexPhase, SymbolHit, SymbolKind,
};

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
            let hint = missed.as_ref().map(|d| {
                format!(
                    "configured path {} missed, fell back to PATH",
                    d.display()
                )
            });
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
        Some(12) | Some(6) => SymbolKind::Function,   // Function / Method
        Some(13) | Some(14) => SymbolKind::Variable, // Variable / Constant
        Some(7) | Some(8) => SymbolKind::Field,      // Property / Field
        Some(2) | Some(3) => SymbolKind::Module,     // Module / Namespace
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
    serde_json::from_slice(&buf)
        .map(Some)
        .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, format!("bad json: {e}")))
}

// ---------- 后端缝 (design D3; task 2.1) ----------

/// 读线程与服务面共享的三件套（可克隆进线程/尾推）。
#[derive(Clone)]
pub(crate) struct Shared {
    /// 实例态状态（代际/状态/诊断/推送时钟）。
    pub state: Arc<RwLock<ServiceState>>,
    /// 搜索请求 pending map（corr 配对的 wire 侧一半）。
    pub pending: Arc<Mutex<Pending>>,
    /// 出站能力（回执 + 快照推送）。
    pub outbound: Arc<dyn Messaging>,
}

/// 换后端缝（design D3）：壳侧（service.rs）只依赖这两个操作 (Drop 即停止)。
/// `Send + Sync`：服务实例本体要求（`Service: Send + Sync`），子进程
/// 句柄经 `Arc<Mutex<…>>` 满足。
pub(crate) trait Backend: Send + Sync {
    /// 为一次解析起进程：spawn + 写握手（`initialize` id0 + `initialized`）
    /// + 起读线程。返回即不阻塞（握手应答由读线程异步落 Idle）。
    fn start(
        res: &Resolution,
        roots: &[PathBuf],
        generation: u64,
        shared: Shared,
    ) -> Result<Self, String>
    where
        Self: Sized;

    /// 写一帧 JSON-RPC 请求（search ask 的 wire 侧）。
    fn request(&self, id: u64, method: &str, params: &Value) -> Result<(), String>;
}

/// clangd 进程 + 分帧 IO（crate 私有实现）。
///
/// **停止 = Drop**：`client = None` 即杀 + 收尸（`kill_child`）——
/// 无需显式 `stop`，换代/清空/卸载同一条路径。
pub(crate) struct ClangdBackend {
    /// `take()` 后的子进程——写（握手/请求）与杀都经此串行化；
    /// stdout 已移交读线程。
    child: Arc<Mutex<Option<Child>>>,
}

impl Backend for ClangdBackend {
    fn start(res: &Resolution, roots: &[PathBuf], generation: u64, shared: Shared) -> Result<Self, String> {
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

        // 握手按序直写（spec: drives the initialize handshake）：
        // initialize(id0) 携带注入 roots 为 workspaceFolders；clangd 先见
        // initialize 再见 initialized（wire 顺序正确，无需等应答再发）。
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

        // D2 翻转 (option B): didOpen 集合 = 源文件清单 (与 file_count 同源)。
        let files = collect_sources(roots);
        let file_count = files.len();
        // 首推门共享集: 读线程记"每文件首个推送"（含空）, opener 线程轮询后关。
        let seen = Arc::new(Mutex::new(HashSet::new()));

        // opener 线程 (D2): didOpen burst → 首推门 → didClose burst。
        let child_open = Arc::clone(&child);
        let shared_open = shared.clone();
        let seen_open = Arc::clone(&seen);
        let roots = roots.to_vec();
        std::thread::Builder::new()
            .name("cpp-lsp-opener".into())
            .spawn(move || {
                opener_loop(child_open, shared_open, generation, roots, seen_open)
            })
            .map_err(|e| format!("spawn opener: {e}"))?;

        // 读线程独占 stdout (design D4 reader + opener 双线程)。
        std::thread::Builder::new()
            .name("cpp-lsp-reader".into())
            .spawn(move || reader_loop(stdout, shared, generation, file_count, seen))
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
        kill_child(&self.child); // 注入替换/清空/卸载 → 杀 + 收尸
    }
}

fn kill_child(child: &Arc<Mutex<Option<Child>>>) {
    let mut guard = child.lock().unwrap_or_else(|p| p.into_inner());
    if let Some(mut c) = guard.take() {
        let _ = c.kill();
        let _ = c.wait(); // 收尸防僵尸
    }
}

/// 写一帧到子进程 stdin（握手/请求/didOpen/didClose 共用——子进程句柄
/// 串行化, 多线程写不交错）。
fn write_child_frame(child: &Arc<Mutex<Option<Child>>>, v: &Value) -> Result<(), String> {
    let mut guard = child.lock().unwrap_or_else(|p| p.into_inner());
    let c = guard.as_mut().ok_or_else(|| "clangd stopped".to_string())?;
    let stdin = c.stdin.as_mut().ok_or_else(|| "clangd stdin closed".to_string())?;
    write_frame(stdin, v).map_err(|e| e.to_string())
}

// ---------- opener 线程 (design D2 option B: didOpen → 首推门 → didClose) ----------

/// 首推门等待上限：超时只关"已见首推"的文件（诊断已落袋），其余保持
/// 打开（病态 clangd 不阻塞 Idle——Idle 在握手时已标, 见 reader）。
const CLOSE_GATE_TIMEOUT: Duration = Duration::from_secs(30);

/// didOpen burst → 等每文件首个 `publishDiagnostics` → didClose burst。
///
/// **为什么必须等首推**：clangd 关闭后不再推诊断（"removeDocument()
/// guarantees no diagnostic callbacks will be executed after it returns"）
/// — 关早了该文件诊断永远丢。**为什么空推送也算首推**：无错文件的首次
/// 推送就是空列表（构建完成信号）。与读线程反向流动（写 stdin / 读
/// stdout）→ 无管道死锁；与 search 请求经子进程句柄串行化 → 帧不交错。
fn opener_loop(
    child: Arc<Mutex<Option<Child>>>,
    shared: Shared,
    generation: u64,
    roots: Vec<PathBuf>,
    seen: Arc<Mutex<HashSet<PathBuf>>>,
) {
    // 1. 读全部源文件内容（锁外 fs 读；换代即止）。
    let mut docs: Vec<(PathBuf, String)> = Vec::new();
    for path in collect_sources(&roots) {
        if !is_current(&shared, generation) {
            return; // 新注入接管
        }
        if let Ok(text) = std::fs::read_to_string(&path) {
            docs.push((path, text));
        }
        // 读失败的文件不进 sent — 不会卡门（file_count 仍按清单计, v1 口径）。
    }

    // 2. didOpen burst（版本恒 1 — 无 didChange, design D2）。
    for (path, text) in &docs {
        if !is_current(&shared, generation) {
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
            return; // 进程已亡（换代杀/EOF）— 读线程会落 Failed
        }
    }

    // 3. 首推门（design D2 option B）：每文件首个推送（含空）到达才可关。
    let sent: HashSet<PathBuf> = docs.iter().map(|(p, _)| p.clone()).collect();
    let deadline = Instant::now() + CLOSE_GATE_TIMEOUT;
    loop {
        if !is_current(&shared, generation) {
            return;
        }
        {
            let se = seen.lock().unwrap_or_else(|e| e.into_inner());
            if sent.iter().all(|f| se.contains(f)) {
                break; // 门达成（sent 空集时立即成立）
            }
        }
        if Instant::now() >= deadline {
            break; // 超时 → 下面只关已见首推的
        }
        std::thread::sleep(Duration::from_millis(50));
    }

    // 4. didClose：门达成 → sent 全在 seen → 全关；超时 → 只关已见的
    // （单个 filter 表达式同时覆盖两态）。
    let to_close: Vec<PathBuf> = {
        let se = seen.lock().unwrap_or_else(|e| e.into_inner());
        sent.iter().filter(|f| se.contains(*f)).cloned().collect()
    };
    for path in &to_close {
        if !is_current(&shared, generation) {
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

// ---------- 读线程 ----------

/// 读循环：分帧 → 应答配对 / 推送累积+首推门计数 / 握手落 Idle / EOF → Failed。
fn reader_loop(
    stdout: ChildStdout,
    shared: Shared,
    generation: u64,
    file_count: usize,
    seen: Arc<Mutex<HashSet<PathBuf>>>,
) {
    let mut reader = BufReader::new(stdout);
    loop {
        match read_frame(&mut reader) {
            Ok(None) => {
                on_exit(&shared, generation, "clangd exited");
                return;
            }
            Err(e) => {
                on_exit(&shared, generation, &format!("clangd read error: {e}"));
                return;
            }
            Ok(Some(v)) => {
                if let Some(reason) = on_message(&shared, generation, &v, file_count, &seen) {
                    on_exit(&shared, generation, &reason);
                    return;
                }
            }
        }
    }
}

/// 处理一帧；`Some(reason)` = 读线程应退出（并落 Failed）。
fn on_message(
    shared: &Shared,
    generation: u64,
    v: &Value,
    file_count: usize,
    seen: &Arc<Mutex<HashSet<PathBuf>>>,
) -> Option<String> {
    // 无 id = 通知（推送）
    let Some(id) = v.get("id").and_then(Value::as_u64) else {
        if v.get("method").and_then(Value::as_str) == Some("textDocument/publishDiagnostics") {
            accumulate_diag(shared, generation, v, seen);
        }
        return None;
    };
    if id == HANDSHAKE_ID {
        if let Some(err) = v.get("error").and_then(Value::as_str) {
            return Some(format!("initialize failed: {err}"));
        }
        mark_idle(shared, generation, file_count); // 握手完成 → Idle + file_count + elapsed
        return None;
    }
    // 搜索应答：pending 按 id 配对（corr 配对的 wire 侧）
    let pending = {
        let mut p = shared.pending.lock().unwrap_or_else(|e| e.into_inner());
        p.map.remove(&id)
    };
    let Some(p) = pending else {
        return None; // 未知应答丢弃
    };
    // 陈旧丢弃：线程代际或台账代际已过期（spec: stale results SHALL
    // never be published over newer ones — 回执同样不越过新代际）。
    if p.generation != generation || !is_current(shared, generation) {
        return None;
    }
    let hits = if v.get("error").is_some() {
        Vec::new() // 服务端拒绝该查询 → 空表降级（查询不进 notice）
    } else {
        map_symbols(v.get("result"), &p.query)
    };
    let _ = shared.outbound.reply(
        &p.env,
        KIND_CPP_SEARCH_REPLY,
        Payload::new(SearchHits {
            query: p.query,
            hits,
        }),
    );
    None
}

/// initialize 应答到达 → Idle（file_count + elapsed 落快照, force 推）。
fn mark_idle(shared: &Shared, generation: u64, file_count: usize) {
    let mut st = write_of(&shared.state);
    if st.generation != generation {
        return; // 陈旧握手
    }
    st.status.file_count = file_count;
    st.status.elapsed_ms = st.started.map(|t| t.elapsed().as_millis() as u64);
    st.status.phase = IndexPhase::Idle;
    st.status.error = None;
    push_if_due(&mut st, &shared.outbound, true, Instant::now());
}

/// `publishDiagnostics` 按文件累积（同文件全量替换）+ 首推门计数 +
/// 节流推送；节流跳过时安排一次性尾推（进度 ≥1s 节流但内容必达——
/// design D12）。
///
/// **空推送只计门、不覆盖**（design D2 option B）：clangd 关闭时推空
/// 清客户端显示——若覆盖会抹掉已累积诊断；v1 会话内文件内容不变，
/// 空推送不代表合法的"已修复"（新注入 whole-state 清零）。
fn accumulate_diag(
    shared: &Shared,
    generation: u64,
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
    if !is_current(shared, generation) {
        return; // 陈旧推送: 不计门不累积
    }
    // 首推门计数（含空推送 — 空 = 该 TU 构建完成信号, design D2）。
    seen.lock()
        .unwrap_or_else(|e| e.into_inner())
        .insert(file.clone());
    let diags = map_diagnostics(file.clone(), params);
    if diags.is_empty() {
        return; // 空推送不覆盖（关闭清空 / 前置空推都不抹内容）
    }
    let mut st = write_of(&shared.state);
    if st.generation != generation {
        return;
    }
    st.diagnostics.insert(file, diags);
    if !push_if_due(&mut st, &shared.outbound, false, Instant::now()) && !st.flush_scheduled {
        st.flush_scheduled = true;
        flush_trailing(shared.clone(), generation);
    }
}

/// 进程退出（EOF/读错/握手失败）→ 当前代际才落 Failed；本代 pending
/// 回空表（陈旧台账不越代际）。
fn on_exit(shared: &Shared, generation: u64, reason: &str) {
    // 只摘本代 pending（共享 map 里可能已有新代际的在途请求）。
    let mine: Vec<crate::service::PendingSearch> = {
        let mut p = shared.pending.lock().unwrap_or_else(|e| e.into_inner());
        let ids: Vec<u64> = p
            .map
            .iter()
            .filter(|(_, ps)| ps.generation == generation)
            .map(|(k, _)| *k)
            .collect();
        ids.into_iter().filter_map(|k| p.map.remove(&k)).collect()
    };
    let current = is_current(shared, generation);
    for ps in mine {
        if current {
            let _ = shared.outbound.reply(
                &ps.env,
                KIND_CPP_SEARCH_REPLY,
                Payload::new(SearchHits {
                    query: ps.query,
                    hits: Vec::new(),
                }),
            );
        }
    }
    if !current {
        return; // 陈旧线程退出（我们换代杀的）— 不是失败
    }
    let mut st = write_of(&shared.state);
    if st.generation != generation || st.status.phase == IndexPhase::Empty {
        return; // 已清空 — 不是失败
    }
    st.status.phase = IndexPhase::Failed;
    st.status.error = Some(reason.to_string());
    push_if_due(&mut st, &shared.outbound, true, Instant::now());
}

/// 代际仍当前？（共享状态比对）。
fn is_current(shared: &Shared, generation: u64) -> bool {
    read_of(&shared.state).generation == generation
}

/// 后端纯函数测试（task 2.1/2.3 — 解析三路 / URI / 清点 / wire 映射）。
#[cfg(test)]
#[path = "backend_tests.rs"]
mod tests;
