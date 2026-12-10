//! 测试共用夹具（change add-missive-chain-detail task 3.1：vm / view
//! 测试同源 —— 真 `MissiveService` + 临时工作区 + 链构造）。`cfg(test)`
//! 编译，生产零表面。

use std::path::PathBuf;

use kameo::actor::ActorRef;
use missive_service::contract::{
    Actor, ActorType, CompleteReq, CreateReq, MissiveInfo, OpCall, OpError, SetWorkspaceReq,
    Status,
};
use missive_service::ops::ParsedRequest;
use missive_service::service::MissiveService;
use std::time::{Duration, Instant};

/// 临时工作区 + 已绑定书信服务（Drop 清理；并行测试不串扰）。
pub(crate) struct TempWorkspace {
    pub(crate) dir: PathBuf,
    pub(crate) svc: ActorRef<MissiveService>,
}

impl TempWorkspace {
    /// 在给定 runtime 上起服务并绑定临时工作区；返回前必已绑好
    /// （一次服务侧创建作屏障 —— `NoWorkspace` 重试）。
    pub(crate) async fn new(handle: &tokio::runtime::Handle) -> Self {
        static N: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
        let dir = std::env::temp_dir().join(format!(
            "detail-ws-{}-{}-{}",
            std::process::id(),
            missive_service::store::now_ms(),
            N.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
        ));
        std::fs::create_dir_all(&dir).expect("temp ws");
        let svc = missive_service::service::spawn_service(handle, || {})
            .expect("spawn missive-service");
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
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        let (tx, rx) = tokio::sync::oneshot::channel();
        let req = CreateReq {
            title: title.into(),
            content: format!("{title} content"),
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
        let result = tokio::time::timeout(Duration::from_secs(5), rx)
            .await
            .expect("回执在截止内")
            .expect("回执通道在");
        match result {
            Ok(snap) => return snap.missives.last().expect("new missive visible").id,
            Err(OpError::NoWorkspace) if Instant::now() < deadline => {
                tokio::time::sleep(Duration::from_millis(20)).await; // 绑定在途
            }
            Err(e) => panic!("create rejected: {e}"),
        }
    }
}

/// 完成阶段（new|processing → PhaseDone；前驱位置前置条件）。
pub(crate) async fn complete_missive(svc: &ActorRef<MissiveService>, id: i64) {
    let (tx, rx) = tokio::sync::oneshot::channel();
    svc.tell(OpCall {
        op: ParsedRequest::Complete(CompleteReq { id }),
        reply: tx,
    })
    .try_send()
    .expect("complete tell 必达");
    let result = tokio::time::timeout(Duration::from_secs(5), rx)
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
        })
        .collect()
}
