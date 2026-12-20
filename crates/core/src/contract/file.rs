//! `file` 域契约（阶段 A 迁移）：文件读路五动词词汇 + 端口 trait。
//!
//! 端口形态：
//! - [`FileServicePort`]：Service 端口（`open` 返回 `PortFuture<OpenReply>`；
//!   `cancel`/`watch`/`unwatch` 为 tell 形）；
//! - [`FileEvents`]：服务 → 订阅者推送口（命名 trait，取代 `PushPort` /
//!   `VmHandle`）。

use std::any::Any;
use std::path::PathBuf;
use std::sync::Arc;

use serde::{Deserialize, Serialize};

use super::PortFuture;

/// 读句柄（每次受理的唯一身份；`cancel` 的路由键）。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct ReadHandle(pub u64);

/// 读一个文件的入参载荷（`open` 请求载荷）。
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Open {
    pub path: PathBuf,
}

/// 中止在途读（未知或已完成句柄的取消幂等无害）。
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Cancel {
    pub handle: ReadHandle,
}

/// 文件级停听（停该文件的变更通知，并取消其在途读）。
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Unwatch {
    pub path: PathBuf,
}

/// `Open` 三态回执：校验并入回执，恰好三选一。
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum OpenReply {
    /// 快读直返：内容 + 句柄（监听已随读成功挂上）。
    Ready {
        #[serde(with = "arc_str_serde")]
        content: Arc<str>,
        handle: ReadHandle,
    },
    /// 慢读受理：句柄；后续 [`Progress`] 推送 + [`ReadComplete`] 完成推送。
    Pending { handle: ReadHandle },
    /// 校验拒绝 / 读失败：点名原因（绝不伪装空内容）。
    Failed { reason: String },
}

/// 进度推送（仅 Pending 在途期间；`pct` 0-100）。
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Progress {
    pub handle: ReadHandle,
    pub pct: u8,
}

/// 变更推送（只带 path 不带内容）。
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct FileChanged {
    pub path: PathBuf,
}

/// 完成推送（慢读路径专用）。
#[derive(Clone, Debug, PartialEq)]
pub struct ReadComplete {
    pub handle: ReadHandle,
    pub path: PathBuf,
    /// `Ok` = 内容送达；`Err` = 读/校验失败点名。
    pub result: Result<Arc<str>, String>,
}

/// 订阅者收到的推送事件（进度/完成/变更共一口）。
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum FileEvent {
    Progress(Progress),
    ReadComplete(ReadComplete),
    FileChanged(FileChanged),
}

// `Arc<str>` 的 serde 适配（不依赖 serde 的 `rc` feature，保持 feature 面最小）。
mod arc_str_serde {
    use serde::{Deserialize, Deserializer, Serialize, Serializer};
    use std::sync::Arc;

    pub fn serialize<S: Serializer>(v: &Arc<str>, s: S) -> Result<S::Ok, S::Error> {
        v.as_ref().serialize(s)
    }
    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<Arc<str>, D::Error> {
        let s = String::deserialize(d)?;
        Ok(Arc::from(s))
    }
}

impl serde::Serialize for ReadComplete {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        use serde::ser::SerializeStruct;
        let mut st = serializer.serialize_struct("ReadComplete", 3)?;
        st.serialize_field("handle", &self.handle)?;
        st.serialize_field("path", &self.path)?;
        match &self.result {
            Ok(c) => st.serialize_field("result", &Ok::<&str, &str>(c.as_ref()))?,
            Err(e) => st.serialize_field("result", &Err::<&str, &str>(e.as_str()))?,
        }
        st.end()
    }
}

impl<'de> serde::Deserialize<'de> for ReadComplete {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        #[derive(serde::Deserialize)]
        struct Raw {
            handle: ReadHandle,
            path: PathBuf,
            result: Result<String, String>,
        }
        let raw = Raw::deserialize(deserializer)?;
        Ok(ReadComplete {
            handle: raw.handle,
            path: raw.path,
            result: raw.result.map(Arc::from),
        })
    }
}

/// 服务 → 订阅者的推送口（命名 trait 端口，取代 `PushPort`/`VmHandle`）。
///
/// fail-fast：实现不得等待信箱空位；满载由订阅方留痕处置，服务不背压。
pub trait FileEvents: Send + Sync + 'static {
    fn on_file_event(&self, event: FileEvent);
}

/// 文件服务端口。
pub trait FileServicePort: Send + Sync + Any + 'static {
    /// 读一个文件（三态回执；成功自动挂监听）。
    fn open(&self, path: PathBuf) -> PortFuture<OpenReply>;
    /// 中止在途读（tell，幂等）。
    fn cancel(&self, handle: ReadHandle) -> bool;
    /// 订阅握手（进度/完成/变更推送目的地；单订阅者）。
    fn watch(&self, subscriber: Arc<dyn FileEvents>) -> bool;
    /// 文件级停听（tell，幂等）。
    fn unwatch(&self, path: PathBuf) -> bool;
}


/// file 服务端口键（`Arc<dyn FileServicePort>`）。
pub const FILE_SERVICE_KEY: crate::skeleton::PortKey<dyn FileServicePort> =
    crate::skeleton::PortKey::new("file.service");

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn open_reply_serde_roundtrip() {
        let r = OpenReply::Ready {
            content: Arc::from("hi"),
            handle: ReadHandle(7),
        };
        let text = serde_json::to_string(&r).unwrap();
        let back: OpenReply = serde_json::from_str(&text).unwrap();
        assert_eq!(back, r);
    }

    #[test]
    fn file_event_serde_roundtrip() {
        let ev = FileEvent::ReadComplete(ReadComplete {
            handle: ReadHandle(1),
            path: PathBuf::from("/a"),
            result: Ok(Arc::from("c")),
        });
        let text = serde_json::to_string(&ev).unwrap();
        let back: FileEvent = serde_json::from_str(&text).unwrap();
        assert_eq!(back, ev);
        let failed = FileEvent::ReadComplete(ReadComplete {
            handle: ReadHandle(1),
            path: PathBuf::from("/a"),
            result: Err("bad".into()),
        });
        let text = serde_json::to_string(&failed).unwrap();
        assert_eq!(serde_json::from_str::<FileEvent>(&text).unwrap(), failed);
    }
}
