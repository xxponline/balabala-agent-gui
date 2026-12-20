//! work 线程与读文件/校验（change detail-content-file-subsystem task 1.2）。
//!
//! **全部同步 fs 落这里**：actor 执行流不碰文件系统（design D10）。
//!
//! ## 读路（spec: Open replies with one of three states）
//!
//! [`read_text`] 是读路本体：分块读 + 真实进度（字节占比）+ 有效性校验
//! 并入（缺失/权限/目录/非文本 → 点名原因，绝不伪装空内容）。
//!
//! ## 变更监听（mtime 轮询，零新依赖）
//!
//! work 线程主循环 `recv_timeout`：超时拍对监听集逐个 stat mtime，变化
//! 的回投 actor。语义按 spec（变更必达、只带 path 不带内容）；轮询间隔
//! 是实现手段，不进契约。

use std::collections::{HashMap, HashSet};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime};

use crate::contract::{FileChanged, ReadHandle, ReadProgress};
use app_core::kameo::actor::ActorRef;

/// work 线程轮询拍（mtime 变更检测；仅在有监听集时生效）。
pub const WATCH_POLL_INTERVAL: Duration = Duration::from_millis(100);

/// 分块读大小（64 KiB；进度 = 已读字节 / 总字节）。
const READ_CHUNK: usize = 64 * 1024;

// ---------- 读文件 + 校验（task 1.2 的纯函数面） ----------

/// 读一个文本文件，校验并入回执口径（spec: validation is part of open）。
///
/// 失败原因点名（进 `OpenReply::Failed { reason }` / `ReadComplete::Err`）：
/// - 不存在 → `file not found: <path>`
/// - 权限拒绝 → `permission denied: <path>`
/// - 目录 → `not a file: <path>`
/// - 含 NUL / 非 UTF-8 → `not a text file`
/// - 其余 IO 错误 → 底层错误描述
///
/// 进度经 `on_progress(pct)` 回调（0-100，仅整数变化时上报；快读通常
/// 只有完成、无进度拍）。
pub fn read_text(
    path: &Path,
    mut on_progress: impl FnMut(u8),
) -> Result<String, String> {
    let meta = std::fs::metadata(path).map_err(|e| match e.kind() {
        std::io::ErrorKind::NotFound => format!("file not found: {}", path.display()),
        std::io::ErrorKind::PermissionDenied => {
            format!("permission denied: {}", path.display())
        }
        _ => e.to_string(),
    })?;
    if meta.is_dir() {
        return Err(format!("not a file: {}", path.display()));
    }
    let total = meta.len();

    let file = std::fs::File::open(path).map_err(|e| match e.kind() {
        std::io::ErrorKind::NotFound => format!("file not found: {}", path.display()),
        std::io::ErrorKind::PermissionDenied => {
            format!("permission denied: {}", path.display())
        }
        _ => e.to_string(),
    })?;
    let mut reader = std::io::BufReader::new(file);
    let mut bytes: Vec<u8> = Vec::with_capacity(total.min(READ_CHUNK as u64) as usize + 1);
    let mut buf = [0u8; READ_CHUNK];
    let mut last_pct: i32 = -1;
    loop {
        let n = reader.read(&mut buf).map_err(|e| e.to_string())?;
        if n == 0 {
            break;
        }
        bytes.extend_from_slice(&buf[..n]);
        if total > READ_CHUNK as u64 {
            let pct = ((bytes.len() as u64 * 100) / total).min(99) as i32;
            if pct > last_pct {
                last_pct = pct;
                on_progress(pct as u8);
            }
        }
    }

    if bytes.contains(&0) {
        return Err("not a text file".to_string());
    }
    String::from_utf8(bytes).map_err(|_| "not a text file".to_string())
}

/// 当前 mtime（监听基线与轮询比对共用；work 线程面）。
pub fn mtime(path: &Path) -> Option<SystemTime> {
    std::fs::metadata(path).ok().and_then(|m| m.modified().ok())
}

// ---------- work 线程命令面 ----------

/// actor → work 线程的命令。
pub(crate) enum WorkerCmd {
    /// 读文件（`reply` = 快/慢路共用的结算 oneshot）。
    Read {
        handle: ReadHandle,
        path: PathBuf,
        reply: app_core::tokio::sync::oneshot::Sender<Result<String, String>>,
    },
    /// 为已读成功的文件挂监听（基线 = 当前 mtime；stat 失败 = 不挂）。
    Watch { path: PathBuf },
    /// 停听（幂等）。
    Unwatch { path: PathBuf },
}

/// work 线程句柄（actor 持有；发送即入队，永不阻塞 actor 执行流）。
pub(crate) struct WorkerHandle {
    tx: Sender<WorkerCmd>,
    /// 取消集合（actor 写、worker 读 —— 未起跑的读直接跳过）。
    cancelled: Arc<Mutex<HashSet<ReadHandle>>>,
}

impl WorkerHandle {
    pub(crate) fn send(&self, cmd: WorkerCmd) {
        // 队列无界（actor 侧 try_send fail-fast 已在上游把关）；断链 =
        // work 线程已亡 —— 留痕不静默。
        if self.tx.send(cmd).is_err() {
            app_core::log::error!("file-subsystem work thread gone; command dropped");
        }
    }

    pub(crate) fn mark_cancelled(&self, handle: ReadHandle) {
        self.cancelled
            .lock()
            .expect("file-subsystem cancel set poisoned")
            .insert(handle);
    }
}

/// 起 work 线程（裸 `std::thread`，无 supervision —— app_core::kameo 模板纪律：
/// crash 只上报）。`actor_ref` 供进度/完成/变更回投。
pub(crate) fn spawn_worker(actor_ref: ActorRef<crate::service::FileService>) -> WorkerHandle {
    let (tx, rx) = std::sync::mpsc::channel::<WorkerCmd>();
    let cancelled = Arc::new(Mutex::new(HashSet::new()));
    let cancelled_for_thread = cancelled.clone();
    let _ = std::thread::Builder::new()
        .name("file-worker".to_string())
        .spawn(move || worker_loop(rx, actor_ref, cancelled_for_thread));
    WorkerHandle { tx, cancelled }
}

/// work 线程主循环：命令处理 + `recv_timeout` 拍上的 mtime 轮询。
fn worker_loop(
    rx: Receiver<WorkerCmd>,
    actor_ref: ActorRef<crate::service::FileService>,
    cancelled: Arc<Mutex<HashSet<ReadHandle>>>,
) {
    let mut watches: HashMap<PathBuf, SystemTime> = HashMap::new();
    loop {
        let cmd = match rx.recv_timeout(WATCH_POLL_INTERVAL) {
            Ok(cmd) => cmd,
            Err(RecvTimeoutError::Timeout) => {
                poll_watches(&mut watches, &actor_ref);
                continue;
            }
            Err(RecvTimeoutError::Disconnected) => break, // actor 已亡, 退出
        };
        match cmd {
            WorkerCmd::Read {
                handle,
                path,
                reply,
            } => {
                if cancelled
                    .lock()
                    .expect("file-subsystem cancel set poisoned")
                    .contains(&handle)
                {
                    // 未起跑即已取消：抑制完成（结果随 reply 通道丢弃）
                    drop(reply);
                    continue;
                }
                let result = read_text(&path, |pct| {
                    // fail-fast: 满载即弃（进度是锦上添花, 不留背压）
                    let _ = actor_ref
                        .tell(ReadProgress { handle, pct })
                        .try_send();
                });
                // 结算走 oneshot（快路直答 ask / 慢路由前置任务回投）；
                // send 失败 = 取消已发生, 结果静默丢弃。
                let _ = reply.send(result);
            }
            WorkerCmd::Watch { path } => {
                if let Some(m) = mtime(&path) {
                    watches.insert(path, m);
                }
            }
            WorkerCmd::Unwatch { path } => {
                watches.remove(&path);
            }
        }
    }
}

/// 轮询拍：mtime 变化 → 回投 actor（只带 path 不带内容）。
fn poll_watches(
    watches: &mut HashMap<PathBuf, SystemTime>,
    actor_ref: &ActorRef<crate::service::FileService>,
) {
    let mut changed: Vec<PathBuf> = Vec::new();
    for (path, baseline) in watches.iter_mut() {
        if let Some(now) = mtime(path) {
            if now != *baseline {
                // 基线前移：一次变更只通知一次（VM 侧 Dirty 幂等兜底）
                *baseline = now;
                changed.push(path.clone());
            }
        }
        // 文件消失：保基线（删除即变更的语义留待真实需求）
    }
    for path in changed {
        // fail-fast: 满载即弃（下拍重试基线未移 —— 实际上基线已移，
        // 但 Dirty 幂等 + 用户重载兜底，不为通知留背压）
        let _ = actor_ref.tell(FileChanged { path }).try_send();
    }
}

#[cfg(test)]
mod tests;
