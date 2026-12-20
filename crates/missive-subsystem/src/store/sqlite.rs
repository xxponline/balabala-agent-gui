//! SQLite 实现（`rusqlite`，bundled SQLite —— design D4）。
//!
//! schema 版本走 `PRAGMA user_version`：打开时低于当前版本就跑迁移；迁移
//! 只增不改，后续版本续写分支。所有列都是原样文本/整数存储 —— `from.id` /
//! `to.id` 从不解析（opaque），`prev` 只存前驱 id。

use std::path::Path;
use std::time::Duration;

use rusqlite::{Connection, OptionalExtension, params};

use super::{Missive, MissivePatch, MissiveStore, NewMissive, StoreError, now_ms};
use crate::contract::{Actor, ActorType, MissiveType, Status};

/// 当前 schema 版本（`PRAGMA user_version`）。
const SCHEMA_VERSION: i64 = 2;

/// v1 表结构：书信全字段 + `prev` 索引（后继查询 / 级联删除的行走面）。
const SCHEMA_V1: &str = r#"
CREATE TABLE IF NOT EXISTS missives (
    id          INTEGER PRIMARY KEY AUTOINCREMENT,
    title       TEXT    NOT NULL,
    content     TEXT    NOT NULL,
    from_kind   TEXT    NOT NULL,
    from_id     TEXT    NOT NULL,
    to_kind     TEXT    NOT NULL,
    to_id       TEXT    NOT NULL,
    status      TEXT    NOT NULL,
    solution    TEXT,
    project     TEXT,
    prev        INTEGER,
    created_at  INTEGER NOT NULL,
    updated_at  INTEGER NOT NULL
);
CREATE INDEX IF NOT EXISTS idx_missives_prev ON missives(prev);
"#;

/// v2 迁移：体裁 + 会话对（change add-structured-ask-questions 1.1）。
/// `type` 带非空默认 `default` → 老行零迁移落兜底体裁；会话对可空 = 未记录。
const SCHEMA_V2: &str = r#"
ALTER TABLE missives ADD COLUMN type TEXT NOT NULL DEFAULT 'default';
ALTER TABLE missives ADD COLUMN from_session TEXT;
ALTER TABLE missives ADD COLUMN to_session TEXT;
"#;

/// SQLite 后端的存储句柄（同步；由服务在阻塞池内驱动）。
pub struct SqliteStore {
    conn: Connection,
}

impl SqliteStore {
    /// 打开（必要时创建）数据库并跑迁移。
    ///
    /// 功能：建立连接、设置 busy timeout、按 `PRAGMA user_version` 升级。
    /// 输入：`path` — 数据库文件路径。
    /// 输出：可用的 store；失败为 [`StoreError`]。
    pub fn open(path: &Path) -> Result<Self, StoreError> {
        let conn = Connection::open(path).map_err(StoreError::from)?;
        // 单 worker + 阻塞池可能短暂并发：给写锁留等待窗口。
        conn.busy_timeout(Duration::from_secs(5))
            .map_err(StoreError::from)?;
        let mut store = Self { conn };
        store.migrate()?;
        Ok(store)
    }

    /// 内存库（测试用；语义与文件库一致）。
    pub fn open_in_memory() -> Result<Self, StoreError> {
        let conn = Connection::open_in_memory().map_err(StoreError::from)?;
        let mut store = Self { conn };
        store.migrate()?;
        Ok(store)
    }

    fn migrate(&mut self) -> Result<(), StoreError> {
        // 逐版推进：每步只跑当前版本的迁移并 +1 —— 新库从 0 走 v1 建表 →
        // v2 补列，老库从 1 只走 v2；重复打开在版本到顶处直接返回（幂等）。
        loop {
            let version: i64 = self
                .conn
                .pragma_query_value(None, "user_version", |row| row.get(0))
                .map_err(StoreError::from)?;
            if version >= SCHEMA_VERSION {
                return Ok(());
            }
            match version {
                0 => self
                    .conn
                    .execute_batch(SCHEMA_V1)
                    .map_err(StoreError::from)?,
                1 => self
                    .conn
                    .execute_batch(SCHEMA_V2)
                    .map_err(StoreError::from)?,
                other => {
                    return Err(StoreError(format!(
                        "missive schema version {other} exceeds supported {SCHEMA_VERSION}"
                    )));
                }
            }
            self.conn
                .pragma_update(None, "user_version", version + 1)
                .map_err(StoreError::from)?;
        }
    }

    fn read_missive(row: &rusqlite::Row<'_>) -> rusqlite::Result<Missive> {
        let from_kind: String = row.get(3)?;
        let from_id: String = row.get(4)?;
        let to_kind: String = row.get(5)?;
        let to_id: String = row.get(6)?;
        let status: String = row.get(7)?;
        let missive_type: String = row.get(13)?;
        Ok(Missive {
            id: row.get(0)?,
            title: row.get(1)?,
            content: row.get(2)?,
            missive_type: type_from_db(&missive_type)?,
            from: Actor {
                kind: actor_kind_from_db(&from_kind)?,
                id: from_id,
            },
            to: Actor {
                kind: actor_kind_from_db(&to_kind)?,
                id: to_id,
            },
            from_session: row.get(14)?,
            to_session: row.get(15)?,
            // 未知状态文本属于库损坏：交给错误而不是静默降级。
            status: status_from_db(&status)?,
            solution: row.get(8)?,
            project: row.get(9)?,
            prev: row.get(10)?,
            created_at: row.get(11)?,
            updated_at: row.get(12)?,
        })
    }

    /// 按状态条件列书信（id 升序）—— 活跃面/历史面共用。
    fn list_where(&mut self, condition: &str) -> Result<Vec<Missive>, StoreError> {
        let sql = format!("SELECT {SELECT_COLUMNS} FROM missives WHERE {condition} ORDER BY id");
        let mut stmt = self.conn.prepare(&sql).map_err(StoreError::from)?;
        let rows = stmt
            .query_map([], Self::read_missive)
            .map_err(StoreError::from)?;
        let mut out = Vec::new();
        for row in rows {
            out.push(row.map_err(StoreError::from)?);
        }
        Ok(out)
    }

    fn get_inner(&mut self, id: i64) -> Result<Option<Missive>, StoreError> {
        self.conn
            .query_row(SELECT_ALL_BY_ID, params![id], Self::read_missive)
            .optional()
            .map_err(StoreError::from)
    }
}

const SELECT_COLUMNS: &str = "id, title, content, from_kind, from_id, to_kind, to_id, \
     status, solution, project, prev, created_at, updated_at, type, from_session, to_session";

const SELECT_ALL_BY_ID: &str = "SELECT id, title, content, from_kind, from_id, to_kind, \
     to_id, status, solution, project, prev, created_at, updated_at, type, from_session, \
     to_session FROM missives WHERE id = ?1";

impl MissiveStore for SqliteStore {
    fn create(&mut self, missive: NewMissive) -> Result<Missive, StoreError> {
        let now = now_ms();
        self.conn
            .execute(
                "INSERT INTO missives
                 (title, content, from_kind, from_id, to_kind, to_id, status,
                  solution, project, prev, type, from_session, to_session,
                  created_at, updated_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?14)",
                params![
                    missive.title,
                    missive.content,
                    actor_kind_to_db(missive.from.kind),
                    missive.from.id,
                    actor_kind_to_db(missive.to.kind),
                    missive.to.id,
                    status_to_db(Status::New),
                    missive.solution,
                    missive.project,
                    missive.prev,
                    type_to_db(missive.missive_type),
                    missive.from_session,
                    missive.to_session,
                    now,
                ],
            )
            .map_err(StoreError::from)?;
        let id = self.conn.last_insert_rowid();
        self.get_inner(id)?
            .ok_or_else(|| StoreError(format!("created missive {id} vanished")))
    }

    fn get(&mut self, id: i64) -> Result<Option<Missive>, StoreError> {
        self.get_inner(id)
    }

    fn list_active(&mut self) -> Result<Vec<Missive>, StoreError> {
        self.list_where("status IN ('new', 'processing')")
    }

    fn list_finished(&mut self) -> Result<Vec<Missive>, StoreError> {
        self.list_where("status IN ('PhaseDone', 'Done')")
    }

    fn update(&mut self, id: i64, patch: MissivePatch) -> Result<Option<Missive>, StoreError> {
        let Some(mut current) = self.get_inner(id)? else {
            return Ok(None);
        };
        if patch.is_empty() {
            return Ok(Some(current));
        }
        if let Some(title) = patch.title {
            current.title = title;
        }
        if let Some(content) = patch.content {
            current.content = content;
        }
        if let Some(from) = patch.from {
            current.from = from;
        }
        if let Some(to) = patch.to {
            current.to = to;
        }
        if let Some(solution) = patch.solution {
            current.solution = Some(solution);
        }
        if let Some(project) = patch.project {
            current.project = Some(project);
        }
        current.updated_at = now_ms();
        self.conn
            .execute(
                "UPDATE missives SET title = ?2, content = ?3, from_kind = ?4, from_id = ?5, \
                 to_kind = ?6, to_id = ?7, solution = ?8, project = ?9, updated_at = ?10 \
                 WHERE id = ?1",
                params![
                    id,
                    current.title,
                    current.content,
                    actor_kind_to_db(current.from.kind),
                    current.from.id,
                    actor_kind_to_db(current.to.kind),
                    current.to.id,
                    current.solution,
                    current.project,
                    current.updated_at,
                ],
            )
            .map_err(StoreError::from)?;
        self.get_inner(id)
    }

    fn set_status(&mut self, id: i64, to: Status) -> Result<(), StoreError> {
        self.conn
            .execute(
                "UPDATE missives SET status = ?2, updated_at = ?3 WHERE id = ?1",
                params![id, status_to_db(to), now_ms()],
            )
            .map_err(StoreError::from)?;
        Ok(())
    }

    fn successor_of(&mut self, id: i64) -> Result<Option<i64>, StoreError> {
        self.conn
            .query_row(
                "SELECT id FROM missives WHERE prev = ?1 ORDER BY id LIMIT 1",
                params![id],
                |row| row.get(0),
            )
            .optional()
            .map_err(StoreError::from)
    }

    fn delete_chain(&mut self, tail: i64) -> Result<usize, StoreError> {
        // 递归 CTE 沿 prev 向上收整条链，一次事务删除（design D4/D5：
        // 在途链短，单次删除足够；即使很长也不阻塞 handler —— 它在阻塞池）。
        let tx = self.conn.transaction().map_err(StoreError::from)?;
        let removed = tx
            .execute(
                "WITH RECURSIVE chain(id) AS (
                     SELECT id FROM missives WHERE id = ?1
                     UNION
                     SELECT t.prev FROM missives t JOIN chain c ON t.id = c.id
                     WHERE t.prev IS NOT NULL
                 )
                 DELETE FROM missives WHERE id IN (SELECT id FROM chain)",
                params![tail],
            )
            .map_err(StoreError::from)?;
        tx.commit().map_err(StoreError::from)?;
        Ok(removed)
    }
}

fn status_to_db(status: Status) -> &'static str {
    match status {
        Status::New => "new",
        Status::Processing => "processing",
        Status::PhaseDone => "PhaseDone",
        Status::Done => "Done",
    }
}

fn status_from_db(text: &str) -> rusqlite::Result<Status> {
    match text {
        "new" => Ok(Status::New),
        "processing" => Ok(Status::Processing),
        "PhaseDone" => Ok(Status::PhaseDone),
        "Done" => Ok(Status::Done),
        other => Err(rusqlite::Error::InvalidParameterName(format!(
            "unknown missive status: {other}"
        ))),
    }
}

fn actor_kind_to_db(kind: ActorType) -> &'static str {
    match kind {
        ActorType::Agent => "agent",
        ActorType::User => "user",
    }
}

fn actor_kind_from_db(text: &str) -> rusqlite::Result<ActorType> {
    match text {
        "agent" => Ok(ActorType::Agent),
        "user" => Ok(ActorType::User),
        other => Err(rusqlite::Error::InvalidParameterName(format!(
            "unknown actor type: {other}"
        ))),
    }
}

fn type_to_db(missive_type: MissiveType) -> &'static str {
    match missive_type {
        MissiveType::Common => "common",
        MissiveType::AskQuestions => "ask_questions",
        MissiveType::AckQuestions => "ack_questions",
        MissiveType::HandoffToImplement => "handoff_to_implement",
    }
}

fn type_from_db(text: &str) -> rusqlite::Result<MissiveType> {
    match text {
        "common" | "default" => Ok(MissiveType::Common),
        "ask_questions" => Ok(MissiveType::AskQuestions),
        "ack_questions" => Ok(MissiveType::AckQuestions),
        "handoff_to_implement" => Ok(MissiveType::HandoffToImplement),
        other => {
            // change add-common-missive D1 / spec: Unrecognized legacy type
            // strings are treated as common —— 未识别的旧值读作 common，
            // 留一条 warn 便于排查，不报错。
            app_core::log::warn!("unrecognized stored missive type {other:?}; reading as common");
            Ok(MissiveType::Common)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::MissivePatch;
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicU32, Ordering};

    fn temp_db(tag: &str) -> PathBuf {
        static SEQ: AtomicU32 = AtomicU32::new(0);
        let n = SEQ.fetch_add(1, Ordering::Relaxed);
        std::env::temp_dir().join(format!("missives-{tag}-{}-{n}.db", std::process::id()))
    }

    fn actor(kind: ActorType, id: &str) -> Actor {
        Actor {
            kind,
            id: id.to_string(),
        }
    }

    fn new_missive(title: &str, prev: Option<i64>) -> NewMissive {
        NewMissive {
            title: title.to_string(),
            content: format!("content of {title}"),
            missive_type: MissiveType::Common,
            from: actor(ActorType::Agent, "agent-7"),
            to: actor(ActorType::User, "opaque / id"),
            from_session: Some("project:///tmp/p\x1fsession".into()),
            to_session: None,
            solution: Some("solution:///tmp/s".into()),
            project: Some("project:///tmp/p".into()),
            prev,
        }
    }

    /// 2.3: 全字段 round-trip + 默认 new 状态 + 时间戳。
    #[test]
    fn round_trips_all_fields() {
        let mut store = SqliteStore::open_in_memory().expect("open");
        let created = store.create(new_missive("first", None)).expect("create");
        assert_eq!(created.status, Status::New);
        assert_eq!(created.from.id, "agent-7");
        assert_eq!(created.to.id, "opaque / id", "opaque id stored verbatim");
        assert_eq!(created.solution.as_deref(), Some("solution:///tmp/s"));
        assert_eq!(created.prev, None);
        assert!(created.created_at > 0);
        assert_eq!(created.created_at, created.updated_at);

        let read = store.get(created.id).expect("get").expect("present");
        assert_eq!(read, created, "all fields survive the round trip");
    }

    /// 2.3: 重开同一文件 → 数据仍在（持久化真值）。
    #[test]
    fn data_survives_reopen() {
        let path = temp_db("reopen");
        let id = {
            let mut store = SqliteStore::open(&path).expect("open");
            store
                .create(new_missive("persisted", None))
                .expect("create")
                .id
        };
        let mut reopened = SqliteStore::open(&path).expect("reopen");
        let missive = reopened.get(id).expect("get").expect("present");
        assert_eq!(missive.title, "persisted");
        let _ = std::fs::remove_file(&path);
    }

    /// change add-handoff-to-implement 1.3（spec: A handoff record
    /// round-trips its type and raw content）：`handoff_to_implement` 落库/
    /// 读回**零 schema 改动**（`type` 列是文本扩词），平铺 md 正文原样
    /// 存取；重开文件库仍在（持久化真值）。
    #[test]
    fn handoff_record_round_trips_without_schema_change() {
        // 内存库：新建即 v2 schema（SCHEMA_VERSION 未动 —— 断言版本号）
        let mut store = SqliteStore::open_in_memory().expect("open");
        assert_eq!(SCHEMA_VERSION, 2, "零 schema 改动（只有文本扩词）");
        let md = "# 交接\n\n- [ ] 第一步\n正文原样 [1] 非题头";
        let mut req = new_missive("handoff", None);
        req.missive_type = MissiveType::HandoffToImplement;
        req.content = md.to_string();
        req.project = Some("project:///tmp/p".into());
        req.from_session = Some("/tmp/p\u{1f}p/pi-1".into());
        let created = store.create(req).expect("create");
        assert_eq!(created.missive_type, MissiveType::HandoffToImplement);
        assert_eq!(created.content, md, "平铺 md 正文原样存取");
        let read = store.get(created.id).expect("get").expect("present");
        assert_eq!(read, created, "type + raw content survive round trip");

        // 文件库重开（持久化 + 列表读回）。
        let path = temp_db("handoff");
        let id = {
            let mut file_store = SqliteStore::open(&path).expect("open file");
            let mut req = new_missive("persisted handoff", None);
            req.missive_type = MissiveType::HandoffToImplement;
            req.content = md.to_string();
            file_store.create(req).expect("create").id
        };
        let mut reopened = SqliteStore::open(&path).expect("reopen");
        let row = reopened.get(id).expect("get").expect("present");
        assert_eq!(row.missive_type, MissiveType::HandoffToImplement);
        assert_eq!(row.content, md);
        assert_eq!(row.status, Status::New);
        let _ = std::fs::remove_file(&path);
    }

    /// change add-common-missive 1.3（spec: Missive type vocabulary and
    /// legacy fallback）：库里旧值 `default` 与未识别串都读作 `common`；
    /// 新写入落 `common`。
    #[test]
    fn legacy_and_unknown_types_read_as_common() {
        let path = temp_db("legacy-type");
        {
            let mut store = SqliteStore::open(&path).expect("open");
            let created = store.create(new_missive("fresh", None)).expect("create");
            assert_eq!(created.missive_type, MissiveType::Common);
        }
        {
            let conn = Connection::open(&path).expect("raw open");
            let stored: String = conn
                .query_row(
                    "SELECT type FROM missives WHERE title = 'fresh'",
                    [],
                    |r| r.get(0),
                )
                .expect("select type");
            assert_eq!(stored, "common", "new writes emit common");
            conn.execute(
                "INSERT INTO missives (title, content, type, from_kind, from_id, to_kind, to_id, \
                 status, created_at, updated_at) \
                 VALUES ('legacy-default', 'b', 'default', 'agent', 'a', 'user', 'u', 'new', 1, 1)",
                [],
            )
            .expect("seed default");
            conn.execute(
                "INSERT INTO missives (title, content, type, from_kind, from_id, to_kind, to_id, \
                 status, created_at, updated_at) \
                 VALUES ('legacy-weird', 'b', 'something_old', 'agent', 'a', 'user', 'u', 'new', 1, 1)",
                [],
            )
            .expect("seed unknown");
        }
        let mut store = SqliteStore::open(&path).expect("reopen");
        let rows = store.list_active().expect("list");
        let legacy = rows
            .iter()
            .find(|m| m.title == "legacy-default")
            .expect("legacy row");
        assert_eq!(legacy.missive_type, MissiveType::Common);
        assert_eq!(legacy.content, "b", "raw text intact");
        let weird = rows
            .iter()
            .find(|m| m.title == "legacy-weird")
            .expect("unknown row");
        assert_eq!(weird.missive_type, MissiveType::Common);
        let _ = std::fs::remove_file(&path);
    }

    /// 2.3: `delete_chain` 一次事务删除尾 + 全部前驱。
    #[test]
    fn delete_chain_removes_tail_and_predecessors() {
        let mut store = SqliteStore::open_in_memory().expect("open");
        let a = store.create(new_missive("a", None)).expect("a").id;
        let b = store.create(new_missive("b", Some(a))).expect("b").id;
        let c = store.create(new_missive("c", Some(b))).expect("c").id;
        let removed = store.delete_chain(c).expect("delete");
        assert_eq!(removed, 3, "tail + two predecessors");
        assert_eq!(store.get(a).expect("get"), None);
        assert_eq!(store.get(b).expect("get"), None);
        assert_eq!(store.get(c).expect("get"), None);
    }

    /// 2.3: 可见视图只含 new/processing，按 id 升序。
    #[test]
    fn list_active_excludes_finished() {
        let mut store = SqliteStore::open_in_memory().expect("open");
        let a = store.create(new_missive("a", None)).expect("a").id;
        let b = store.create(new_missive("b", None)).expect("b").id;
        let c = store.create(new_missive("c", None)).expect("c").id;
        store.set_status(b, Status::Processing).expect("claim");
        store.set_status(c, Status::PhaseDone).expect("complete");
        let active: Vec<i64> = store
            .list_active()
            .expect("list")
            .into_iter()
            .map(|t| t.id)
            .collect();
        assert_eq!(active, vec![a, b], "PhaseDone hidden, ids ascending");
    }

    /// 2.3/8.x: 历史面只含 PhaseDone/Done（面板"显示已完成"的数据源）。
    #[test]
    fn list_finished_contains_completed_statuses() {
        let mut store = SqliteStore::open_in_memory().expect("open");
        let a = store.create(new_missive("a", None)).expect("a").id;
        let b = store.create(new_missive("b", None)).expect("b").id;
        let c = store.create(new_missive("c", None)).expect("c").id;
        store.set_status(a, Status::PhaseDone).expect("phase done");
        store.set_status(b, Status::Done).expect("done");
        let finished: Vec<i64> = store
            .list_finished()
            .expect("finished")
            .into_iter()
            .map(|t| t.id)
            .collect();
        assert_eq!(finished, vec![a, b], "PhaseDone + Done, ids ascending");
        let active: Vec<i64> = store
            .list_active()
            .expect("active")
            .into_iter()
            .map(|t| t.id)
            .collect();
        assert_eq!(active, vec![c], "finished excluded from the active set");
    }

    /// 2.3: 内容补丁只改给出字段并推进 updated_at。
    #[test]
    fn update_applies_patch_fields() {
        let mut store = SqliteStore::open_in_memory().expect("open");
        let created = store.create(new_missive("before", None)).expect("create");
        let patch = MissivePatch {
            title: Some("after".into()),
            ..Default::default()
        };
        let updated = store
            .update(created.id, patch)
            .expect("update")
            .expect("present");
        assert_eq!(updated.title, "after");
        assert_eq!(updated.content, created.content, "untouched field kept");
        assert_eq!(updated.status, Status::New, "status untouched");
    }

    /// 2.3: 后继查询（线性链）。
    #[test]
    fn successor_lookup() {
        let mut store = SqliteStore::open_in_memory().expect("open");
        let a = store.create(new_missive("a", None)).expect("a").id;
        assert_eq!(store.successor_of(a).expect("none"), None);
        let b = store.create(new_missive("b", Some(a))).expect("b").id;
        assert_eq!(store.successor_of(a).expect("some"), Some(b));
        assert_eq!(store.successor_of(b).expect("none"), None);
    }

    /// add-structured-ask-questions 1.1: 体裁 + 会话对 round-trip。
    #[test]
    fn type_and_sessions_round_trip() {
        let mut store = SqliteStore::open_in_memory().expect("open");
        let mut req = new_missive("typed", None);
        req.missive_type = MissiveType::AskQuestions;
        req.from_session = Some("project:///tmp/p\x1fmain".into());
        req.to_session = Some("project:///tmp/p\x1fmain".into());
        let created = store.create(req).expect("create");
        assert_eq!(created.missive_type, MissiveType::AskQuestions);
        assert_eq!(
            created.from_session.as_deref(),
            Some("project:///tmp/p\x1fmain")
        );
        assert_eq!(
            created.to_session.as_deref(),
            Some("project:///tmp/p\x1fmain")
        );
        let read = store.get(created.id).expect("get").expect("present");
        assert_eq!(read, created, "type and session pair survive");
    }

    /// add-structured-ask-questions 1.1: v1 老库补列 —— 老行读作
    /// `default`、会话对为 None，且重开迁移幂等。
    #[test]
    fn v1_database_gains_columns_and_reads_common_type() {
        let path = temp_db("migrate");
        {
            let conn = Connection::open(&path).expect("create v1 db");
            conn.execute_batch(SCHEMA_V1).expect("v1 ddl");
            conn.execute(
                "INSERT INTO missives (title, content, from_kind, from_id, to_kind, to_id, \
                 status, solution, project, prev, created_at, updated_at) \
                 VALUES ('legacy', 'body', 'agent', 'a', 'user', 'u', 'new', NULL, NULL, NULL, 1, 1)",
                [],
            )
            .expect("seed legacy row");
            conn.pragma_update(None, "user_version", 1i64)
                .expect("mark v1");
        }
        let mut store = SqliteStore::open(&path).expect("migrate");
        let rows = store.list_active().expect("list");
        assert_eq!(rows.len(), 1);
        let legacy = &rows[0];
        assert_eq!(
            legacy.missive_type,
            MissiveType::Common,
            "old rows fall back to common"
        );
        assert_eq!(legacy.from_session, None);
        assert_eq!(legacy.to_session, None);
        drop(store);
        // 幂等：版本已到顶，重开不再跑迁移。
        let mut reopened = SqliteStore::open(&path).expect("reopen");
        assert_eq!(reopened.list_active().expect("list").len(), 1);
        let _ = std::fs::remove_file(&path);
    }
}
