//! 测试共用夹具（change add-missive-chain-detail task 3.1：vm / view
//! 测试同源 —— 真 `MissiveService` + 临时工作区 + 链构造）。`cfg(test)`
//! 编译，生产零表面。

use std::path::{Path, PathBuf};

use app_core::kameo::actor::ActorRef;
use missive_subsystem::contract::{
    Actor, ActorType, CompleteReq, CreateReq, MissiveInfo, MissiveType, OpCall, OpError,
    SetWorkspaceReq, Status, missive_actions,
};
use missive_subsystem::ops::ParsedRequest;
use missive_subsystem::service::MissiveService;
use std::time::{Duration, Instant};

/// 临时工作区 + 已绑定书信服务（Drop 清理；并行测试不串扰）。
pub(crate) struct TempWorkspace {
    pub(crate) dir: PathBuf,
    pub(crate) svc: ActorRef<MissiveService>,
}

impl TempWorkspace {
    /// 在给定 runtime 上起服务并绑定临时工作区；返回前必已绑好
    /// （一次服务侧创建作屏障 —— `NoWorkspace` 重试）。
    pub(crate) async fn new(handle: &app_core::tokio::runtime::Handle) -> Self {
        static N: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
        let dir = std::env::temp_dir().join(format!(
            "detail-ws-{}-{}-{}",
            std::process::id(),
            missive_subsystem::store::now_ms(),
            N.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
        ));
        std::fs::create_dir_all(&dir).expect("temp ws");
        let svc = missive_subsystem::service::spawn_service(handle, || {})
            .expect("spawn missive-subsystem");
        svc.tell(SetWorkspaceReq {
            workspace_dir: dir.clone(),
        })
        .try_send()
        .expect("bind tell 必达");
        create_missive(&svc, None, "barrier").await;
        Self { dir, svc }
    }
}

impl Drop for TempWorkspace {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

/// 经 `OpCall` 发创建（未绑工作区 = 绑定 offload 在途 → 短暂重试）；
/// 返回新书信 id（创建后落在行动面）。
pub(crate) async fn create_missive(
    svc: &ActorRef<MissiveService>,
    prev: Option<i64>,
    title: &str,
) -> i64 {
    create_typed_missive(
        svc,
        prev,
        title,
        MissiveType::Common,
        &format!("{title} content"),
    )
    .await
}

/// 同上，指定体裁与 content（分支渲染用例；体裁与 content 的同构由服务
/// 侧校验器把关 —— 非法载荷会被拒绝，调用方只给合法值）。
pub(crate) async fn create_typed_missive(
    svc: &ActorRef<MissiveService>,
    prev: Option<i64>,
    title: &str,
    missive_type: MissiveType,
    content: &str,
) -> i64 {
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        let (tx, rx) = app_core::tokio::sync::oneshot::channel();
        let req = CreateReq {
            title: title.into(),
            content: content.to_string(),
            missive_type,
            from_session: None,
            to_session: None,
            from: Actor {
                kind: ActorType::Agent,
                id: "agent-1".into(),
            },
            to: Actor {
                kind: ActorType::User,
                id: "user-1".into(),
            },
            solution: None,
            project: None,
            prev,
        };
        svc.tell(OpCall {
            op: ParsedRequest::Create(req),
            reply: tx,
        })
        .try_send()
        .expect("create tell 必达");
        let result = app_core::tokio::time::timeout(Duration::from_secs(5), rx)
            .await
            .expect("回执在截止内")
            .expect("回执通道在");
        match result {
            Ok(snap) => return snap.missives.last().expect("new missive visible").id,
            Err(OpError::NoWorkspace) if Instant::now() < deadline => {
                app_core::tokio::time::sleep(Duration::from_millis(20)).await; // 绑定在途
            }
            Err(e) => panic!("create rejected: {e}"),
        }
    }
}

/// 直插一条不经服务校验的书信（服务创建面按体裁校验同构 —— 只有合法
/// 载荷能过；此口模拟"库内已有不合 schema 的行"（存量 / 外部写入），
/// 渲染兜底用例专用）。
pub(crate) fn insert_raw_missive(
    ws_dir: &Path,
    title: &str,
    missive_type: MissiveType,
    content: &str,
) -> i64 {
    use missive_subsystem::store::MissiveStore;
    let mut store = missive_subsystem::store::sqlite::SqliteStore::open(
        &missive_subsystem::store::store_path(ws_dir),
    )
    .expect("open store directly");
    let created = store
        .create(missive_subsystem::store::NewMissive {
            title: title.into(),
            content: content.to_string(),
            missive_type,
            from: Actor {
                kind: ActorType::Agent,
                id: "agent-1".into(),
            },
            to: Actor {
                kind: ActorType::User,
                id: "user-1".into(),
            },
            from_session: None,
            to_session: None,
            solution: None,
            project: None,
            prev: None,
        })
        .expect("raw insert");
    created.id
}

/// 完成阶段（new|processing → PhaseDone；前驱位置前置条件）。
pub(crate) async fn complete_missive(svc: &ActorRef<MissiveService>, id: i64) {
    let (tx, rx) = app_core::tokio::sync::oneshot::channel();
    svc.tell(OpCall {
        op: ParsedRequest::Complete(CompleteReq { id }),
        reply: tx,
    })
    .try_send()
    .expect("complete tell 必达");
    let result = app_core::tokio::time::timeout(Duration::from_secs(5), rx)
        .await
        .expect("回执在截止内")
        .expect("回执通道在");
    result.expect("complete accepted");
}

/// 造书信链记录（去重/渲染用例的链载荷；字段形状 = contract）。
pub(crate) fn chain_of(ids: &[i64]) -> Vec<MissiveInfo> {
    ids.iter()
        .map(|&id| MissiveInfo {
            id,
            title: format!("m{id}"),
            content: format!("body {id}"),
            missive_type: Default::default(),
            from_session: None,
            to_session: None,
            from: Actor {
                kind: ActorType::Agent,
                id: "agent-1".into(),
            },
            to: Actor {
                kind: ActorType::User,
                id: "user-1".into(),
            },
            status: Status::New,
            solution: None,
            project: None,
            prev: None,
            created_at: 0,
            updated_at: 0,
            actions: missive_actions(Default::default(), Status::New),
        })
        .collect()
}
