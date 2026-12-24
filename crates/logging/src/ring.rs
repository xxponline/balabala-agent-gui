//! 有界 ring buffer：日志查看器的 live 数据源（design D7）。
//!
//! 只存最近 N 条（容量实现期可调，spec 只约束"有界"）；全量会话历史
//! 在 JSONL 文件。订阅为 `std::sync::mpsc`：push 时广播当前版本号，
//! 接收端死亡的订阅在下次 push 时被清理。

use crate::entry::LogEntry;
use std::collections::VecDeque;
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};

/// 默认容量（tasks 1.4: 5000 起步）。
pub const DEFAULT_RING_CAPACITY: usize = 5000;

pub struct Ring {
    entries: Mutex<VecDeque<LogEntry>>,
    cap: usize,
    /// 单调递增版本：每 push 加一（订阅唤醒/增量拉取用）。
    version: AtomicU64,
    subs: Mutex<Vec<Sender<u64>>>,
}

impl Ring {
    pub(crate) fn new(cap: usize) -> Self {
        Ring {
            entries: Mutex::new(VecDeque::with_capacity(cap.min(64))),
            cap: cap.max(1),
            version: AtomicU64::new(0),
            subs: Mutex::new(Vec::new()),
        }
    }

    /// 追加一条（容量封顶丢最旧）并广播版本。crate 内由漏斗调用。
    pub(crate) fn push(&self, entry: LogEntry) {
        {
            let mut entries = self.entries.lock().expect("ring poisoned");
            if entries.len() >= self.cap {
                entries.pop_front();
            }
            entries.push_back(entry);
        }
        let v = self.version.fetch_add(1, Ordering::SeqCst) + 1;
        let mut subs = self.subs.lock().expect("ring subs poisoned");
        subs.retain(|tx| tx.send(v).is_ok());
    }

    /// 当前版本号。
    pub fn version(&self) -> u64 {
        self.version.load(Ordering::SeqCst)
    }

    /// 全量快照（查看器打开时初始 drain）。
    pub fn snapshot(&self) -> Vec<LogEntry> {
        self.entries
            .lock()
            .expect("ring poisoned")
            .iter()
            .cloned()
            .collect()
    }

    /// 增量：自 `since` 版本之后的新条目（含淘汰导致的全量回退）。
    /// 返回 `(条目, 观察到的新版本)`；下次从新版本继续拉。
    pub fn since(&self, since: u64) -> (Vec<LogEntry>, u64) {
        let entries = self.entries.lock().expect("ring poisoned");
        let now = self.version.load(Ordering::SeqCst);
        let behind = now.saturating_sub(since);
        if behind == 0 {
            return (Vec::new(), now);
        }
        if behind as usize >= entries.len() {
            // 中途发生淘汰 (或条目已被顶掉): 全量回退, 不丢不重
            return (entries.iter().cloned().collect(), now);
        }
        let skip = entries.len() - behind as usize;
        (entries.iter().skip(skip).cloned().collect(), now)
    }

    /// 订阅版本广播（push 时收到当前版本号）。
    pub fn subscribe(&self) -> Receiver<u64> {
        let (tx, rx) = mpsc::channel();
        self.subs.lock().expect("ring subs poisoned").push(tx);
        rx
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(msg: &str) -> LogEntry {
        LogEntry {
            ts: "2026-11-28T14:00:00.000+08:00".into(),
            level: "INFO".into(),
            tag: "logging".into(),
            target: "logging".into(),
            src: "host".into(),
            msg: msg.into(),
            file: None,
            line: None,
        }
    }

    #[test]
    fn capacity_bound_drops_oldest() {
        let ring = Ring::new(3);
        for i in 0..5 {
            ring.push(entry(&format!("m{i}")));
        }
        let snap = ring.snapshot();
        assert_eq!(snap.len(), 3);
        assert_eq!(snap[0].msg, "m2"); // 最旧的 m0/m1 被顶掉
        assert_eq!(snap[2].msg, "m4");
    }

    #[test]
    fn subscriber_notified_on_push() {
        let ring = Ring::new(8);
        let rx = ring.subscribe();
        ring.push(entry("a"));
        let v = rx.recv().expect("订阅者应收到推送通知");
        assert_eq!(v, ring.version());
    }

    #[test]
    fn since_returns_only_new_entries() {
        let ring = Ring::new(8);
        ring.push(entry("a"));
        let v0 = ring.version();
        let (batch, v1) = ring.since(v0);
        assert!(batch.is_empty());
        ring.push(entry("b"));
        let (batch2, v2) = ring.since(v1);
        assert_eq!(batch2.len(), 1);
        assert_eq!(batch2[0].msg, "b");
        assert_eq!(v2, ring.version());
    }

    #[test]
    fn since_falls_back_to_full_when_evicted() {
        let ring = Ring::new(2);
        ring.push(entry("a"));
        let v0 = ring.version();
        ring.push(entry("b"));
        ring.push(entry("c")); // 淘汰 a —— 自 v0 的增量已不可信
        let (batch, _) = ring.since(v0);
        assert_eq!(batch.len(), 2, "淘汰后回退全量");
        assert_eq!(batch[0].msg, "b");
    }
}
