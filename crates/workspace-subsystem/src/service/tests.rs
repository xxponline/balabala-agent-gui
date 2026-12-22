    //! service actor 用例（change workspace-kameo-migration D12）：直驱 actor
    //! 状态核 —— "喂消息、断状态" 形态。驱动缝：[`drive`] 把 `Ask` 解释为
    //! typed 调用（open/op/get_tree/watch），回执/树变更/git 完成经共享观测
    //! 面 [`MsgLog`] 记录（信封形状的观测记录，断言体零改写）。

    use super::*;
    use crate::contract::{
        ACTION_AGENT_CREATE, ACTION_CREATE_WORKTREE, ACTION_PULL,
        ACTION_PUSH, GetTreeReq, LoadError, LoadReq, WorkspaceEvents, solution_node_id,
    };
    use crate::testkit::block_on;
    use app_core::vocab::payload::Payload;
    use std::any::Any;
    use std::path::PathBuf;
    use std::sync::{Arc, Mutex};

    // ---- 旧 kind 常量（测试本地保留 —— 断言体零改写的驱动缝） ----
    const KIND_LOAD: &str = "solution.load";
    const KIND_GET_TREE: &str = "solution.get_tree";
    const KIND_ACTION: &str = "solution.action";
    const KIND_WATCH: &str = "solution.watch";
    const KIND_OP_REPLY: &str = "solution.reply";
    const KIND_TREE_CHANGED: &str = "solution.tree_changed";
    const KIND_GIT_OP_FINISHED: &str = "solution.git_op_finished";

    /// ask 载荷（类型擦除 —— 旧 `ask_env(kind, value)` 签名保形）。
    struct Ask {
        kind: &'static str,
        payload: Arc<dyn Any + Send + Sync>,
    }

    fn ask_env<T: Any + Send + Sync>(kind: &'static str, value: T) -> Ask {
        Ask {
            kind,
            payload: Arc::new(value),
        }
    }

    /// 出站事件（typed 通路可观测面镜像成旧信封形状 —— 断言体零改写）。
    /// `corr` 恒 `None`：typed 消息无 corr 槽 —— 旧"完成事件无 corr"断言
    /// 结构性为真（design D1 语义换载体）。
    struct Ev {
        kind: &'static str,
        corr: Option<()>,
        payload: Arc<dyn Any + Send + Sync>,
    }

    impl Ev {
        fn downcast<T: Any + Send + Sync>(&self) -> Result<&T, ()> {
            self.payload.downcast_ref::<T>().ok_or(())
        }
    }

    impl Clone for Ev {
        fn clone(&self) -> Self {
            Self {
                kind: self.kind,
                corr: self.corr,
                payload: self.payload.clone(),
            }
        }
    }

    /// 共享观测面：出站事件 + 捕获的后台任务 + 自投完成队列。
    struct Shared {
        events: Arc<Mutex<Vec<Ev>>>,
        spawned: Arc<Mutex<Vec<TaskFuture>>>,
        done: Arc<Mutex<Vec<GitOpFinished>>>,
        unfed: Arc<Mutex<Vec<GitOpFinished>>>,
    }

    impl Default for Shared {
        fn default() -> Self {
            Self {
                events: Arc::new(Mutex::new(Vec::new())),
                spawned: Arc::new(Mutex::new(Vec::new())),
                done: Arc::new(Mutex::new(Vec::new())),
                unfed: Arc::new(Mutex::new(Vec::new())),
            }
        }
    }

    /// 消息日志（旧 `TestMessaging` 等价替身 —— `sent()`/`drive_spawned()`
    /// 同形）。
    #[derive(Clone)]
    struct MsgLog(Arc<Shared>);

    impl MsgLog {
        fn sent(&self) -> Vec<Ev> {
            self.0.events.lock().expect("events poisoned").clone()
        }

        /// 驱动捕获的后台任务至完成（旧 `msg.drive_spawned()` 同形）；
        /// 自投完成（create/delete 回环）记为 to-self 完成事件并留给
        /// `drive_bg` 喂回状态核。
        fn drive_spawned(&self) {
            let mut futs = std::mem::take(&mut *self.0.spawned.lock().expect("spawned poisoned"));
            for fut in futs.drain(..) {
                block_on(fut);
            }
            let done: Vec<GitOpFinished> =
                std::mem::take(&mut *self.0.done.lock().expect("done poisoned"));
            for d in done {
                self.0.events.lock().expect("events poisoned").push(Ev {
                    kind: KIND_GIT_OP_FINISHED,
                    corr: None,
                    payload: Arc::new(d.clone()),
                });
                self.0.unfed.lock().expect("unfed poisoned").push(d);
            }
        }
    }

    /// 订阅记录器（[`PushPort`] —— 测试侧 VM 替身）。
    struct RecPush(Arc<Shared>);

    impl WorkspaceEvents for RecPush {
        fn push_tree(&self, event: TreeChanged) {
            self.0.events.lock().expect("events poisoned").push(Ev {
                kind: KIND_TREE_CHANGED,
                corr: None,
                payload: Arc::new(event),
            });
        }
        fn push_git(&self, event: GitOpFinished) {
            self.0.events.lock().expect("events poisoned").push(Ev {
                kind: KIND_GIT_OP_FINISHED,
                corr: None,
                payload: Arc::new(event),
            });
        }
    }

    /// 测试装置：纯核 service（无 actor 信箱）+ 捕获投放口 + 共享观测面。
    struct Rig {
        svc: WorkspaceService,
        sh: Arc<Shared>,
    }

    fn new_rig() -> (MsgLog, Rig) {
        let sh = Arc::new(Shared::default());
        let spawn_src = sh.clone();
        let svc = WorkspaceService {
            spawn: Arc::new(move |fut| {
                spawn_src
                    .spawned
                    .lock()
                    .expect("spawned poisoned")
                    .push(fut);
            }),
            done_sink: Some(sh.done.clone()),
            ..WorkspaceService::new()
        };
        (MsgLog(sh.clone()), Rig { svc, sh })
    }

    fn record_reply(sh: &Shared, res: OpResult) {
        sh.events.lock().expect("events poisoned").push(Ev {
            kind: KIND_OP_REPLY,
            corr: None,
            payload: Arc::new(res),
        });
    }

    /// 驱动一条 ask 至完成（D12 驱动缝）。
    /// 只记**出站**（回执/推送/reject），ask 本身仅在 reject 分支入队。
    fn drive(rig: &mut Rig, ask: Ask) {
        match ask.kind {
            KIND_LOAD => {
                let ws = ask
                    .payload
                    .downcast_ref::<LoadReq>()
                    .expect("LoadReq 载荷")
                    .workspace_dir
                    .clone();
                let (tx, rx) = oneshot::channel();
                rig.svc.on_open(ws, tx);
                let res = block_on(rx).expect("open 必有回执");
                record_reply(&rig.sh, res);
            }
            KIND_GET_TREE => {
                let snap = block_on(rig.svc.on_get_tree());
                record_reply(&rig.sh, Ok(snap));
            }
            KIND_ACTION => {
                let inv = ask
                    .payload
                    .downcast_ref::<ActionInvoke>()
                    .expect("ActionInvoke 载荷")
                    .clone();
                let (tx, rx) = oneshot::channel();
                block_on(rig.svc.on_op(inv, tx));
                match block_on(rx) {
                    Ok(res) => record_reply(&rig.sh, res),
                    Err(_) => {
                        // reply 丢弃 = reject 等价 → ask 原件入队（可观测，
                        // 旧 reject() 推原件同形）
                        rig.sh.events.lock().expect("events poisoned").push(Ev {
                            kind: ask.kind,
                            corr: None,
                            payload: ask.payload,
                        });
                    }
                }
            }
            KIND_WATCH => {
                let push = RecPush(rig.sh.clone());
                block_on(rig.svc.on_watch(Arc::new(push)));
            }
            other => panic!("未知 ask kind: {other}"),
        }
    }

    /// 每测试独立 temp 根（进程 id + 名字，平行安全）。
    fn temp_ws(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("sol-svc-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        // 驱动缝适配（D12）：旧 `KIND_LOAD` 不含 probe（marker 校验在 shell）；
        // 新 `Open` 合一（D2）先过 probe —— 测试根一律是合法工作区。
        crate::lifecycle::create_workspace_files(&dir).expect("测试根写 marker");
        dir
    }

    /// 造一个真实项目目录（simple item 的 path 必须存在，spec）。
    fn make_project(ws: &std::path::Path, name: &str) -> PathBuf {
        let root = ws.join(name);
        std::fs::create_dir_all(&root).unwrap();
        root
    }

    /// 取最后一条回执（多轮 ask 后取最新轮）。
    fn last_reply(msg: &MsgLog) -> OpResult {
        msg.sent()
            .into_iter()
            .rfind(|e| e.kind == KIND_OP_REPLY)
            .expect("应有回执")
            .downcast::<OpResult>()
            .expect("回执类型")
            .clone()
    }

    /// 项目根 → solution 节点 id（change solution-multi-project D2: 身份键
    /// = `name`, 而本文件的 fixture 走 legacy `path` 载入 → name = 根末段,
    /// 与服务端推导同源）。
    fn node_of(p: &std::path::Path) -> String {
        solution_node_id(
            p.file_name()
                .map(|s| s.to_string_lossy().into_owned())
                .as_deref()
                .unwrap_or(""),
        )
    }

    /// 写入口单点后的 create ask（design D6）：`node = None`
    /// （workspace 级动作, design D4）。name 由根末段推导（同 loader）。
    fn create_env(path: PathBuf) -> Ask {
        create_env_with(path, None, None)
    }

    /// 带 flag 的 create ask（change solution-create-flags design D1：
    /// `None` = 未指定 → enabled）。
    fn create_env_with(
        path: PathBuf,
        register_to_asset_manager: Option<bool>,
        git_enabled: Option<bool>,
    ) -> Ask {
        let name = path
            .file_name()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_default();
        ask_env(
            KIND_ACTION,
            ActionInvoke {
                node: None,
                action_id: ACTION_CREATE.to_string(),
                args: Some(Payload::new(CreateReq {
                    name,
                    paths: vec![path],
                    register_to_asset_manager,
                    git_enabled,
                })),
            },
        )
    }

    /// fix-windows-test-baseline C (spec: Historical prefixed entries):
    /// 旧 `\\?\` 条目载入即归一为 plain → plain 再提交 = no-op，
    /// 不产生重复项；no-op 不写盘，文件保持原样。
    #[cfg(windows)]
    #[test]
    fn legacy_prefixed_entry_normalizes_on_load_and_resubmit_is_noop() {
        let ws = temp_ws("plain-path");
        let proj = make_project(&ws, "proj");
        let prefixed = format!(r"\\?\{}", proj.display()); // canonicalize 形态
        std::fs::write(
            loader::solutions_path(&ws),
            app_core::serde_json::json!([{"type": "simple", "path": prefixed}]).to_string(),
        )
        .unwrap();
        let (msg, mut svc) = new_rig();
        drive(
            &mut svc,
            ask_env(
                KIND_LOAD,
                LoadReq {
                    workspace_dir: ws.clone(),
                },
            ),
        );
        assert!(
            last_reply(&msg).is_ok(),
            "带前缀条目应可载入: {:?}",
            last_reply(&msg)
        );
        // plain 同路径再提交 → no-op（载入侧已归一, 比对同形）
        drive(&mut svc, create_env(proj.clone()));
        assert!(last_reply(&msg).is_ok(), "no-op 也应回执 Ok");
        let txt = std::fs::read_to_string(loader::solutions_path(&ws)).unwrap();
        assert_eq!(
            txt.matches("\"type\"").count(),
            1,
            "不得产生重复条目: {txt}"
        );
    }

    /// configure 动作信封：目标在 `node`（design D4 目标单源），值在 `args`。
    ///
    /// 一次 invoke 携带两面值（change solution-config-panel D4）—
    /// `None` 字段 = 未指定 → 该 flag 不改。
    fn configure_env(target: &std::path::Path, cfg: ConfigureReq) -> Ask {
        ask_env(
            KIND_ACTION,
            ActionInvoke {
                node: Some(node_of(target)),
                action_id: ACTION_CONFIGURE.to_string(),
                args: Some(Payload::new(cfg)),
            },
        )
    }

    /// task 2.1 验证：Load/GetTree 回执（成功态）。
    #[test]
    fn load_and_get_tree_reply_snapshot() {
        let ws = temp_ws("load");
        let foo = make_project(&ws, "foo");
        std::fs::write(
            loader::solutions_path(&ws),
            app_core::serde_json::json!([{"type": "simple", "path": foo}]).to_string(),
        )
        .unwrap();
        let (msg, mut svc) = new_rig();

        drive(&mut svc, ask_env(KIND_LOAD, LoadReq { workspace_dir: ws.clone() }));
        let Ok(snap) = last_reply(&msg) else {
            panic!("load 应成功");
        };
        assert_eq!(snap.tree().projects.len(), 1);
        assert_eq!(snap.tree().projects[0].name, "foo");
        assert_eq!(snap.handoff().projects.len(), 1);

        drive(&mut svc, ask_env(KIND_GET_TREE, GetTreeReq));
        assert_eq!(last_reply(&msg), Ok(snap), "GetTree 与 Load 回执同源同值");
    }

    /// 2.2: 服务 `snapshot()` 的节点携带描述符与 label — 右键菜单零往返
    /// 的数据源（design D3; 走真实构造路径, 不是契约侧的 helper）。
    #[test]
    fn snapshot_carries_action_descriptors_on_solution_nodes() {
        use crate::contract::ACTION_CONFIGURE_OPEN;

        let ws = temp_ws("actions");
        let foo = make_project(&ws, "foo");
        // 缺 flag 默认 enabled (spec: legacy item without flags)
        std::fs::write(
            loader::solutions_path(&ws),
            app_core::serde_json::json!([{"type": "simple", "path": foo}]).to_string(),
        )
        .unwrap();
        let (msg, mut svc) = new_rig();

        drive(&mut svc, ask_env(KIND_LOAD, LoadReq { workspace_dir: ws.clone() }));
        let Ok(snap) = last_reply(&msg) else {
            panic!("load 应成功");
        };

        let root = &snap.hierarchy[0];
        let ids: Vec<&str> = root.actions.iter().map(|a| a.id.as_str()).collect();
        assert_eq!(
            ids,
            vec![ACTION_CONFIGURE_OPEN],
            "solution 节点声明唯一一条配置入口"
        );
        assert_eq!(root.actions[0].label, "配置…", "描述符携带 label");
        assert_eq!(
            root.actions[0].checked,
            None,
            "不再是开关: 当前值住在 tab (change solution-config-panel D3)"
        );
        assert_eq!(
            root.projects[0]
                .actions
                .iter()
                .map(|a| a.id.as_str())
                .collect::<Vec<_>>(),
            vec![
                ACTION_PULL,
                ACTION_PUSH,
                ACTION_CREATE_WORKTREE,
                ACTION_AGENT_CREATE,
                app_core::contract::asset::ACTION_COPY_PATH,
                app_core::contract::asset::ACTION_REVEAL,
            ],
            "project 节点恒声明三个 git 动作 + 会话单入口 + 路径动作"
        );
    }

    /// task 2.1 验证：失败回执只有结构化 reason，不缓存部分树（spec:
    /// Solution load failures）。
    #[test]
    fn load_failure_replies_reason_without_partial_tree() {
        let ws = temp_ws("fail");
        std::fs::write(
            loader::solutions_path(&ws),
            r#"[{"type": "simple", "path": "/gone-never-existed"}]"#,
        )
        .unwrap();
        let (msg, mut svc) = new_rig();

        drive(&mut svc, ask_env(KIND_LOAD, LoadReq { workspace_dir: ws.clone() }));
        assert!(
            matches!(last_reply(&msg), Err(OpError::Load(LoadError::MissingPath(_)))),
            "死 path → MissingPath 结构化 reason"
        );

        // 失败后状态未被部分覆盖（spec: no partial project tree cached）
        drive(&mut svc, ask_env(KIND_GET_TREE, GetTreeReq));
        assert_eq!(
            last_reply(&msg),
            Ok(TreeSnapshot::default()),
            "失败的 load 不留部分树"
        );
    }

    /// 2.1: load **绑定**工作区目录 (design D5) —
    /// 失败不记目录；绑定后 create/configure 落到该目录。
    #[test]
    fn load_binds_workspace_dir_only_on_success() {
        let ws = temp_ws("bind");
        let foo = make_project(&ws, "foo");
        let (msg, mut svc) = new_rig();

        // (a) load 失败 → 目录**未**记录
        std::fs::write(loader::solutions_path(&ws), "{oops").unwrap();
        drive(&mut svc, ask_env(KIND_LOAD, LoadReq { workspace_dir: ws.clone() }));
        assert!(
            matches!(last_reply(&msg), Err(OpError::Load(_))),
            "坏 solutions → load 失败"
        );

        // 未绑定 → create 无处落盘; 且**不改内存** (先查再改)
        drive(&mut svc, create_env(foo.clone()));
        assert!(
            matches!(last_reply(&msg), Err(OpError::Persist(_))),
            "未绑定不得 create"
        );
        drive(&mut svc, ask_env(KIND_GET_TREE, GetTreeReq));
        assert_eq!(
            last_reply(&msg).unwrap().tree().projects.len(),
            0,
            "失败不得留半改状态"
        );

        // (b) load 成功 → 绑定 → create 落进**绑定的**目录
        std::fs::write(loader::solutions_path(&ws), "[]").unwrap();
        drive(&mut svc, ask_env(KIND_LOAD, LoadReq { workspace_dir: ws.clone() }));
        assert!(last_reply(&msg).is_ok(), "合法空 solutions 应 load 成功");

        drive(&mut svc, create_env(foo.clone()));
        assert!(last_reply(&msg).is_ok(), "已绑定 → create 成功");

        let on_disk = loader::load_items(&ws).expect("落盘可读");
        assert_eq!(on_disk.len(), 1, "create 应写进绑定的目录");
        assert_eq!(on_disk[0].paths(), [foo.as_path()]);
        assert_eq!(on_disk[0].name(), "foo", "name 由根末段推导");
    }

    /// change solution-create-flags 1.2: create 请求的两个 flag 原样落盘;
    /// `None` = 未指定 → enabled (design D1, 与文件缺省口径一致)。
    #[test]
    fn create_persists_requested_flags() {
        let ws = temp_ws("create-flags");
        let alpha = make_project(&ws, "alpha");
        let beta = make_project(&ws, "beta");
        let (msg, mut svc) = new_rig();
        drive(
            &mut svc,
            ask_env(KIND_LOAD, LoadReq {
                workspace_dir: ws.clone(),
            }),
        );
        assert!(last_reply(&msg).is_ok(), "空 solutions load 成功");

        // 显式 register=false、git 未指定 → false / true
        drive(&mut svc, create_env_with(alpha, Some(false), None));
        assert!(last_reply(&msg).is_ok(), "带 flag create 成功");
        // 两个都未指定 → 双 enabled (兼容硬编码时代的旧口径)
        drive(&mut svc, create_env_with(beta, None, None));
        assert!(last_reply(&msg).is_ok(), "未指定 create 成功");

        let on_disk = loader::load_items(&ws).expect("落盘可读");
        assert_eq!(on_disk.len(), 2, "两条 item");
        let flags = |i: &SolutionItem| match i {
            SolutionItem::Simple {
                register_to_asset_manager,
                git_enabled,
                ..
            } => (*register_to_asset_manager, *git_enabled),
        };
        assert_eq!(
            flags(&on_disk[0]),
            (false, true),
            "显式 false 原样落地, None → enabled"
        );
        assert_eq!(flags(&on_disk[1]), (true, true), "None/None → 双 enabled");
    }

    /// change solution-create-flags 1.3: 创建时 register=false → project
    /// 进 solution 树但不进交树 (spec delta 场景: Unchecking registration
    /// keeps the project out of the asset tree); 默认创建则照常交树。
    #[test]
    fn create_with_register_false_keeps_project_out_of_handoff() {
        let ws = temp_ws("create-noreg");
        let alpha = make_project(&ws, "alpha");
        let beta = make_project(&ws, "beta");
        let (msg, mut svc) = new_rig();
        drive(
            &mut svc,
            ask_env(KIND_LOAD, LoadReq {
                workspace_dir: ws.clone(),
            }),
        );
        assert!(last_reply(&msg).is_ok(), "空 solutions load 成功");

        // register=false 创建 → 树有、交树无
        drive(&mut svc, create_env_with(alpha, Some(false), Some(true)));
        let snap = last_reply(&msg).unwrap();
        assert_eq!(
            snap.tree().projects.len(),
            1,
            "solution 树含新建 project"
        );
        assert!(
            snap.handoff().projects.is_empty(),
            "未注册 project 不进交树"
        );

        // 对照：未指定（enabled）创建 → 照常交树
        drive(&mut svc, create_env_with(beta, None, None));
        let snap = last_reply(&msg).unwrap();
        assert_eq!(snap.tree().projects.len(), 2, "两 project 都在树");
        assert_eq!(
            snap.handoff().projects.len(),
            1,
            "注册开启的才进交树"
        );
        assert_eq!(snap.handoff().projects[0].name, "beta");
    }

    /// 2.3 + 2.4: 三层错误归属 (design D4/D6, 实施期定案 C) —
    /// 未知 action id **即时回执**; node 格式坏 **reject 落死信**;
    /// node 对但无此 solution 回 `NoSuch`。三者都不改状态。
    #[test]
    fn action_error_attribution_is_three_way() {
        let ws = temp_ws("act-err");
        let foo = make_project(&ws, "foo");
        std::fs::write(
            loader::solutions_path(&ws),
            app_core::serde_json::json!([{"type": "simple", "path": foo}]).to_string(),
        )
        .unwrap();
        let (msg, mut svc) = new_rig();
        drive(&mut svc, ask_env(KIND_LOAD, LoadReq { workspace_dir: ws.clone() }));
        assert!(last_reply(&msg).is_ok(), "load 应成功");

        let reply_count = |msg: &MsgLog| {
            msg.sent().iter().filter(|e| e.kind == KIND_OP_REPLY).count()
        };

        // (a) 服务未声明的 action id → **立即**回执 UnknownAction (不等 5s 超时)
        drive(&mut svc, ask_env(
            KIND_ACTION,
            ActionInvoke {
                node: Some(node_of(&foo)),
                action_id: "does.not.exist".to_string(),
                args: None,
            },
        ));
        assert!(
            matches!(last_reply(&msg), Err(OpError::UnknownAction(a)) if a == "does.not.exist"),
            "未知 action id 即时回执并点名, 实际: {:?}",
            last_reply(&msg)
        );

        // (b) node 格式坏 → reject (不产生回执), 但**必须可观测** —
        // spec: the failure is reported rather than silently ignored
        let before = reply_count(&msg);
        let asks_before = msg
            .sent()
            .iter()
            .filter(|e| e.kind == KIND_ACTION)
            .count();
        drive(&mut svc, ask_env(
            KIND_ACTION,
            ActionInvoke {
                node: Some("project://not-a-solution".to_string()),
                action_id: ACTION_CONFIGURE.to_string(),
                args: None,
            },
        ));
        assert_eq!(
            reply_count(&msg),
            before,
            "node 格式坏 → reject, 不回信封 (与 downcast 失败同语义)"
        );
        assert_eq!(
            msg.sent().iter().filter(|e| e.kind == KIND_ACTION).count(),
            asks_before + 1,
            "reject 仍入出站队列 (可观测) — 不是静默丢弃"
        );

        // (c) node 前缀对但无此 solution → 用户可见 NoSuch
        drive(&mut svc, ask_env(
            KIND_ACTION,
            ActionInvoke {
                node: Some(node_of(std::path::Path::new("/a/gone"))),
                action_id: ACTION_CONFIGURE.to_string(),
                args: None,
            },
        ));
        assert!(
            matches!(last_reply(&msg), Err(OpError::NoSuch(_))),
            "无此 solution → NoSuch, 实际: {:?}",
            last_reply(&msg)
        );

        // 三层都不得改状态
        drive(&mut svc, ask_env(KIND_GET_TREE, GetTreeReq));
        assert_eq!(
            last_reply(&msg).unwrap().tree().projects.len(),
            1,
            "三层错误都不改状态"
        );
    }

    /// change `agent-launch-trust-menu` 2.3 验证：会话启动两入口虽由本
    /// 服务**声明**，但 `on_op` 无对应分派臂 —— invoke 即 `UnknownAction`
    /// 并点名 id，状态与落盘文件均不变（spec: invoking a session entry
    /// changes nothing）。
    #[test]
    fn session_entry_invocations_are_rejected_without_effect() {
        let ws = temp_ws("agent-entry-reject");
        let foo = make_project(&ws, "foo");
        std::fs::write(
            loader::solutions_path(&ws),
            app_core::serde_json::json!([{"type": "simple", "path": foo}]).to_string(),
        )
        .unwrap();
        let (msg, mut svc) = new_rig();
        drive(&mut svc, ask_env(KIND_LOAD, LoadReq { workspace_dir: ws.clone() }));
        assert!(last_reply(&msg).is_ok(), "load 应成功");
        let file_before = std::fs::read_to_string(loader::solutions_path(&ws)).unwrap();

        for id in [ACTION_AGENT_CREATE] {
            drive(&mut svc, ask_env(
                KIND_ACTION,
                ActionInvoke {
                    node: Some(node_of(&foo)),
                    action_id: id.to_string(),
                    args: None,
                },
            ));
            assert!(
                matches!(last_reply(&msg), Err(OpError::UnknownAction(a)) if a == id),
                "{id} 未被本服务受理并点名 id, 实际: {:?}",
                last_reply(&msg)
            );
        }

        drive(&mut svc, ask_env(KIND_GET_TREE, GetTreeReq));
        assert_eq!(
            last_reply(&msg).unwrap().tree().projects.len(),
            1,
            "两次拒绝不改状态"
        );
        assert_eq!(
            std::fs::read_to_string(loader::solutions_path(&ws)).unwrap(),
            file_before,
            "两次拒绝不写盘"
        );
    }

    /// task 2.1 验证：状态单份——items 是唯一真值，load 整体替换、
    /// create 增量、GetTree 同源（design D7）。
    #[test]
    fn state_is_single_source_of_truth() {
        let ws = temp_ws("state");
        let foo = make_project(&ws, "foo");
        let bar = make_project(&ws, "bar");
        std::fs::write(
            loader::solutions_path(&ws),
            app_core::serde_json::json!([{"type": "simple", "path": foo}]).to_string(),
        )
        .unwrap();
        let (msg, mut svc) = new_rig();

        drive(&mut svc, ask_env(KIND_LOAD, LoadReq { workspace_dir: ws.clone() }));
        assert_eq!(last_reply(&msg).unwrap().tree().projects.len(), 1);

        // create 增量
        drive(&mut svc, create_env(bar.clone()));
        assert_eq!(last_reply(&msg).unwrap().tree().projects.len(), 2);

        // load 整体替换（新工作区只有 1 项）
        let ws2 = temp_ws("state2");
        let qux = make_project(&ws2, "qux");
        std::fs::write(
            loader::solutions_path(&ws2),
            app_core::serde_json::json!([{"type": "simple", "path": qux}]).to_string(),
        )
        .unwrap();
        drive(&mut svc, ask_env(KIND_LOAD, LoadReq { workspace_dir: ws2 }));
        let snap = last_reply(&msg).unwrap();
        assert_eq!(snap.tree().projects.len(), 1, "load 替换而非追加");
        assert_eq!(snap.tree().projects[0].name, "qux");
    }

    /// task 3.2 验证：重复 Create 不产生重复 solution/project（spec:
    /// Re-adding an existing solution changes nothing——无重复交树）。
    #[test]
    fn duplicate_create_is_noop() {
        

        let ws = temp_ws("dup-create");
        let foo = make_project(&ws, "foo");
        let (msg, mut svc) = new_rig();

        // watch 握手 (订阅身份 = 99) — 让树变更事件可观测
        drive(&mut svc, ask_env(KIND_WATCH, ()));

        // 绑定工作区 (design D5): create 的落盘目标来自绑定, 不再随请求带
        drive(&mut svc, ask_env(KIND_LOAD, LoadReq { workspace_dir: ws.clone() }));

        drive(&mut svc, create_env(foo.clone()));
        let first = last_reply(&msg).unwrap();
        assert_eq!(first.tree().projects.len(), 1);
        let tells_after_first = msg
            .sent()
            .iter()
            .filter(|e| e.kind == KIND_TREE_CHANGED)
            .count();
        assert!(tells_after_first >= 1, "首次 create 应发树变更");

        // 重复 create → 幂等: 不重复、不写盘、不再发树变更
        drive(&mut svc, create_env(foo.clone()));
        let second = last_reply(&msg).unwrap();
        assert_eq!(second.tree().projects.len(), 1, "不产生重复 project");
        assert_eq!(second, first, "回执同值 (原样返回)");
        let text = std::fs::read_to_string(loader::solutions_path(&ws)).unwrap();
        // 落盘写新形态 (`name` + `paths`) —— 数条目以 name 为准
        assert_eq!(text.matches("\"name\"").count(), 1, "solutions 文件不重复: {text}");
        let tells_after_second = msg
            .sent()
            .iter()
            .filter(|e| e.kind == KIND_TREE_CHANGED)
            .count();
        assert_eq!(
            tells_after_second, tells_after_first,
            "重复 create 不发树变更 (不重复交树, spec)"
        );
    }

    /// task 3.2 验证：重复 Configure 无状态变化且不 re-trigger handoff
    /// (spec: Re-applying the same configuration is a no-op)。
    #[test]
    fn duplicate_configure_is_noop() {
        use crate::contract::{ConfigureReq};

        let ws = temp_ws("dup-config");
        let foo = make_project(&ws, "foo");
        let (msg, mut svc) = new_rig();
        drive(&mut svc, ask_env(KIND_WATCH, ()));
        drive(&mut svc, ask_env(
            KIND_LOAD,
            LoadReq {
                workspace_dir: ws.clone(),
            },
        ));
        // 先写入合法 solutions 文件并重载 (load 需真实文件)
        std::fs::write(
            loader::solutions_path(&ws),
            app_core::serde_json::json!([{"type": "simple", "path": foo}]).to_string(),
        )
        .unwrap();
        drive(&mut svc, ask_env(
            KIND_LOAD,
            LoadReq {
                workspace_dir: ws.clone(),
            },
        ));

        // 真实变更: 关注册 → 发树变更
        // 一次 invoke 携带两面值 (change solution-config-panel D4):
        // 显式值原样写入, `None` 字段不改
        let cfg = ConfigureReq {
            register_to_asset_manager: Some(false),
            git_enabled: None,
            paths: None,
        };
        drive(&mut svc, configure_env(&foo.clone(), cfg));
        let after_change = last_reply(&msg).unwrap();
        assert!(after_change.handoff().projects.is_empty(), "关注册后交树收缩");
        let tells_after_change = msg
            .sent()
            .iter()
            .filter(|e| e.kind == KIND_TREE_CHANGED)
            .count();

        // 同值重放 → no-op: 状态不变、不再发树变更
        let cfg2 = ConfigureReq {
            register_to_asset_manager: Some(false),
            git_enabled: None,
            paths: None,
        };
        drive(&mut svc, configure_env(&foo.clone(), cfg2));
        let after_replay = last_reply(&msg).unwrap();
        assert_eq!(after_replay, after_change, "状态无变化");
        let tells_after_replay = msg
            .sent()
            .iter()
            .filter(|e| e.kind == KIND_TREE_CHANGED)
            .count();
        assert_eq!(
            tells_after_replay, tells_after_change,
            "同值重放不发树变更 (不 re-trigger handoff, spec)"
        );
    }

    /// task 2.1 验证: configure 的 `paths` **整表按值替换**（顺序即请求
    /// 顺序）/ 省略不动 / 同值重放 = no-op（spec: Paths list replaces by
    /// value / Omitted paths list stays untouched / Re-applying the same
    /// configuration is a no-op）。
    #[test]
    fn configure_paths_replace_by_value_and_omission_keeps_them() {
        use crate::contract::ConfigureReq;

        let ws = temp_ws("cfg-paths");
        let alpha = make_project(&ws, "alpha");
        let beta = make_project(&ws, "beta");
        let gamma = make_project(&ws, "gamma");
        let (msg, mut svc) = new_rig();
        drive(&mut svc, ask_env(KIND_WATCH, ()));
        std::fs::write(
            loader::solutions_path(&ws),
            app_core::serde_json::json!([{
                "type": "simple",
                "paths": [alpha.display().to_string(), beta.display().to_string()]
            }])
            .to_string(),
        )
        .unwrap();
        drive(&mut svc, ask_env(KIND_LOAD, LoadReq { workspace_dir: ws.clone() }));
        assert!(last_reply(&msg).is_ok(), "两 path 载入应成功");
        let tells_base = msg
            .sent()
            .iter()
            .filter(|e| e.kind == KIND_TREE_CHANGED)
            .count();

        // (a) 整表替换: [alpha, beta] → [beta, gamma], 顺序即请求顺序
        drive(
            &mut svc,
            configure_env(
                &alpha,
                ConfigureReq {
                    register_to_asset_manager: None,
                    git_enabled: None,
                    paths: Some(vec![beta.clone(), gamma.clone()]),
                },
            ),
        );
        assert!(last_reply(&msg).is_ok(), "替换应成功");
        let on_disk = loader::load_items(&ws).expect("落盘可读");
        assert_eq!(
            on_disk[0].paths(),
            [beta.as_path(), gamma.as_path()],
            "持久化按值按序"
        );
        drive(&mut svc, ask_env(KIND_GET_TREE, GetTreeReq));
        let roots: Vec<PathBuf> = last_reply(&msg)
            .unwrap()
            .tree()
            .projects
            .iter()
            .map(|p| p.root.clone())
            .collect();
        assert_eq!(
            roots,
            vec![beta.clone(), gamma.clone()],
            "project 行跟随列表序 (spec: one project per path)"
        );

        // (b) 省略 paths → 成员不动, 只翻 flag
        drive(
            &mut svc,
            configure_env(
                &alpha,
                ConfigureReq {
                    register_to_asset_manager: Some(false),
                    git_enabled: None,
                    paths: None,
                },
            ),
        );
        assert!(last_reply(&msg).is_ok());
        let on_disk = loader::load_items(&ws).expect("落盘可读");
        assert_eq!(
            on_disk[0].paths(),
            [beta.as_path(), gamma.as_path()],
            "省略列表 → 成员原样"
        );
        assert!(
            !on_disk[0].register_to_asset_manager(),
            "被点名的 flag 照常落地"
        );

        // (c) 同值重放 → no-op: 不再发树变更
        let tells_before = msg
            .sent()
            .iter()
            .filter(|e| e.kind == KIND_TREE_CHANGED)
            .count();
        drive(
            &mut svc,
            configure_env(
                &alpha,
                ConfigureReq {
                    register_to_asset_manager: Some(false),
                    git_enabled: None,
                    paths: Some(vec![beta.clone(), gamma.clone()]),
                },
            ),
        );
        assert!(last_reply(&msg).is_ok());
        let tells_after = msg
            .sent()
            .iter()
            .filter(|e| e.kind == KIND_TREE_CHANGED)
            .count();
        assert_eq!(tells_after, tells_before, "同值重放不发树变更");
        assert!(tells_before >= tells_base, "(a)(b) 各发一次树变更");
    }

    /// task 2.4 验证: 手编文件的重名 / 重 path → 载入回复**点名重复值**,
    /// 且不带部分树（spec: Duplicate identity fails the load）。
    #[test]
    fn duplicate_identity_fails_load_naming_the_value() {
        let ws = temp_ws("dup-load");
        let (msg, mut svc) = new_rig();

        // 重名（跨 item）→ 点名 name
        std::fs::write(
            loader::solutions_path(&ws),
            app_core::serde_json::json!([
                {"type": "simple", "name": "foo", "paths": ["/a/1"]},
                {"type": "simple", "name": "foo", "paths": ["/a/2"]}
            ])
            .to_string(),
        )
        .unwrap();
        drive(&mut svc, ask_env(KIND_LOAD, LoadReq { workspace_dir: ws.clone() }));
        match last_reply(&msg) {
            Err(OpError::Load(LoadError::DuplicateName(n))) => assert_eq!(n, "foo"),
            other => panic!("应点名重复 name, 实际: {other:?}"),
        }
        // 失败不带部分树: 树面仍空
        drive(&mut svc, ask_env(KIND_GET_TREE, GetTreeReq));
        assert!(
            last_reply(&msg).unwrap().tree().projects.is_empty(),
            "失败不缓存部分树"
        );

        // 重 path（列表内）→ 点名 path
        std::fs::write(
            loader::solutions_path(&ws),
            app_core::serde_json::json!([{
                "type": "simple",
                "name": "a",
                "paths": ["/a/x", "/a/x"]
            }])
            .to_string(),
        )
        .unwrap();
        drive(&mut svc, ask_env(KIND_LOAD, LoadReq { workspace_dir: ws.clone() }));
        match last_reply(&msg) {
            Err(OpError::Load(LoadError::DuplicatePath(p))) => {
                assert_eq!(p, std::path::Path::new("/a/x"))
            }
            other => panic!("应点名重复 path, 实际: {other:?}"),
        }
    }

    /// change solution-multi-project 4.2 冒烟（脚本化, 记录落
    /// `openspec/changes/solution-multi-project/smoke.md`）：legacy 文件
    /// 载入 → 两 path create → 成员加/删 → **重启**（新 rig 重载）仍等值
    /// 且文件已收敛到新形态（`name` + `paths`）。
    #[test]
    fn smoke_two_path_lifecycle_and_legacy_convergence() {
        use crate::contract::CreateReq;

        let ws = temp_ws("smoke");
        let legacy = make_project(&ws, "legacy");
        let a = make_project(&ws, "alpha");
        let b = make_project(&ws, "beta");
        let c = make_project(&ws, "gamma");
        let d = make_project(&ws, "delta");
        let (msg, mut svc) = new_rig();
        drive(&mut svc, ask_env(KIND_WATCH, ()));

        // 场景 4a: legacy 文件 (单 `path`, 无 `name`) → 载入, name 推导
        std::fs::write(
            loader::solutions_path(&ws),
            app_core::serde_json::json!([{
                "type": "simple",
                "path": legacy.display().to_string(),
                "register_to_asset_manager": false
            }])
            .to_string(),
        )
        .unwrap();
        drive(&mut svc, ask_env(KIND_LOAD, LoadReq { workspace_dir: ws.clone() }));
        let snap = last_reply(&msg).expect("legacy 应可载入");
        assert_eq!(snap.tree().projects.len(), 1, "单 path → 一个 project");
        assert_eq!(snap.solutions[0].name(), "legacy", "name 由首 path 推导");
        assert!(
            !snap.solutions[0].register_to_asset_manager(),
            "显式 false 原样保留"
        );

        // 场景 1: create 一个两 path 的 solution
        drive(
            &mut svc,
            ask_env(
                KIND_ACTION,
                ActionInvoke {
                    node: None,
                    action_id: ACTION_CREATE.to_string(),
                    args: Some(Payload::new(CreateReq {
                        name: "web".into(),
                        paths: vec![a.clone(), b.clone()],
                        register_to_asset_manager: Some(true),
                        git_enabled: Some(true),
                    })),
                },
            ),
        );
        assert!(last_reply(&msg).is_ok(), "两 path create 成功");
        drive(&mut svc, ask_env(KIND_GET_TREE, GetTreeReq));
        assert_eq!(
            last_reply(&msg).unwrap().tree().projects.len(),
            3,
            "1 legacy + 2 新 project"
        );

        // 场景 2: 成员编辑 —— 先加后删 (整表按值)
        drive(
            &mut svc,
            configure_env_paths("web", vec![a.clone(), b.clone(), c.clone()]),
        );
        assert!(last_reply(&msg).is_ok(), "加一行落地");
        drive(&mut svc, ask_env(KIND_GET_TREE, GetTreeReq));
        let roots: Vec<PathBuf> = last_reply(&msg)
            .unwrap()
            .tree()
            .projects
            .iter()
            .map(|p| p.root.clone())
            .collect();
        assert_eq!(roots.len(), 4, "加行 → 4 个 project");

        drive(&mut svc, configure_env_paths("web", vec![a.clone(), d.clone()]));
        assert!(last_reply(&msg).is_ok(), "删两行换一行落地");
        drive(&mut svc, ask_env(KIND_GET_TREE, GetTreeReq));
        let snap = last_reply(&msg).unwrap();
        let web = snap
            .solutions
            .iter()
            .find(|i| i.name() == "web")
            .expect("web 在");
        assert_eq!(web.paths(), [a.as_path(), d.as_path()], "成员 = 留下的两行");
        assert_eq!(
            snap.tree().projects.len(),
            3,
            "1 legacy + 2 web project"
        );

        // 场景 4b: **重启**（新 rig + 重载）→ 等值, 且文件已收敛新形态
        let before = loader::load_items(&ws).expect("落盘可读");
        let text = std::fs::read_to_string(loader::solutions_path(&ws)).unwrap();
        assert!(text.contains("\"name\""), "文件写 name: {text}");
        assert!(text.contains("\"paths\""), "文件写 paths: {text}");
        assert!(
            !text.contains("\"path\":"),
            "不再写单值 path (收敛): {text}"
        );
        assert!(
            text.contains("\"register_to_asset_manager\": false"),
            "legacy 条目的显式 flag 保留: {text}"
        );

        let (msg2, mut svc2) = new_rig();
        drive(&mut svc2, ask_env(KIND_WATCH, ()));
        drive(
            &mut svc2,
            ask_env(KIND_LOAD, LoadReq { workspace_dir: ws.clone() }),
        );
        assert_eq!(
            last_reply(&msg2).expect("重载成功"),
            {
                // 同一份文件的快照: 用第一次 rig 的状态比
                drive(&mut svc, ask_env(KIND_GET_TREE, GetTreeReq));
                last_reply(&msg).expect("旧 rig 快照")
            },
            "重启后快照等值"
        );
        let after = loader::load_items(&ws).expect("重载可读");
        assert_eq!(before, after, "items 等值");
    }

    /// 冒烟辅助: 按 `name` 直接发 configure（整表成员）。
    fn configure_env_paths(name: &str, paths: Vec<PathBuf>) -> Ask {
        use crate::contract::ConfigureReq;
        ask_env(
            KIND_ACTION,
            ActionInvoke {
                node: Some(solution_node_id(name)),
                action_id: ACTION_CONFIGURE.to_string(),
                args: Some(Payload::new(ConfigureReq {
                    register_to_asset_manager: None,
                    git_enabled: None,
                    paths: Some(paths),
                })),
            },
        )
    }

    /// change solution-config-panel 1.4: 一次 invoke 携带两面值 — 两个
    /// flag 一次到位（spec: One request sets both flags）。
    #[test]
    fn configure_one_request_moves_both_flags() {
        use crate::contract::ConfigureReq;

        let ws = temp_ws("config-both");
        let foo = make_project(&ws, "foo");
        let (msg, mut svc) = new_rig();
        drive(&mut svc, ask_env(KIND_LOAD, LoadReq { workspace_dir: ws.clone() }));
        // 双 enabled 创建 → 基线 (true, true)
        drive(&mut svc, create_env(foo.clone()));
        assert!(last_reply(&msg).is_ok(), "create 成功");

        // 一次请求把两个 flag 都翻成 false
        drive(&mut svc, configure_env(
            &foo.clone(),
            ConfigureReq {
                register_to_asset_manager: Some(false),
                git_enabled: Some(false),
                paths: None,
            },
        ));
        let snap = last_reply(&msg).expect("configure 成功");
        let item = &snap.solutions[0];
        assert_eq!(
            (item.register_to_asset_manager(), item.git_enabled()),
            (false, false),
            "一次请求两个 flag 都落地"
        );
        let on_disk = loader::load_items(&ws).expect("落盘可读");
        assert_eq!(
            (
                on_disk[0].register_to_asset_manager(),
                on_disk[0].git_enabled()
            ),
            (false, false),
            "持久化项同样携带两个新值"
        );

        // 省略字段 = 不改: 只给 register, git 保持上一步的 false
        drive(&mut svc, configure_env(
            &foo.clone(),
            ConfigureReq {
                register_to_asset_manager: Some(true),
                git_enabled: None,
                paths: None,
            },
        ));
        let snap = last_reply(&msg).expect("configure 成功");
        let item = &snap.solutions[0];
        assert_eq!(
            (item.register_to_asset_manager(), item.git_enabled()),
            (true, false),
            "省略的 flag 保持原值 (spec: Unspecified flag stays untouched)"
        );
    }

    /// task 4.3 验证: 注册门控两 scenario (spec: Asset registration flag
    /// gates project handoff)。
    #[test]
    fn registration_gate_scenarios() {
        let ws = temp_ws("gate");
        let foo = make_project(&ws, "foo");
        let bar = make_project(&ws, "bar");
        // foo 关注册, bar 开 — 缺省双 true 的反面对照
        std::fs::write(
            loader::solutions_path(&ws),
            app_core::serde_json::json!([
                {"type": "simple", "path": foo, "register_to_asset_manager": false},
                {"type": "simple", "path": bar}
            ])
            .to_string(),
        )
        .unwrap();
        let (msg, mut svc) = new_rig();

        // scenario 1: Disabled solution stays out of the asset tree
        drive(&mut svc, ask_env(KIND_LOAD, LoadReq { workspace_dir: ws.clone() }));
        let snap = last_reply(&msg).unwrap();
        assert_eq!(snap.tree().projects.len(), 2, "全量集含双项目 (solution 自己的 project 集)");
        assert_eq!(snap.handoff().projects.len(), 1, "交树只含注册开启的");
        assert_eq!(snap.handoff().projects[0].name, "bar");

        // scenario 2: Enabling mid-session registers on next handoff (不重启)
        drive(&mut svc, configure_env(
            &foo.clone(),
            ConfigureReq {
                register_to_asset_manager: Some(true),
                git_enabled: None,
                paths: None,
            },
        ));
        let snap = last_reply(&msg).unwrap();
        assert_eq!(snap.handoff().projects.len(), 2, "enable 后下次交树出现 (不重启)");
    }

    /// 测试 setup 同步驱动 git 出口：异步出口 + testkit executor（同步
    /// git 已模块私有，change solution-git-offload D1 的编译期墙）。
    fn git_ok(args: &[&str], cwd: &std::path::Path) -> Result<String, crate::git::GitError> {
        crate::testkit::block_on(crate::git::run_ok_async(args, cwd))
    }

    /// 造一个真实 git 仓项目（simple item path 必须存在且是 git 目录）。
    fn make_git_project(ws: &std::path::Path, name: &str) -> PathBuf {
        let root = make_project(ws, name);
        let g = |args: &[&str]| {
            git_ok(args, &root).unwrap_or_else(|e| panic!("git {args:?}: {e}"))
        };
        g(&["init", "-q"]);
        g(&["config", "user.email", "t@t"]);
        g(&["config", "user.name", "t"]);
        std::fs::write(root.join("f.txt"), "v1").unwrap();
        g(&["add", "f.txt"]);
        g(&["commit", "-q", "-m", "init"]);
        root
    }

    /// pull/push 动作信封：目标在 `node`（project://<root>, 目标单源）。
    fn git_op_env(root: &std::path::Path, action_id: &str) -> Ask {
        ask_env(
            KIND_ACTION,
            ActionInvoke {
                node: Some(crate::contract::project_node_id(root)),
                action_id: action_id.to_string(),
                args: None,
            },
        )
    }

    /// change solution-git-worktree 3.1 + solution-git-offload D2 验证：
    /// 门控三态 —— 干净仓接受 / tracked 脏**接受后由后台门控拒**（完成
    /// 事件 notice, 仓库零改动）/ 非 git 项目拒（同步, 秒判）。
    #[test]
    fn pull_push_gate_three_states() {
        

        let ws = temp_ws("pull-gate"); // 不得与 registration_gate_scenarios 撞名 (同 pid 同目录, 并行互踩)
        let clean = make_git_project(&ws, "clean");
        let dirty = make_git_project(&ws, "dirty");
        let plain = make_project(&ws, "plain"); // 非 git
        std::fs::write(
            loader::solutions_path(&ws),
            app_core::serde_json::json!([
                {"type": "simple", "path": clean},
                {"type": "simple", "path": dirty},
                {"type": "simple", "path": plain}
            ])
            .to_string(),
        )
        .unwrap();
        let (msg, mut svc) = new_rig();
        // 订阅完成事件 (门控拒绝 = notice, 只发订阅者)
        drive(&mut svc, ask_env(KIND_WATCH, ()));
        drive(&mut svc, ask_env(KIND_LOAD, LoadReq { workspace_dir: ws.clone() }));
        assert!(last_reply(&msg).is_ok(), "load 应成功");

        // 态1: 干净 git 仓 → 接受 (Ok 回执; 门控 + 执行在后台)
        drive(&mut svc, git_op_env(&clean, ACTION_PULL));
        assert!(
            last_reply(&msg).is_ok(),
            "干净仓 pull 应被接受: {:?}",
            last_reply(&msg)
        );

        // 态2: tracked 脏 → **秒回 accepted**, 后台门控拒 → 完成事件
        // notice (执行好后再反馈), 且仓库零改动 (门控不碰仓)
        std::fs::write(dirty.join("f.txt"), "v2-uncommitted").unwrap();
        let status_before = git_ok(&["status", "--porcelain"], &dirty).unwrap();
        drive(&mut svc, git_op_env(&dirty, ACTION_PUSH));
        assert!(
            last_reply(&msg).is_ok(),
            "门控后台化 → accepted 先回: {:?}",
            last_reply(&msg)
        );
        msg.drive_spawned(); // 门控 + 执行跑完
        let refusal = msg
            .sent()
            .into_iter()
            .filter(|e| e.kind == KIND_GIT_OP_FINISHED)
            .filter_map(|e| e.downcast::<crate::contract::GitOpFinished>().ok().cloned())
            .find(|d| d.action_id == ACTION_PUSH && d.target == dirty.display().to_string())
            .expect("脏仓应有完成事件");
        assert!(!refusal.ok, "门控拒 → ok=false");
        assert!(
            refusal.detail.contains("未提交"),
            "拒绝文案点名 tracked 改动: {}",
            refusal.detail
        );
        assert_eq!(refusal.statuses.len(), 1, "门判出的仓 → 单条状态");
        assert_eq!(refusal.statuses[0].path, dirty.display().to_string());
        assert_eq!(
            refusal.statuses[0].state,
            RepoState::Dirty,
            "门禁判出的仓 → Dirty 徽标"
        );
        let status_after = git_ok(&["status", "--porcelain"], &dirty).unwrap();
        assert_eq!(status_before, status_after, "拒时仓库必须零改动");

        // 态3: 非 git 项目 → 拒 (同步秒判, 不 spawn)
        drive(&mut svc, git_op_env(&plain, ACTION_PULL));
        match last_reply(&msg) {
            Err(OpError::Git(m)) => assert!(m.contains("不是 git"), "红条点名非 git: {m}"),
            other => panic!("非 git 项目应拒: {other:?}"),
        }

        // 附: node 格式坏 → reject (契约 bug, 与既有归因一致)
        drive(&mut svc, ask_env(
            KIND_ACTION,
            ActionInvoke {
                node: Some("solution://looks-like-solution".into()),
                action_id: ACTION_PULL.to_string(),
                args: None,
            },
        ));
        // reject 不回信封 —— 只要没新增回执即为 reject 路径
        let replies = msg
            .sent()
            .iter()
            .filter(|e| e.kind == KIND_OP_REPLY)
            .count();
        assert_eq!(
            replies, 4,
            "四次回执 (load + 两接受 + 一拒), 第五发应 reject 无回执"
        );
    }

    /// change solution-git-worktree 3.2 验证：接受回执先于完成事件、
    /// 完成事件无 corr（design D1）、失败事件携带 git stderr 摘要。
    #[test]
    fn git_op_replies_accepted_then_finishes_out_of_band() {
        use crate::contract::{GitOpFinished};

        let ws = temp_ws("async-op");
        let repo = make_git_project(&ws, "repo");
        std::fs::write(
            loader::solutions_path(&ws),
            app_core::serde_json::json!([{"type": "simple", "path": repo}]).to_string(),
        )
        .unwrap();
        let (msg, mut svc) = new_rig();

        // watch 握手 —— 完成事件只发订阅者 (同 emit 立场)
        drive(&mut svc, ask_env(KIND_WATCH, ()));
        drive(&mut svc, ask_env(KIND_LOAD, LoadReq { workspace_dir: ws.clone() }));
        assert!(last_reply(&msg).is_ok());
        let replies_before = msg
            .sent()
            .iter()
            .filter(|e| e.kind == KIND_OP_REPLY)
            .count();

        // 无 remote 的仓 push 必失败 (无网络依赖) —— 走失败完成事件
        drive(&mut svc, git_op_env(&repo, ACTION_PUSH));
        // ① 秒回 accepted: handle 返回即有回执, 后台任务未 drive
        let replies_now = msg
            .sent()
            .iter()
            .filter(|e| e.kind == KIND_OP_REPLY)
            .count();
        assert_eq!(
            replies_now,
            replies_before + 1,
            "接受回执必须在 spawn 后台任务 drive 之前同步发出"
        );
        assert!(last_reply(&msg).is_ok(), "双门过 → accepted");
        assert!(
            !msg.sent().iter().any(|e| e.kind == KIND_GIT_OP_FINISHED),
            "完成事件在后台任务 drive 前不得出现"
        );

        // ② drive 后台任务 → 完成事件
        msg.drive_spawned();
        let fin = msg
            .sent()
            .into_iter()
            .find(|e| e.kind == KIND_GIT_OP_FINISHED)
            .expect("应有完成事件");
        assert_eq!(fin.corr, None, "完成事件必须无 corr (design D1, 迟到无害)");
        let done = fin.downcast::<GitOpFinished>().expect("载荷类型");
        assert_eq!(done.action_id, ACTION_PUSH, "按 action_id 回到 notice 链路");
        assert_eq!(done.target, repo.display().to_string());
        assert!(!done.ok, "无 remote 的 push 应失败");
        assert!(
            !done.detail.trim().is_empty(),
            "失败必须携带 git stderr 摘要: {:?}",
            done.detail
        );
        assert_eq!(done.statuses.len(), 1, "门已判 Clean → 回传");
        assert_eq!(
            done.statuses[0].state,
            RepoState::Clean,
            "非冲突失败 → 保持门判的 Clean"
        );

        // ③ 成功事件: pull 在干净无远端仓…同样失败; 用已配 remote 的仓验成功
        //    —— 本地 file:// remote 无网络 (3.3 集成题覆盖拉平, 这里验形状)
        let ws2 = temp_ws("async-ok");
        let remote = ws2.join("remote.git");
        std::fs::create_dir_all(&remote).unwrap();
        git_ok(&["init", "-q", "--bare"], &remote).unwrap();
        let src = ws2.join("src");
        std::fs::create_dir_all(&src).unwrap();
        let g = |args: &[&str]| git_ok(args, &src).unwrap();
        g(&["init", "-q"]);
        g(&["config", "user.email", "t@t"]);
        g(&["config", "user.name", "t"]);
        std::fs::write(src.join("f.txt"), "v1").unwrap();
        g(&["add", "f.txt"]);
        g(&["commit", "-q", "-m", "init"]);
        g(&["remote", "add", "origin", &remote.to_string_lossy()]);
        g(&["push", "-q", "-u", "origin", "HEAD"]);
        std::fs::write(
            loader::solutions_path(&ws2),
            app_core::serde_json::json!([{"type": "simple", "path": src}]).to_string(),
        )
        .unwrap();
        let (msg2, mut svc2) = new_rig();
        drive(&mut svc2, ask_env(KIND_WATCH, ()));
        drive(&mut svc2, ask_env(KIND_LOAD, LoadReq { workspace_dir: ws2.clone() }));
        drive(&mut svc2, git_op_env(&src, ACTION_PULL));
        assert!(last_reply(&msg2).is_ok(), "干净已同步仓 pull 应接受");
        msg2.drive_spawned();
        let fin2 = msg2
            .sent()
            .into_iter()
            .find(|e| e.kind == KIND_GIT_OP_FINISHED)
            .expect("应有完成事件");
        assert_eq!(fin2.corr, None);
        let done2 = fin2.downcast::<GitOpFinished>().unwrap();
        assert!(done2.ok, "已同步仓 pull 成功: {}", done2.detail);
        assert_eq!(done2.detail, "", "成功态 detail 为空");
        assert_eq!(done2.statuses.len(), 1, "执行后的仓 → 回传");
        assert_eq!(done2.statuses[0].state, RepoState::Clean, "成功 → Clean");
    }

    /// change solution-git-worktree 3.3 验证：file:// 本地 remote 集成
    /// （无网络）—— behind → pull 拉平、ahead → push 推上、无 upstream
    /// → 失败完成事件。
    #[test]
    fn file_remote_pull_push_round_trip() {
        use crate::contract::{GitOpFinished};

        let ws = temp_ws("file-remote");
        let remote = ws.join("remote.git");
        std::fs::create_dir_all(&remote).unwrap();
        git_ok(&["init", "-q", "--bare"], &remote).unwrap();
        let remote_url = format!("file://{}", remote.display());

        // 主仓: c1 + push -u origin HEAD
        let repo = ws.join("repo");
        std::fs::create_dir_all(&repo).unwrap();
        let g = |args: &[&str]| {
            git_ok(args, &repo).unwrap_or_else(|e| panic!("git {args:?}: {e}"))
        };
        g(&["init", "-q"]);
        g(&["config", "user.email", "t@t"]);
        g(&["config", "user.name", "t"]);
        std::fs::write(repo.join("f.txt"), "c1").unwrap();
        g(&["add", "f.txt"]);
        g(&["commit", "-q", "-m", "c1"]);
        g(&["remote", "add", "origin", remote_url.as_str()]);
        g(&["push", "-q", "-u", "origin", "HEAD"]);
        let branch = g(&["rev-parse", "--abbrev-ref", "HEAD"]).trim().to_string();
        let c1 = g(&["rev-parse", "HEAD"]).trim().to_string();

        // peer 仓: 推 c2 → 主仓落后 (behind)
        let peer = ws.join("peer");
        git_ok(&["clone", "-q", remote_url.as_str(), &peer.to_string_lossy()], &ws)
            .expect("clone 应成功");
        let pg = |args: &[&str]| {
            git_ok(args, &peer).unwrap_or_else(|e| panic!("peer git {args:?}: {e}"))
        };
        pg(&["config", "user.email", "t@t"]);
        pg(&["config", "user.name", "t"]);
        std::fs::write(peer.join("f.txt"), "c2").unwrap();
        pg(&["add", "f.txt"]);
        pg(&["commit", "-q", "-m", "c2"]);
        pg(&["push", "-q"]);
        let c2 = pg(&["rev-parse", "HEAD"]).trim().to_string();
        assert_ne!(c1, c2);

        std::fs::write(
            loader::solutions_path(&ws),
            app_core::serde_json::json!([{"type": "simple", "path": repo}]).to_string(),
        )
        .unwrap();
        let (msg, mut svc) = new_rig();
        drive(&mut svc, ask_env(KIND_WATCH, ()));
        drive(&mut svc, ask_env(KIND_LOAD, LoadReq { workspace_dir: ws.clone() }));
        assert!(last_reply(&msg).is_ok());

        /// 取最新一条完成事件。
        fn last_fin(msg: &MsgLog) -> GitOpFinished {
            msg.sent()
                .into_iter()
                .rev()
                .find(|e| e.kind == KIND_GIT_OP_FINISHED)
                .expect("应有完成事件")
                .downcast::<GitOpFinished>()
                .expect("载荷类型")
                .clone()
        }

        // phase A: behind → pull 拉平
        drive(&mut svc, git_op_env(&repo, ACTION_PULL));
        assert!(last_reply(&msg).is_ok(), "落后仓 pull 应接受");
        msg.drive_spawned();
        let a = last_fin(&msg);
        assert!(a.ok, "pull 应成功: {}", a.detail);
        let head = g(&["rev-parse", "HEAD"]).trim().to_string();
        assert_eq!(head, c2, "pull 后主仓应拉平到远端 tip");

        // phase B: ahead → push 推上
        std::fs::write(repo.join("f.txt"), "c3").unwrap();
        g(&["add", "f.txt"]);
        g(&["commit", "-q", "-m", "c3"]);
        let c3 = g(&["rev-parse", "HEAD"]).trim().to_string();
        drive(&mut svc, git_op_env(&repo, ACTION_PUSH));
        assert!(last_reply(&msg).is_ok(), "领先仓 push 应接受");
        msg.drive_spawned();
        let b = last_fin(&msg);
        assert!(b.ok, "push 应成功: {}", b.detail);
        let remote_tip = git_ok(
            &["-C", &remote.to_string_lossy(), "rev-parse", &format!("refs/heads/{branch}")],
            &ws,
        )
        .unwrap()
        .trim()
        .to_string();
        assert_eq!(remote_tip, c3, "push 后远端应到新 tip");

        // phase C: 无 upstream → 失败完成事件 (带 git 原话)
        g(&["checkout", "-q", "-b", "no-upstream"]);
        drive(&mut svc, git_op_env(&repo, ACTION_PUSH));
        assert!(last_reply(&msg).is_ok(), "门只管 is_git+clean, 接受");
        msg.drive_spawned();
        let c = last_fin(&msg);
        assert!(!c.ok, "无 upstream push 应失败");
        assert_eq!(c.action_id, ACTION_PUSH);
        assert!(
            !c.detail.trim().is_empty(),
            "失败必须携带 git stderr: {:?}",
            c.detail
        );
    }

    /// worktree 动作信封：create 目标 = `project://<root>` + typed args；
    /// delete 目标 = worktree 裸路径（solution-overview D2）。
    fn create_wt_env(root: &std::path::Path, name: &str) -> Ask {
        ask_env(
            KIND_ACTION,
            ActionInvoke {
                node: Some(crate::contract::project_node_id(root)),
                action_id: crate::contract::ACTION_CREATE_WORKTREE.to_string(),
                args: Some(Payload::new(crate::contract::CreateWorktreeReq {
                    name: name.to_string(),
                })),
            },
        )
    }

    fn delete_wt_env(path: &std::path::Path) -> Ask {
        ask_env(
            KIND_ACTION,
            ActionInvoke {
                node: Some(path.display().to_string()),
                action_id: crate::contract::ACTION_DELETE_WORKTREE.to_string(),
                args: None,
            },
        )
    }

    /// 裸路径节点 + 任意动作 id（sync 双向共用）。
    fn wt_node_env(path: &std::path::Path, action_id: &str) -> Ask {
        ask_env(
            KIND_ACTION,
            ActionInvoke {
                node: Some(path.display().to_string()),
                action_id: action_id.to_string(),
                args: None,
            },
        )
    }

    /// 从快照里取某 project 的 worktree 层。
    fn wt_layer(snap: &TreeSnapshot, root: &std::path::Path) -> Vec<WorktreeNode> {
        snap.hierarchy
            .iter()
            .flat_map(|s| s.projects.iter())
            .find(|p| p.desc.root == root)
            .map(|p| p.worktrees.to_vec())
            .unwrap_or_else(|| panic!("快照里应有 project {}", root.display()))
    }

    /// change solution-git-sync (task 3.2): `worktree.sync_from_project`
    /// 四例 —— 干净合并成功（statuses=Clean、detail 含 merge 摘要）/
    /// 脏拒绝（statuses=Dirty、仓库零改动）/ 冲突（detail 列文件 +
    /// Conflict）/ 幽灵·非 git 路径拒绝（statuses 空）。
    #[test]
    fn worktree_sync_from_project_four_cases() {
        

        let ws = temp_ws("wt-sync-from");
        let repo = make_git_project(&ws, "repo");
        std::fs::write(
            loader::solutions_path(&ws),
            app_core::serde_json::json!([{"type": "simple", "path": repo}]).to_string(),
        )
        .unwrap();
        let (msg, mut svc) = new_rig();
        drive(&mut svc, ask_env(KIND_WATCH, ()));
        drive(
            &mut svc,
            ask_env(
                KIND_LOAD,
                LoadReq {
                    workspace_dir: ws.clone(),
                },
            ),
        );
        assert!(last_reply(&msg).is_ok(), "load 应成功");

        // worktree 登记（走 create 动作 → TreeChanged 取层）
        drive(&mut svc, create_wt_env(&repo, "feat"));
        drive_bg(&mut svc, &msg, 12);
        let snap = last_tree_changed(&msg);
        let wt_path = wt_layer(&snap, &repo)[0].path.clone();
        let sync = || wt_node_env(&wt_path, ACTION_SYNC_WORKTREE_FROM_PROJECT);

        // 两侧分叉: wt 加 g.txt, project 加 h.txt（不同文件 → 合并无冲突）
        std::fs::write(wt_path.join("g.txt"), "g").unwrap();
        git_ok(&["add", "g.txt"], &wt_path).unwrap();
        git_ok(&["commit", "-q", "-m", "wt-g"], &wt_path).unwrap();
        std::fs::write(repo.join("h.txt"), "h").unwrap();
        git_ok(&["add", "h.txt"], &repo).unwrap();
        git_ok(&["commit", "-q", "-m", "proj-h"], &repo).unwrap();

        // 场景A: 干净合并成功
        drive(&mut svc, sync());
        assert!(last_reply(&msg).is_ok(), "accepted 先回");
        drive_bg(&mut svc, &msg, 12);
        let done = find_fin(
            &msg,
            ACTION_SYNC_WORKTREE_FROM_PROJECT,
            &wt_path.display().to_string(),
        );
        assert!(done.ok, "干净合并应成功: {}", done.detail);
        assert!(
            done.detail.contains("Merge made") || done.detail.contains("Fast-forward"),
            "成功 detail 应带 merge 摘要: {}",
            done.detail
        );
        assert_eq!(done.statuses.len(), 1, "D1 只检视 worktree");
        assert_eq!(done.statuses[0].path, wt_path.display().to_string());
        assert_eq!(
            done.statuses[0].state,
            RepoState::Clean,
            "成功 → 徽标 Clean"
        );

        // 场景B: tracked 脏 → 拒, statuses=Dirty, 仓库零改动
        std::fs::write(wt_path.join("f.txt"), "dirty-uncommitted").unwrap();
        let before = git_ok(&["status", "--porcelain"], &wt_path).unwrap();
        drive(&mut svc, sync());
        assert!(last_reply(&msg).is_ok(), "门控后台化 → accepted 先回");
        drive_bg(&mut svc, &msg, 12);
        let refusal = find_fin(
            &msg,
            ACTION_SYNC_WORKTREE_FROM_PROJECT,
            &wt_path.display().to_string(),
        );
        assert!(!refusal.ok, "脏树应被拒");
        assert!(refusal.detail.contains("未提交"), "{}", refusal.detail);
        assert_eq!(refusal.statuses.len(), 1);
        assert_eq!(
            refusal.statuses[0].state,
            RepoState::Dirty,
            "拒 → 徽标 Dirty"
        );
        let after = git_ok(&["status", "--porcelain"], &wt_path).unwrap();
        assert_eq!(before, after, "拒时仓库必须零改动");
        git_ok(&["checkout", "--", "f.txt"], &wt_path).unwrap(); // 复位

        // 场景C: 双侧改 f.txt → 冲突, detail 列文件 + Conflict
        std::fs::write(wt_path.join("f.txt"), "wt-side").unwrap();
        git_ok(&["add", "f.txt"], &wt_path).unwrap();
        git_ok(&["commit", "-q", "-m", "wt-f"], &wt_path).unwrap();
        std::fs::write(repo.join("f.txt"), "proj-side").unwrap();
        git_ok(&["add", "f.txt"], &repo).unwrap();
        git_ok(&["commit", "-q", "-m", "proj-f"], &repo).unwrap();
        drive(&mut svc, sync());
        drive_bg(&mut svc, &msg, 12);
        let conflict = find_fin(
            &msg,
            ACTION_SYNC_WORKTREE_FROM_PROJECT,
            &wt_path.display().to_string(),
        );
        assert!(!conflict.ok, "冲突必须报失败");
        assert!(conflict.detail.contains("合并冲突"), "{}", conflict.detail);
        assert!(
            conflict.detail.contains("f.txt"),
            "冲突详情应列文件: {}",
            conflict.detail
        );
        assert_eq!(conflict.statuses.len(), 1);
        assert_eq!(
            conflict.statuses[0].state,
            RepoState::Conflict,
            "冲突 → 徽标 Conflict（非 Dirty）"
        );
        let mid = git_ok(&["status", "--porcelain"], &wt_path).unwrap();
        assert!(!mid.trim().is_empty(), "冲突后仓处未完成合并态");
        git_ok(&["merge", "--abort"], &wt_path).unwrap();

        // 场景D: 幽灵路径（含非 git/关了 git 管理 → 属主找不到）→ 拒
        let ghost = ws.join("ghost-wt");
        drive(
            &mut svc,
            wt_node_env(&ghost, ACTION_SYNC_WORKTREE_FROM_PROJECT),
        );
        assert!(last_reply(&msg).is_ok(), "幽灵也先 accepted");
        drive_bg(&mut svc, &msg, 12);
        let gone = find_fin(
            &msg,
            ACTION_SYNC_WORKTREE_FROM_PROJECT,
            &ghost.display().to_string(),
        );
        assert!(!gone.ok, "幽灵路径应拒");
        assert!(gone.detail.contains("no such worktree"), "{}", gone.detail);
        assert!(gone.statuses.is_empty(), "未检视任何仓 → 状态空");
    }

    /// change solution-git-sync (task 3.3): `project.sync_from_worktree`
    /// 五例 —— equal 无操作 / project 脏拒（单仓 Dirty）/ wt 脏拒
    /// （project Clean + wt Dirty）/ 落后指回 D1 / ahead 快进成功
    /// （ff + 两仓 Clean + project HEAD 跟上 wt HEAD）。
    #[test]
    fn project_sync_from_worktree_five_cases() {
        

        let ws = temp_ws("proj-sync-from");
        let repo = make_git_project(&ws, "repo");
        std::fs::write(
            loader::solutions_path(&ws),
            app_core::serde_json::json!([{"type": "simple", "path": repo}]).to_string(),
        )
        .unwrap();
        let (msg, mut svc) = new_rig();
        drive(&mut svc, ask_env(KIND_WATCH, ()));
        drive(
            &mut svc,
            ask_env(
                KIND_LOAD,
                LoadReq {
                    workspace_dir: ws.clone(),
                },
            ),
        );
        assert!(last_reply(&msg).is_ok(), "load 应成功");
        drive(&mut svc, create_wt_env(&repo, "feat"));
        drive_bg(&mut svc, &msg, 13);
        let snap = last_tree_changed(&msg);
        let wt_path = wt_layer(&snap, &repo)[0].path.clone();
        let sync = || wt_node_env(&wt_path, ACTION_SYNC_PROJECT_FROM_WORKTREE);
        let find = || {
            find_fin(
                &msg,
                ACTION_SYNC_PROJECT_FROM_WORKTREE,
                &repo.display().to_string(),
            )
        };
        let clean_both = |fin: &crate::contract::GitOpFinished, who: &str| {
            assert_eq!(fin.statuses.len(), 2, "{who}: 两仓状态都应回传");
            for want in [repo.display().to_string(), wt_path.display().to_string()] {
                let st = fin
                    .statuses
                    .iter()
                    .find(|s| s.path == want)
                    .unwrap_or_else(|| panic!("{who}: 缺 {want} 的状态"));
                assert_eq!(st.state, RepoState::Clean, "{who}: {want} 应 Clean");
            }
        };

        // 场景1: equal（两侧同 HEAD）→ 无操作拒, 两仓 Clean
        drive(&mut svc, sync());
        assert!(last_reply(&msg).is_ok(), "accepted 先回");
        drive_bg(&mut svc, &msg, 13);
        let fin = find();
        assert!(!fin.ok, "equal 应拒");
        assert!(fin.detail.contains("无可同步"), "{}", fin.detail);
        clean_both(&fin, "equal");

        // 场景2: project 脏 → 单仓 Dirty, 零改动
        std::fs::write(repo.join("f.txt"), "dirty-proj").unwrap();
        let before = git_ok(&["status", "--porcelain"], &repo).unwrap();
        drive(&mut svc, sync());
        drive_bg(&mut svc, &msg, 13);
        let fin = find();
        assert!(!fin.ok, "project 脏应拒");
        assert!(fin.detail.contains("未提交"), "{}", fin.detail);
        assert_eq!(fin.statuses.len(), 1, "门1只检视了 project");
        assert_eq!(fin.statuses[0].path, repo.display().to_string());
        assert_eq!(fin.statuses[0].state, RepoState::Dirty);
        assert_eq!(
            before,
            git_ok(&["status", "--porcelain"], &repo).unwrap(),
            "拒时仓库零改动"
        );
        git_ok(&["checkout", "--", "f.txt"], &repo).unwrap();

        // 场景3: wt 脏 → project Clean + wt Dirty
        std::fs::write(wt_path.join("f.txt"), "dirty-wt").unwrap();
        drive(&mut svc, sync());
        drive_bg(&mut svc, &msg, 13);
        let fin = find();
        assert!(!fin.ok, "wt 脏应拒");
        assert!(fin.detail.contains("未提交"), "{}", fin.detail);
        assert_eq!(fin.statuses.len(), 2, "门1过 (project Clean), 门2拒");
        let wt_st = fin
            .statuses
            .iter()
            .find(|s| s.path == wt_path.display().to_string())
            .expect("wt 状态在场");
        assert_eq!(wt_st.state, RepoState::Dirty, "wt → Dirty");
        let repo_st = fin
            .statuses
            .iter()
            .find(|s| s.path == repo.display().to_string())
            .expect("project 状态在场");
        assert_eq!(repo_st.state, RepoState::Clean, "project 门已过 → Clean");
        git_ok(&["checkout", "--", "f.txt"], &wt_path).unwrap();

        // 场景4: 落后（project 前进）→ 不含 → 指回 worktree 侧同步
        std::fs::write(repo.join("f.txt"), "proj-adv").unwrap();
        git_ok(&["add", "f.txt"], &repo).unwrap();
        git_ok(&["commit", "-q", "-m", "proj-adv"], &repo).unwrap();
        drive(&mut svc, sync());
        drive_bg(&mut svc, &msg, 13);
        let fin = find();
        assert!(!fin.ok, "落后应拒");
        assert!(
            fin.detail.contains("先在 worktree 同步 Project 代码"),
            "拒绝文案指回 D1: {}",
            fin.detail
        );
        clean_both(&fin, "behind");

        // 用 D1 把 wt 补齐（ff 到 project HEAD）, 再给 wt 一个新提交 → ahead
        drive(
            &mut svc,
            wt_node_env(&wt_path, ACTION_SYNC_WORKTREE_FROM_PROJECT),
        );
        drive_bg(&mut svc, &msg, 13);
        let d1 = find_fin(
            &msg,
            ACTION_SYNC_WORKTREE_FROM_PROJECT,
            &wt_path.display().to_string(),
        );
        assert!(d1.ok, "D1 应把落后补齐: {}", d1.detail);
        std::fs::write(wt_path.join("extra.txt"), "x").unwrap();
        git_ok(&["add", "extra.txt"], &wt_path).unwrap();
        git_ok(&["commit", "-q", "-m", "wt-extra"], &wt_path).unwrap();
        let w_head = crate::testkit::block_on(crate::git::head_sha(&wt_path)).unwrap();

        // 场景5: ahead → ff 成功, project HEAD 跟上 wt HEAD
        drive(&mut svc, sync());
        drive_bg(&mut svc, &msg, 13);
        let fin = find();
        assert!(fin.ok, "ahead 应成功: {}", fin.detail);
        assert!(fin.detail.contains("Fast-forward"), "{}", fin.detail);
        clean_both(&fin, "ahead");
        let r_head = crate::testkit::block_on(crate::git::head_sha(&repo)).unwrap();
        assert_eq!(r_head, w_head, "project 应快进到 wt 的 HEAD");
    }

    /// 跑后台任务, 并把**回投自己**的完成事件驱动回 handle
    /// (create/delete 的落地在 handle: TreeChanged + 转发订阅者 ——
    /// 模拟 driver 收信)。只驱动本次新增的信封 (mark 起点), 避免重复
    /// 落地旧事件。
    fn drive_bg(rig: &mut Rig, msg: &MsgLog, _self_id: u64) {
        msg.drive_spawned();
        let unfed: Vec<GitOpFinished> = {
            let mut u = rig.sh.unfed.lock().expect("unfed poisoned");
            u.drain(..).collect()
        };
        for d in unfed {
            block_on(rig.svc.on_git_op_done(d));
        }
    }

    /// 最后一条 TreeChanged 的快照 (层级真变的落地载体)。
    fn last_tree_changed(msg: &MsgLog) -> TreeSnapshot {
        msg.sent()
            .into_iter()
            .rev()
            .find(|e| e.kind == KIND_TREE_CHANGED)
            .expect("应有 TreeChanged")
            .downcast::<crate::contract::TreeChanged>()
            .expect("TreeChanged 载荷")
            .0
            .clone()
    }

    /// 按 action_id + target 取完成事件 (载荷克隆; watcher 转发与回投
    /// 自己的原件同载荷, 任取其一)。
    fn find_fin(msg: &MsgLog, action_id: &str, target: &str) -> crate::contract::GitOpFinished {
        // 取**最后**一条匹配: 同 target 先拒后成时, 成功在后
        msg.sent()
            .into_iter()
            .filter(|e| e.kind == KIND_GIT_OP_FINISHED)
            .filter_map(|e| e.downcast::<crate::contract::GitOpFinished>().ok().cloned())
            .collect::<Vec<_>>()
            .into_iter()
            .rev()
            .find(|d| d.action_id == action_id && d.target == target)
            .unwrap_or_else(|| panic!("应有完成事件 {action_id} / {target}"))
    }

    /// change solution-git-worktree 4.1 验证：create 后快照见第三层、
    /// 目录落在 `.balabala.worktrees` 下、非 git 项目拒。
    #[test]
    fn create_worktree_lands_in_workspace_and_snapshot() {
        

        let ws = temp_ws("wt-create");
        let git_p = make_git_project(&ws, "gitproj");
        let plain = make_project(&ws, "plain");
        std::fs::write(
            loader::solutions_path(&ws),
            app_core::serde_json::json!([
                {"type": "simple", "path": git_p},
                {"type": "simple", "path": plain}
            ])
            .to_string(),
        )
        .unwrap();
        let (msg, mut svc) = new_rig();
        drive(&mut svc, ask_env(KIND_WATCH, ()));
        drive(&mut svc, ask_env(KIND_LOAD, LoadReq { workspace_dir: ws.clone() }));
        let snap = last_reply(&msg).unwrap();
        assert!(wt_layer(&snap, &git_p).is_empty(), "初始无 worktree");
        let tells_before = msg
            .sent()
            .iter()
            .filter(|e| e.kind == KIND_TREE_CHANGED)
            .count();

        // 建 (真异步): 秒回 accepted = 操作前快照, 层级未变
        drive(&mut svc, create_wt_env(&git_p, "feature-x"));
        let snap = last_reply(&msg).expect("create 应 accepted");
        assert!(
            wt_layer(&snap, &git_p).is_empty(),
            "accepted 是操作前快照 (层级真变由后续 TreeChanged 送达)"
        );

        // 后台 add 跑完 + 回投落地 → TreeChanged 带新层级
        drive_bg(&mut svc, &msg, 10);
        let snap = last_tree_changed(&msg);
        let layer = wt_layer(&snap, &git_p);
        assert_eq!(layer.len(), 1, "TreeChanged 快照应见第三层");
        assert_eq!(layer[0].branch.as_deref(), Some("feature-x"));
        assert_eq!(layer[0].actions[0].id, crate::contract::ACTION_DELETE_WORKTREE);
        // 目录落 workspace/.balabala.worktrees 下 (design D4 点前缀)
        let dest = ws.join(crate::contract::WORKTREES_DIR).join("feature-x");
        assert!(dest.is_dir(), "目录应落 {:?}", dest);
        assert!(dest.join(".git").exists(), "应是 worktree 检出 (.git 文件)");
        // 层级真变 → TreeChanged 已发
        let tells_after = msg
            .sent()
            .iter()
            .filter(|e| e.kind == KIND_TREE_CHANGED)
            .count();
        assert!(tells_after > tells_before, "create 成功应发 TreeChanged");

        // 非 git 项目拒 (廉价校验留 handle 秒拒), 零副作用
        drive(&mut svc, create_wt_env(&plain, "nope"));
        match last_reply(&msg) {
            Err(OpError::Git(m)) => assert!(m.contains("不是 git"), "{m}"),
            other => panic!("非 git 项目应拒: {other:?}"),
        }
        assert!(
            !ws.join(crate::contract::WORKTREES_DIR).join("nope").exists(),
            "拒时不得落盘"
        );

        // 目录名消毒穿透: `feature/y` → `feature-y` (design D4)
        drive(&mut svc, create_wt_env(&git_p, "feature/y"));
        assert!(last_reply(&msg).is_ok(), "斜杠名应 accepted");
        drive_bg(&mut svc, &msg, 10);
        assert!(
            ws.join(crate::contract::WORKTREES_DIR).join("feature-y").is_dir(),
            "斜杠折叠落盘"
        );
        // 消毒后不可穿越: `..` 名直接拒 (纯 CPU 消毒留 handle 秒拒),
        // 不逃出 worktrees 目录
        drive(&mut svc, create_wt_env(&git_p, ".."));
        assert!(matches!(last_reply(&msg), Err(OpError::Git(_))), "`..` 应拒");
    }

    /// fix-worktree-badge-canonical-path 1.2: create 完成事件回传的徽标
    /// path 必须与 git 枚举出的行路径同口径 —— 工作区经 symlink 别名绑定
    /// 时 (macOS /var、自建软链), 两形态不等则新行徽标键对不上行, 恒灰。
    /// unix-only: 需要真 symlink 制造两形态差异 (Windows 无此形态,
    /// `\\?\\` 前缀由 strip_verbatim_prefix 单测覆盖)。
    #[cfg(unix)]
    #[test]
    fn create_worktree_badge_path_matches_git_enumeration_via_symlink() {
        

        let real = temp_ws("wt-sym");
        let git_p = make_git_project(&real, "gitproj");
        std::fs::write(
            loader::solutions_path(&real),
            app_core::serde_json::json!([{"type": "simple", "path": git_p}]).to_string(),
        )
        .unwrap();

        // symlink 别名: load 绑定走别名, git 枚举返回实体路径
        let link = real.with_file_name(format!(
            "{}-link",
            real.file_name().unwrap().to_string_lossy()
        ));
        let _ = std::fs::remove_file(&link);
        std::os::unix::fs::symlink(&real, &link).unwrap();

        let (msg, mut svc) = new_rig();
        drive(&mut svc, ask_env(KIND_WATCH, ()));
        drive(
            &mut svc,
            ask_env(KIND_LOAD, LoadReq {
                workspace_dir: link.clone(),
            }),
        );
        assert!(last_reply(&msg).is_ok(), "经 symlink 别名 load 成功");

        drive(&mut svc, create_wt_env(&git_p, "symwt"));
        assert!(last_reply(&msg).is_ok(), "create 应 accepted");
        drive_bg(&mut svc, &msg, 10);

        // git 枚举口径: TreeChanged 快照里的行路径
        let snap = last_tree_changed(&msg);
        let layer = wt_layer(&snap, &git_p);
        assert_eq!(layer.len(), 1, "行应在快照");
        let row = layer[0].path.display().to_string();

        // 徽标口径: 完成事件 statuses[].path
        let fin = msg
            .sent()
            .into_iter()
            .filter(|e| e.kind == KIND_GIT_OP_FINISHED)
            .filter_map(|e| e.downcast::<crate::contract::GitOpFinished>().ok().cloned())
            .find(|d| d.action_id == crate::contract::ACTION_CREATE_WORKTREE)
            .expect("create 完成事件");
        assert_eq!(fin.statuses.len(), 1, "create 成功 → 单条状态");
        assert_eq!(
            fin.statuses[0].path, row,
            "徽标 path 必须与 git 枚举行同口径 (否则新行徽标恒灰)"
        );
    }

    /// change solution-git-worktree 4.2 验证：脏树被 git 拒且目录原封、
    /// 干净树删净、快照不再列出。
    #[test]
    fn delete_worktree_gated_by_git_then_removes() {
        

        let ws = temp_ws("wt-delete");
        let repo = make_git_project(&ws, "repo");
        std::fs::write(
            loader::solutions_path(&ws),
            app_core::serde_json::json!([{"type": "simple", "path": repo}]).to_string(),
        )
        .unwrap();
        let (msg, mut svc) = new_rig();
        drive(&mut svc, ask_env(KIND_WATCH, ()));
        drive(&mut svc, ask_env(KIND_LOAD, LoadReq { workspace_dir: ws.clone() }));
        drive(&mut svc, create_wt_env(&repo, "doomed"));
        drive_bg(&mut svc, &msg, 11); // create 落地 → TreeChanged 带新层级
        let snap = last_tree_changed(&msg);
        let wt_path = wt_layer(&snap, &repo)[0].path.clone();
        assert!(wt_path.is_dir());
        // create 成功 → 新 worktree 状态回传（新建即净 → Clean 徽标）。
        // 按 action_id 取: create 的 target 是 parent.join 拼的 (Windows
        // 反斜杠), 快照行路径来自 git porcelain (正斜杠), 字符串不相等
        let made = msg
            .sent()
            .into_iter()
            .filter(|e| e.kind == KIND_GIT_OP_FINISHED)
            .filter_map(|e| e.downcast::<crate::contract::GitOpFinished>().ok().cloned())
            .find(|d| d.action_id == crate::contract::ACTION_CREATE_WORKTREE)
            .expect("应有 create 完成事件");
        assert!(made.ok, "create 应成功: {}", made.detail);
        assert_eq!(made.statuses.len(), 1, "新 worktree → 单条状态");
        assert_eq!(made.statuses[0].state, RepoState::Clean, "新建即净");

        // 脏树 → git 拒: 秒回 accepted, 后台 git 原话走完成事件 notice,
        // 目录原封, 不发 TreeChanged
        let tells_before = msg
            .sent()
            .iter()
            .filter(|e| e.kind == KIND_TREE_CHANGED)
            .count();
        std::fs::write(wt_path.join("dirty.txt"), "x").unwrap();
        drive(&mut svc, delete_wt_env(&wt_path));
        assert!(last_reply(&msg).is_ok(), "门控后台化 → accepted 先回");
        drive_bg(&mut svc, &msg, 11);
        let refusal = find_fin(
            &msg,
            crate::contract::ACTION_DELETE_WORKTREE,
            &wt_path.display().to_string(),
        );
        assert!(!refusal.ok, "脏树应被 git 拒");
        assert!(
            refusal.detail.contains("modified or untracked"),
            "git 判例原话应直达: {}",
            refusal.detail
        );
        assert!(
            refusal.statuses.is_empty(),
            "git 删除门不重推导（untracked 口径不一致）→ 不回传状态"
        );
        assert!(wt_path.is_dir(), "被拒后目录必须原封");
        let tells_mid = msg
            .sent()
            .iter()
            .filter(|e| e.kind == KIND_TREE_CHANGED)
            .count();
        assert_eq!(tells_mid, tells_before, "拒时不发 TreeChanged");

        // 干净 → 删净 + TreeChanged 快照不再列出
        std::fs::remove_file(wt_path.join("dirty.txt")).unwrap();
        drive(&mut svc, delete_wt_env(&wt_path));
        assert!(last_reply(&msg).is_ok(), "干净树应 accepted");
        drive_bg(&mut svc, &msg, 11);
        let done = find_fin(
            &msg,
            crate::contract::ACTION_DELETE_WORKTREE,
            &wt_path.display().to_string(),
        );
        assert!(done.ok, "干净树应删净: {}", done.detail);
        assert!(done.statuses.is_empty(), "仓已删 → 无状态回传");
        let snap = last_tree_changed(&msg);
        assert!(wt_layer(&snap, &repo).is_empty(), "快照不再列出");
        assert!(!wt_path.exists(), "目录删净");
        let tells_after = msg
            .sent()
            .iter()
            .filter(|e| e.kind == KIND_TREE_CHANGED)
            .count();
        assert!(tells_after > tells_mid, "删除成功应发 TreeChanged");

        // 不存在的 worktree → accepted 后台拒, 结构化原因走完成事件
        let ghost = ws.join("ghost");
        drive(&mut svc, delete_wt_env(&ghost));
        assert!(last_reply(&msg).is_ok(), "幽灵路径也先 accepted");
        drive_bg(&mut svc, &msg, 11);
        let gone = find_fin(
            &msg,
            crate::contract::ACTION_DELETE_WORKTREE,
            &ghost.display().to_string(),
        );
        assert!(!gone.ok);
        assert!(
            gone.detail.contains("no such worktree"),
            "结构化原因: {}",
            gone.detail
        );
        assert!(gone.statuses.is_empty(), "未检视任何仓 → 状态空");
    }

    /// change solution-git-offload 4.1 验证：git 子进程**不在**驱动
    /// `handle` 的线程上执行 —— 门闩卡住 `git worktree list` 入口, 分别
    /// 记录 ① 驱动线程 ② 实际执行 git 的线程, 两者必须不同（asset-
    /// service `offload_tests` 同款判据; 看门狗 3s 自动放行防挂死）。
    #[test]
    fn offload_git_subprocess_runs_off_the_driver_thread() {
        use std::time::Duration;
        // 门闩全局单例 —— 与 solution-git-sync 5.2 的出口离载测试串行
        let _probe_guard = crate::git::probe::exclusive();

        let ws = temp_ws("offload");
        let repo = make_git_project(&ws, "repo");
        std::fs::write(
            loader::solutions_path(&ws),
            app_core::serde_json::json!([{"type": "simple", "path": repo}]).to_string(),
        )
        .unwrap();
        let (msg, mut svc) = new_rig();
        drive(&mut svc, ask_env(KIND_LOAD, LoadReq { workspace_dir: ws.clone() }));
        assert!(last_reply(&msg).is_ok(), "load 应成功");
        let replies_before = msg
            .sent()
            .iter()
            .filter(|e| e.kind == KIND_OP_REPLY)
            .count();

        // 上闩 → 在独立线程上驱动 get_tree（该线程扮演 driver 角色）
        crate::git::probe::arm(&repo);
        let driver = std::thread::spawn(move || {
            let tid = std::thread::current().id();
            drive(&mut svc, ask_env(KIND_GET_TREE, GetTreeReq));
            tid
        });

        // 命中线程 = 实际跑 git 的线程（正确实现 = 阻塞池线程）
        let git_thread = crate::git::probe::wait_hit(Duration::from_secs(3))
            .expect("git 子进程应在门闩处命中");
        crate::git::probe::release();
        let driver_thread = driver.join().expect("drive 应完成");
        assert_ne!(
            git_thread, driver_thread,
            "git 子进程不得在驱动 handle 的线程上执行"
        );
        // 离载不改语义: get_tree 回执照常到达
        let replies_after = msg
            .sent()
            .iter()
            .filter(|e| e.kind == KIND_OP_REPLY)
            .count();
        assert_eq!(
            replies_after,
            replies_before + 1,
            "get_tree 回执应到达"
        );
    }

    /// change solution-git-worktree 4.3 验证：列表真源 = git 元数据 ——
    /// 应用**外**注册的 worktree 也出现在其 project 下。
    #[test]
    fn snapshot_lists_worktrees_registered_outside_the_app() {
        let ws = temp_ws("wt-external");
        let repo = make_git_project(&ws, "repo");
        std::fs::write(
            loader::solutions_path(&ws),
            app_core::serde_json::json!([{"type": "simple", "path": repo}]).to_string(),
        )
        .unwrap();
        // 应用外: 直接用 git 命令注册 (绕过服务)
        let ext_parent = ws.join(crate::contract::WORKTREES_DIR);
        std::fs::create_dir_all(&ext_parent).unwrap();
        crate::testkit::block_on(crate::git::worktree::add_async(
            &repo,
            &ext_parent,
            "external-one",
        ))
        .expect("应用外注册应成功");

        let (msg, mut svc) = new_rig();
        drive(&mut svc, ask_env(KIND_LOAD, LoadReq { workspace_dir: ws.clone() }));
        let snap = last_reply(&msg).expect("load 应成功");
        let layer = wt_layer(&snap, &repo);
        assert_eq!(layer.len(), 1, "应用外注册的 worktree 应见");
        assert_eq!(layer[0].branch.as_deref(), Some("external-one"));
        // GetTree 同源 (真源在 git, 不在服务缓存)
        drive(&mut svc, ask_env(KIND_GET_TREE, GetTreeReq));
        let snap2 = last_reply(&msg).unwrap();
        assert_eq!(wt_layer(&snap2, &repo), layer, "GetTree 与 Load 同源");
    }

    /// spec ADDED "Marker failure aborts the same operation" —— probe 臂
    /// ①: marker 缺失。单 ask 内 probe 判死, 文案逐字 (旧 `probe_open`),
    /// 不留部分树 (get_tree 照旧空)。
    #[test]
    fn open_marker_missing_fails_without_partial_tree() {
        let dir = std::env::temp_dir().join(format!(
            "sol-svc-no-marker-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let (msg, mut rig) = new_rig();
        drive(
            &mut rig,
            ask_env(
                KIND_LOAD,
                LoadReq {
                    workspace_dir: dir.clone(),
                },
            ),
        );
        assert!(
            matches!(
                last_reply(&msg),
                Err(OpError::Persist(m)) if m.contains("has no workspace marker")
            ),
            "marker 缺失 → probe 文案逐字, 实际: {:?}",
            last_reply(&msg)
        );
        drive(&mut rig, ask_env(KIND_GET_TREE, GetTreeReq));
        assert_eq!(
            last_reply(&msg),
            Ok(TreeSnapshot::default()),
            "失败的 open 不留部分树"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// probe 臂 ②: marker 损坏 (坏 JSON) —— 同一 ask 内判死, 文案 =
    /// `parse …` (lifecycle::marker_status 逐字), 不留部分树。
    #[test]
    fn open_marker_corrupt_fails_without_partial_tree() {
        let ws = temp_ws("corrupt-marker");
        std::fs::write(
            crate::lifecycle::marker_path(&ws),
            "{this is not json",
        )
        .unwrap();
        let (msg, mut rig) = new_rig();
        drive(
            &mut rig,
            ask_env(
                KIND_LOAD,
                LoadReq {
                    workspace_dir: ws.clone(),
                },
            ),
        );
        assert!(
            matches!(
                last_reply(&msg),
                Err(OpError::Persist(m)) if m.contains("parse")
            ),
            "坏 marker → parse 文案, 实际: {:?}",
            last_reply(&msg)
        );
        drive(&mut rig, ask_env(KIND_GET_TREE, GetTreeReq));
        assert_eq!(
            last_reply(&msg),
            Ok(TreeSnapshot::default()),
            "失败的 open 不留部分树"
        );
    }

    /// task 2.3: 自投满即**短延时重投** (asset 自投同款; git 完成是落地
    /// 事实不可静默丢) —— 门闩 park 执行流 + bound=1 制造真实积压,
    /// 放闸后重投落地、推口收到完成事件 (留痕 = warn 日志, 断言落点在
    /// "最终送达" 与 "不丢")。
    #[test]
    fn self_delivery_retries_when_mailbox_full() {
        crate::testkit::block_on(async {
            let (me, release) = spawn_bridged_gated(1);
            // 订阅 (推口 = 测试记录器)
            let shared = std::sync::Arc::new(Shared::default());
            let rec = RecPush(shared.clone());
            me.tell(WatchReq {
                vm: std::sync::Arc::new(rec),
            })
            .send()
            .await
            .expect("watch 受理");
            // 首条 Gate → handler park (执行流占住)
            me.tell(Gate).send().await.expect("gate 受理");
            // 占满信箱 (bound=1): 一条完成事件排队
            let fill = GitOpFinished {
                action_id: "git.pull".into(),
                target: "/ws/a".into(),
                ok: true,
                detail: String::new(),
                statuses: Vec::new(),
            };
            me.tell(GitOpDone(fill)).send().await.expect("占位受理");
            // 自投第二条 → 信箱满 → try_send 败 → 5ms 重投排程
            let done = GitOpFinished {
                action_id: "git.push".into(),
                target: "/ws/b".into(),
                ok: false,
                detail: "rejected".into(),
                statuses: Vec::new(),
            };
            deliver_self(Some(me.clone()), None, done.clone());
            // 放闸: 执行流恢复 → 消化占位 → 信箱腾空 → 重投送达
            release.send(()).expect("放闸");
            let deadline = std::time::Instant::now() + std::time::Duration::from_secs(3);
            loop {
                let evs = shared.events.lock().expect("events").clone();
                if evs.iter().any(|e| {
                    e.downcast::<GitOpFinished>()
                        .map(|d| d.action_id == "git.push")
                        .unwrap_or(false)
                }) {
                    break;
                }
                assert!(
                    std::time::Instant::now() < deadline,
                    "重投未送达 (自投满即丢 = 违 D4 落地事实纪律)"
                );
                app_core::tokio::time::sleep(std::time::Duration::from_millis(5)).await;
            }
            me.kill();
        });
    }
