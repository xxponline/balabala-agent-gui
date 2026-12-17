//! 存储抽象（change add-missive-subsystem design D4）：同步 `MissiveStore`
//! trait + 领域记录类型 + 状态转移判定。
//!
//! trait 是**同步**的 —— SQLite 是同步的，而服务 handler 从不直接碰它
//! （design D5：一律 `spawn_blocking` 后回投）。未来的异步后端可以在自己
//! 的实现里适配，调用方不需要改。
//!
//! 文件位置约定：`<workspace>/.balabala.missive.db`（对齐 service-config
//! 的 `<workspace>/.balabala.<service>.json`；点前缀让资产树默认隐藏它）。

use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use crate::contract::{Actor, MissiveType, Status};

/// SQLite 实现（本 crate 唯一后端）。
pub mod sqlite;

/// 工作区内的存储文件路径约定。
pub fn store_path(workspace: &Path) -> PathBuf {
    workspace.join(".balabala.missive.db")
}

/// 存储失败（I/O / SQL）。文案已经足够给人看，调用方统一映射为
/// [`crate::contract::OpError::Store`]。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StoreError(pub String);

impl std::fmt::Display for StoreError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for StoreError {}

impl From<rusqlite::Error> for StoreError {
    fn from(value: rusqlite::Error) -> Self {
        StoreError(value.to_string())
    }
}

/// 新建书信的输入（id / 时间戳 / 状态由存储层赋值）。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NewMissive {
    pub title: String,
    pub content: String,
    /// 体裁（创建时定死，不可改；见 [`MissiveType`]）。
    pub missive_type: MissiveType,
    pub from: Actor,
    pub to: Actor,
    /// 来源会话标识（仅记录，不参与校验/路由）。
    pub from_session: Option<String>,
    /// 目标会话标识（仅记录）。
    pub to_session: Option<String>,
    pub solution: Option<String>,
    pub project: Option<String>,
    pub prev: Option<i64>,
}

/// 内容字段补丁（None = 保持不变；状态不在此列）。
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct MissivePatch {
    pub title: Option<String>,
    pub content: Option<String>,
    pub from: Option<Actor>,
    pub to: Option<Actor>,
    pub solution: Option<String>,
    pub project: Option<String>,
}

impl MissivePatch {
    /// 是否没有任何字段要改（服务据此跳过写）。
    pub fn is_empty(&self) -> bool {
        self.title.is_none()
            && self.content.is_none()
            && self.from.is_none()
            && self.to.is_none()
            && self.solution.is_none()
            && self.project.is_none()
    }
}

/// 完整书信记录（存储层真值；服务据此产出 [`crate::contract::MissiveInfo`]）。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Missive {
    pub id: i64,
    pub title: String,
    pub content: String,
    /// 体裁（`type` 列；老行读作 [`MissiveType::Default`]）。
    pub missive_type: MissiveType,
    pub from: Actor,
    pub to: Actor,
    /// 来源会话标识（仅记录）。
    pub from_session: Option<String>,
    /// 目标会话标识（仅记录）。
    pub to_session: Option<String>,
    pub status: Status,
    pub solution: Option<String>,
    pub project: Option<String>,
    pub prev: Option<i64>,
    pub created_at: i64,
    pub updated_at: i64,
}

/// 书信存储接口：不同后端实现同一组语义，服务行为不变。
pub trait MissiveStore: Send {
    /// 插入一条新书信（状态 = `new`），返回完整记录。
    fn create(&mut self, missive: NewMissive) -> Result<Missive, StoreError>;

    /// 按 id 读（不存在 = `None`）。
    fn get(&mut self, id: i64) -> Result<Option<Missive>, StoreError>;

    /// 全部可见书信（`new` / `processing`，按 id 升序）。
    fn list_active(&mut self) -> Result<Vec<Missive>, StoreError>;

    /// 全部已完成书信（`PhaseDone` / `Done`，按 id 升序）—— 历史面。
    fn list_finished(&mut self) -> Result<Vec<Missive>, StoreError>;

    /// 应用内容补丁并返回更新后的记录（不存在 = `None`）。
    fn update(&mut self, id: i64, patch: MissivePatch) -> Result<Option<Missive>, StoreError>;

    /// 直接设置状态（调用方已做前向校验）。
    fn set_status(&mut self, id: i64, to: Status) -> Result<(), StoreError>;

    /// 某书信的后继 id（线性链，至多一个）。
    fn successor_of(&mut self, id: i64) -> Result<Option<i64>, StoreError>;

    /// 删除以 `tail` 为尾的整条链（tail + 全部前驱），返回删除行数。
    fn delete_chain(&mut self, tail: i64) -> Result<usize, StoreError>;
}

/// 当前时间（epoch 毫秒）—— 存储层时间戳来源。
pub fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 2.2: 前向转移全部接受、后退与跳步全部拒绝。
    #[test]
    fn transitions_only_move_forward() {
        use Status::*;
        // 前向（spec 允许的三种 + 收口）
        assert!(New.can_move_to(Processing), "claim");
        assert!(
            New.can_move_to(PhaseDone),
            "human complete skips processing"
        );
        assert!(Processing.can_move_to(PhaseDone), "complete");
        assert!(PhaseDone.can_move_to(Done), "finalize");
        // 后退
        assert!(!Processing.can_move_to(New));
        assert!(!PhaseDone.can_move_to(Processing));
        assert!(!PhaseDone.can_move_to(New));
        assert!(!Done.can_move_to(PhaseDone));
        assert!(!Done.can_move_to(Processing));
        assert!(!Done.can_move_to(New));
        // 跳步
        assert!(!New.can_move_to(Done), "finalize only from PhaseDone");
        assert!(
            !Processing.can_move_to(Done),
            "finalize only from PhaseDone"
        );
        // 原地
        assert!(!New.can_move_to(New));
        assert!(!Done.can_move_to(Done));
    }

    /// 2.2: 可见性只含 new/processing。
    #[test]
    fn only_active_statuses_are_visible() {
        assert!(Status::New.is_active());
        assert!(Status::Processing.is_active());
        assert!(!Status::PhaseDone.is_active());
        assert!(!Status::Done.is_active());
    }

    /// 2.2: 空补丁判定。
    #[test]
    fn empty_patch_detection() {
        assert!(MissivePatch::default().is_empty());
        let patch = MissivePatch {
            title: Some("x".into()),
            ..Default::default()
        };
        assert!(!patch.is_empty());
    }
}
