//! 会话身份复合与匹配（change `add-agent-ask-tool` design D8）：
//! `ask_user` 的 `from.id` 载荷与回答侧的路由词汇 —— **宿主自造、服务不解析**。
//!
//! 形态 = `<project_root>` + 单元分隔符 + `<name>`。为何不是裸 `name`：
//! 会话名只在**容器内**唯一（`/a/foo` 与 `/b/foo` 都产出 `foo/pi-1`），
//! 送达错会话比复合丑更糟。为何不解析：路由一律**重建比较** —— 用
//! `SessionInfo` 重建同一串再 `==`，分隔符内容不参与判定；只有展示
//! （红条点名会话）才在最后一处分段取 `name`。
//!
//! spec 锚（agent-ask）: dead-session 边界要求点名会话 —— 展示分段即此用。

use agent_service::contract::SessionInfo;
use kameo::actor::ActorRef;
use missive_service::contract::{KIND_CREATE, MissiveSnapshot, OpCall};
use missive_service::content::parse_ask;
use missive_service::ops::{self, ParsedRequest};
use missive_service::service::MissiveService;
use pi_shell_rs::rpc::bridge::ToolSpec;
use pi_shell_rs::rpc::{ToolExecResult, ToolExecutor};
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

/// 复合分隔符（UNIT SEPARATOR, U+001F）：路径与会话名理论可含任意字符，
/// 路由不依赖它可分；展示取**最后**一段（`name` 不含它）。
pub const ID_SEPARATOR: char = '\u{1f}';

/// 构造复合身份：`<project_root><SEP><name>`（design D8 唯一构造点）。
///
/// 输入: root — 会话容器根; name — 容器内会话名
/// 输出: 复合串（服务侧视为不透明）
pub fn composite_id(root: &Path, name: &str) -> String {
    format!("{}{}{}", root.to_string_lossy(), ID_SEPARATOR, name)
}

/// 按复合身份找归属会话（**重建比较**，从不拆串判定）。
///
/// 输入: sessions — 会话投影切片; from_id — missive `from.id` 原文
/// 输出: 恰好归属的那条; 无归属 → `None`（调用方走死会话路径）
pub fn find_session<'a>(sessions: &'a [SessionInfo], from_id: &str) -> Option<&'a SessionInfo> {
    sessions
        .iter()
        .find(|s| composite_id(&s.project_root, &s.name) == from_id)
}

/// 展示分段：取复合身份最后一段（会话名）。仅用于人读文案 ——
/// 判定/路由一律走 [`find_session`]。
///
/// 输入: from_id — 复合身份（或任意串）
/// 输出: 最后一段；无分隔符时原样返回
pub fn display_name(from_id: &str) -> &str {
    from_id
        .rsplit_once(ID_SEPARATOR)
        .map(|(_, name)| name)
        .unwrap_or(from_id)
}

/// `ask_user` 工具名（design D2）：不撞 pi 内置、不带 `mcp__` 前缀。
pub const ASK_USER: &str = "ask_user";

/// `ask_user` 的模型可见面（change add-structured-ask-questions design D5）：
/// 参数 = 结构化载荷 `{title, context?, questions[{index?, title, content,
/// suggestions?}]}` —— questions 收进 missive content JSON（与服务侧同一份
/// D4 校验器）；批量纪律进 prompt 面（spec: ask_user available）。
///
/// 输入: 无
/// 输出: 名字/描述/参数 schema/prompt 片段齐全的 [`ToolSpec`]
pub fn ask_user_spec() -> ToolSpec {
    ToolSpec {
        name: ASK_USER.to_string(),
        label: Some("向操作者提问".to_string()),
        description: "需要操作者拍板时用它提问：创建一封书信进入操作者的书信面板，会话随即空闲等待回答。title 是一句话标题；context 是可选的共享背景；questions 是问题数组 —— 相互耦合的多个问题放进同一次调用一次问完，相互独立的问题分多次调用。".to_string(),
        parameters: json!({
            "type": "object",
            "properties": {
                "title": {"type": "string", "description": "问题标题（一句话）"},
                "context": {"type": "string", "description": "共享背景（可选，所有问题通用）"},
                "questions": {
                    "type": "array",
                    "description": "问题数组（至少一题）；相互耦合的问题合并于此",
                    "items": {
                        "type": "object",
                        "properties": {
                            "index": {"type": "string", "description": "展示标签（可选；省略时按位补 \"1\",\"2\",…）"},
                            "title": {"type": "string", "description": "问题标题（一行）"},
                            "content": {"type": "string", "description": "问题正文（markdown）"},
                            "suggestions": {"type": "array", "items": {"type": "string"}, "description": "单选预设答案（可选）"}
                        },
                        "required": ["title", "content"],
                        "additionalProperties": false
                    }
                }
            },
            "required": ["title", "questions"],
            "additionalProperties": false
        }),
        prompt_snippet: Some(
            "ask_user(title, questions): 向操作者提问并等待回答（会话将暂停）".to_string(),
        ),
        prompt_guidelines: Some(vec![
            "需要操作者的决定、澄清或授权时才调用 ask_user；能自行合理推进的不要问"
                .to_string(),
            "相互耦合的多个问题合并成一次调用（questions 数组逐题给 title/content，可附 suggestions 预设）；相互独立的问题分别调用"
                .to_string(),
            "回答会以 [反馈 <书信id>] 前缀的消息送达，对账逐题列出每问的答案"
                .to_string(),
        ]),
    }
}

/// 操作者侧不透明 id（design D5；回答 missive 的 from 同用）。
pub const OPERATOR_ID: &str = "operator";

/// 每会话的执行器上下文（change add-agent-ask-tool design D5）：
/// 桥线程上同步跑 —— 身份、服务句柄、截止与截止所依的运行时。
pub struct AskContext {
    /// 会话容器根（复合身份半边）。
    pub root: PathBuf,
    /// 容器内会话名（复合身份半边）。
    pub name: String,
    /// missive 服务句柄（`OpCall` 出口）。
    pub missive: ActorRef<MissiveService>,
    /// 回执截止（防挂死模型；超时 → 错误结果）。
    pub ask_timeout: Duration,
    /// 截止等待所依的运行时（`Handle::block_on` + `tokio::time`）。
    pub runtime: tokio::runtime::Handle,
}

/// 构造注入桥的执行器（design D4/D5）：清单 = [`ask_user_spec`]，
/// 执行 = 本闭包；每次调用一个桥线程，同步阻塞到回执/截止。
///
/// 输入: ctx — 会话上下文（工厂侧组装）
/// 输出: 交 `ToolInjection` 的 [`ToolExecutor`]
pub fn ask_user_executor(ctx: AskContext) -> ToolExecutor {
    Arc::new(move |name, args| {
        if name != ASK_USER {
            // 桥侧已按清单拦截；防御臂与上游 message_box 同款。
            return ToolExecResult::error(format!("unknown tool: {name}"));
        }
        execute_ask(&ctx, args)
    })
}

/// 组装 ask content JSON（design D5/D4）：`{context?, questions[]}`。
///
/// 结构错误当场点名（`context` / `questions`）；条目语义（每题
/// title/content）走 missive content 校验器 —— 与服务侧同一份（D4）。
/// questions 条目的 `index` 缺省时按位补 `"1"`、`"2"`…（仅展示标签）。
fn build_ask_content(raw: &Value) -> Result<String, String> {
    let mut errors: Vec<String> = Vec::new();

    let context = match raw.get("context") {
        None | Some(Value::Null) => None,
        Some(Value::String(text)) => Some(text.clone()),
        Some(_) => {
            errors.push("context: expected string".to_string());
            None
        }
    };

    let mut questions = match raw.get("questions") {
        Some(Value::Array(items)) => items.clone(),
        Some(_) => {
            errors.push("questions: expected array".to_string());
            Vec::new()
        }
        None => {
            errors.push("questions: missing required field".to_string());
            Vec::new()
        }
    };
    if !errors.is_empty() {
        return Err(errors.join("; "));
    }

    // index 按位补号（非对象条目留给校验器点名）。
    for (ix, item) in questions.iter_mut().enumerate() {
        if let Some(map) = item.as_object_mut()
            && !map.contains_key("index")
        {
            map.insert("index".to_string(), json!((ix + 1).to_string()));
        }
    }

    let mut payload = serde_json::Map::new();
    if let Some(context) = context {
        payload.insert("context".to_string(), Value::String(context));
    }
    payload.insert("questions".to_string(), Value::Array(questions));
    let text = Value::Object(payload).to_string();

    // D4 同源校验器：条目语义点名到 questions[i].title 等路径。
    parse_ask(&text)
        .map_err(|fields| fields.iter().map(ToString::to_string).collect::<Vec<_>>().join("; "))?;
    Ok(text)
}

/// 单次 `ask_user` 执行（spec: one asking event / asking ends the turn）。
///
/// 形状校验复用 missive 侧同一校验器（`ops::parse`，design D2）——
/// 宿主身份**后覆盖**（模型 schema 已禁额外属性，仍不信入站）。
/// 成功 → 报新书信 id + 等待语 + `terminate`；任何失败 → 错误结果、
/// 不 `terminate`（spec: failure leaves the turn to the model）。
fn execute_ask(ctx: &AskContext, args: Value) -> ToolExecResult {
    let mut raw = args;
    if !raw.is_object() {
        return ToolExecResult::error("arguments must be a JSON object");
    }
    // 结构化载荷 → content JSON（design D5）：结构点名 + index 按位补号，
    // 条目语义走 D4 校验器；体裁 / 会话对由宿主填（D3 仅记录）。
    let content_text = match build_ask_content(&raw) {
        Ok(text) => text,
        Err(message) => return ToolExecResult::error(message),
    };
    raw["content"] = Value::String(content_text);
    raw["type"] = json!("ask_questions");
    raw["from_session"] = json!(composite_id(&ctx.root, &ctx.name));
    raw["to_session"] = Value::Null;
    raw["from"] = json!({
        "type": "agent",
        "id": composite_id(&ctx.root, &ctx.name),
    });
    raw["to"] = json!({ "type": "user", "id": OPERATOR_ID });
    raw["prev"] = Value::Null;
    raw["solution"] = Value::Null;
    raw["project"] = Value::Null;
    let request = match ops::parse(KIND_CREATE, &raw.to_string()) {
        Ok(ParsedRequest::Create(req)) => req,
        Ok(_) => {
            // KIND_CREATE 恒派 Create；防御臂不 panic（executor 线程 panic = 模型悬等）。
            return ToolExecResult::error("internal: create dispatch mismatch");
        }
        Err(fields) => {
            let text = fields
                .iter()
                .map(|f| {
                    if f.path.is_empty() {
                        f.message.clone()
                    } else {
                        format!("{}: {}", f.path, f.message)
                    }
                })
                .collect::<Vec<_>>()
                .join("; ");
            return ToolExecResult::error(text);
        }
    };

    let (tx, rx) = tokio::sync::oneshot::channel();
    let call = OpCall {
        op: ParsedRequest::Create(request),
        reply: tx,
    };
    if ctx.missive.tell(call).try_send().is_err() {
        // 邮箱满 / actor 已停 —— 立即失败，不进截止等待。
        return ToolExecResult::error("missive service unreachable (mailbox full or stopped)");
    }
    // 截止等待（design D5：无截止 = 服务挂起时模型永远拿不到结果）。
    // timeout 必须在 async block 内构造 —— 与 `rt.block_on(sleep(..))`
    // 同款陷阱：参数急切求值发生在进 runtime 之前，timer 句柄拿不到。
    let outcome = ctx.runtime.block_on(async {
        tokio::time::timeout(ctx.ask_timeout, rx).await
    });
    match outcome {
        Ok(Ok(Ok(snapshot))) => match newest_id(&snapshot) {
            Some(id) => ToolExecResult::ok(format!(
                "已创建书信 #{id}，等待操作者回答（会话将暂停）"
            ))
            .with_terminate(),
            None => {
                // 契约上不可能（发布快照必含刚落地的书信）；不 panic，如实报错。
                ToolExecResult::error("created, but published snapshot carries no missive")
            }
        },
        Ok(Ok(Err(e))) => ToolExecResult::error(e.to_string()),
        Ok(Err(_)) => ToolExecResult::error("missive service stopped"),
        Err(_) => ToolExecResult::error("missive operation timed out"),
    }
}

/// 操作后快照中的最大 id = 本次新建（id 单调、快照全量、刚落地者最大）。
pub fn newest_id(snapshot: &MissiveSnapshot) -> Option<i64> {
    snapshot
        .missives
        .iter()
        .chain(snapshot.finished.iter())
        .map(|m| m.id)
        .max()
}

#[cfg(test)]
mod tests {
    use super::*;
    use agent_service::contract::{SessionId, SessionStatus};

    /// 造一条会话投影条目（root/name 由用例给定）。
    fn info(root: &str, name: &str) -> SessionInfo {
        SessionInfo {
            id: SessionId(1),
            name: name.to_string(),
            project_root: Path::new(root).to_path_buf(),
            status: SessionStatus::Running,
            busy: false,
        }
    }

    /// 同名不同根必须异串 —— 裸 name 方案在此处就已撞车（design D8 取舍锚）。
    #[test]
    fn roots_sharing_a_basename_yield_distinct_composites() {
        let a = composite_id(Path::new("/repos/a/foo"), "foo/pi-1");
        let b = composite_id(Path::new("/repos/b/foo"), "foo/pi-1");
        assert_ne!(a, b, "同 basename 的两个容器必须区分");
    }

    /// 重建比较恰好命中归属会话；他串与不存在的复合都 None。
    #[test]
    fn matcher_finds_exactly_the_owning_session() {
        let sessions = vec![
            info("/repos/a/foo", "foo/pi-1"),
            info("/repos/b/foo", "foo/pi-1"),
            info("/repos/a/foo", "foo/pi-2"),
        ];
        let owner = composite_id(Path::new("/repos/b/foo"), "foo/pi-1");
        let hit = find_session(&sessions, &owner).expect("必须命中");
        assert_eq!(hit.project_root, Path::new("/repos/b/foo"));
        assert_eq!(hit.name, "foo/pi-1");
        // 不存在的复合 → None（死会话路径）。
        assert!(find_session(&sessions, "/repos/c/foo\u{1f}foo/pi-1").is_none());
    }

    /// 根内含分隔符照样命中：路由从不拆串，重建逐字节同串即匹配。
    #[test]
    fn separator_inside_root_still_matches() {
        let weird_root = format!("/repos/weird{ID_SEPARATOR}dir");
        let sessions = vec![info(&weird_root, "dir/pi-1")];
        let owner = composite_id(Path::new(&weird_root), "dir/pi-1");
        assert!(
            find_session(&sessions, &owner).is_some(),
            "根含分隔符不得破坏重建比较"
        );
    }

    /// 展示分段往返：复合 → name；无分隔符原样；根含分隔符仍取末段。
    #[test]
    fn display_split_round_trips() {
        let id = composite_id(Path::new("/repos/a/foo"), "foo/pi-1");
        assert_eq!(display_name(&id), "foo/pi-1");
        assert_eq!(display_name("no-separator"), "no-separator");
        let weird = composite_id(Path::new("/r\u{1f}x"), "x/pi-1");
        assert_eq!(display_name(&weird), "x/pi-1", "取最后而非第一段");
    }

    /// task 2.1 (spec: ask_user available / reserved names): 名字过保留名
    /// 检查、schema 必含结构化 questions（items 含 index/title/content/
    /// suggestions）、prompt 面携带耦合/独立批量指引。
    #[test]
    fn ask_user_spec_is_model_visible_and_reserved_safe() {
        let spec = ask_user_spec();
        assert_eq!(spec.name, ASK_USER);
        assert!(
            pi_shell_rs::rpc::bridge::reserved_tool_name(&spec.name).is_none(),
            "ask_user 不得撞内置名/mcp__ 前缀"
        );
        assert!(!spec.description.is_empty());
        assert_eq!(spec.parameters["required"], json!(["title", "questions"]));
        let props = &spec.parameters["properties"];
        assert!(props.get("title").is_some());
        assert!(props.get("context").is_some());
        let items = &props["questions"]["items"];
        assert_eq!(items["required"], json!(["title", "content"]));
        for field in ["index", "title", "content", "suggestions"] {
            assert!(
                items["properties"].get(field).is_some(),
                "questions.items 缺 {field}"
            );
        }
        assert_eq!(spec.parameters["additionalProperties"], json!(false));
        assert!(spec.prompt_snippet.is_some(), "Available tools 段要有摘要");
        let guidance = spec.prompt_guidelines.as_ref().expect("guidelines");
        let joined = guidance.join("\n");
        assert!(
            joined.contains("耦合") && joined.contains("独立"),
            "批量指引必须区分耦合/独立: {joined}"
        );
        assert!(joined.contains("[反馈"), "送达前缀要告知模型");
    }

    // ---- task 1.3: 执行器对真服务的三条验证 ----

    use crate::vm::runtime::ActorRuntime;
    use missive_service::contract::{ActorType, GetState, SetWorkspaceReq, Status};
    use std::time::Instant;

    /// 起独立运行时 + missive 服务（crash 空钩；每测自持，互不干扰）。
    fn spawn_missive(rt: &ActorRuntime) -> ActorRef<MissiveService> {
        missive_service::service::spawn_service(rt.handle(), || {}).expect("spawn missive")
    }

    /// 每测独立临时工作区（存储 = `<dir>/.balabala.missive.db`）。
    fn temp_dir(tag: &str) -> PathBuf {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .expect("clock")
            .as_nanos();
        let dir = std::env::temp_dir().join(format!(
            "ask-tool-{tag}-{}-{nanos}",
            std::process::id()
        ));
        std::fs::create_dir_all(&dir).expect("temp dir");
        dir
    }

    /// 绑定工作区（tell 必达；绑定本身 offload 在途）。
    fn bind(svc: &ActorRef<MissiveService>, dir: &Path) {
        svc.tell(SetWorkspaceReq {
            workspace_dir: dir.to_path_buf(),
        })
        .try_send()
        .expect("bind tell");
    }

    /// 读当前发布快照（同步线程上驱动 ask；`AskRequest` 是 IntoFuture，
    /// kameo 的 `Reply::Ok` 已把 `Result<_, Infallible>` 拍平）。
    fn snapshot(rt: &ActorRuntime, svc: &ActorRef<MissiveService>) -> MissiveSnapshot {
        rt.handle()
            .block_on(async { svc.ask(GetState).await })
            .expect("ask 直答")
    }

    fn ctx_for(rt: &ActorRuntime, svc: &ActorRef<MissiveService>) -> AskContext {
        AskContext {
            root: PathBuf::from("/repos/a/foo"),
            name: "foo/pi-1".into(),
            missive: svc.clone(),
            ask_timeout: Duration::from_secs(10),
            runtime: rt.handle().clone(),
        }
    }

    /// 成功路径 (spec: one asking event / asking ends the turn)：恰好一封
    /// `new` 链头、宿主身份回填、结果点名 id 且收束。
    #[test]
    fn executor_success_stores_one_new_chain_head() {
        let rt = ActorRuntime::new();
        let svc = spawn_missive(&rt);
        let dir = temp_dir("ok");
        bind(&svc, &dir);
        let exec = ask_user_executor(ctx_for(&rt, &svc));

        // 绑定 offload 在途 → NoWorkspace 短暂重试（detail 夹具同款）。
        let deadline = Instant::now() + Duration::from_secs(5);
        let result = loop {
            let r = exec(
                ASK_USER,
                json!({
                    "title": "用 A 还是 B?",
                    "context": "当前分支有两个实现方案",
                    "questions": [
                        {"title": "选哪个方案？", "content": "正文 A",
                         "suggestions": ["方案 A", "方案 B"]},
                        {"title": "何时合并？", "content": "正文 B"}
                    ]
                }),
            );
            if r.is_error && r.text.contains("no workspace bound") && Instant::now() < deadline {
                std::thread::sleep(Duration::from_millis(20));
                continue;
            }
            break r;
        };
        assert!(!result.is_error, "创建必须成功: {}", result.text);
        assert!(result.terminate, "成功必须收束（spec: session waits）");
        assert!(result.text.contains("等待"), "结果要点明等待: {}", result.text);

        let snap = snapshot(&rt, &svc);
        assert_eq!(snap.missives.len(), 1, "恰好一封");
        assert!(snap.finished.is_empty());
        let m = &snap.missives[0];
        assert_eq!(m.status, Status::New);
        assert!(m.prev.is_none(), "每次提问开新链（chain head）");
        assert_eq!(m.from.kind, ActorType::Agent);
        assert_eq!(
            m.from.id,
            composite_id(Path::new("/repos/a/foo"), "foo/pi-1"),
            "sender = 复合身份"
        );
        assert_eq!(m.to.kind, ActorType::User);
        assert_eq!(m.to.id, OPERATOR_ID);
        assert_eq!(m.title, "用 A 还是 B?");
        assert_eq!(
            m.missive_type,
            missive_service::contract::MissiveType::AskQuestions,
            "体裁 = ask_questions"
        );
        assert_eq!(
            m.from_session.as_deref(),
            Some(composite_id(Path::new("/repos/a/foo"), "foo/pi-1").as_str()),
            "来源会话对记录"
        );
        assert_eq!(m.to_session, None, "操作者不是会话");
        let payload = missive_service::content::parse_ask(&m.content)
            .expect("content 是合法 ask payload");
        assert_eq!(payload.context.as_deref(), Some("当前分支有两个实现方案"));
        assert_eq!(payload.questions.len(), 2);
        assert_eq!(
            payload.questions[0].index.as_deref(),
            Some("1"),
            "缺省 index 按位补号"
        );
        assert_eq!(payload.questions[1].index.as_deref(), Some("2"));
        assert_eq!(
            payload.questions[0].suggestions.as_deref(),
            Some(&["方案 A".to_string(), "方案 B".to_string()][..])
        );
        assert!(
            result.text.contains(&format!("#{}", m.id)),
            "结果必须点名 id: {}",
            result.text
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// task 2.1 (spec: ask_user available): 坏载荷点名 —— 条目缺 title 指到
    /// `questions[0].title`；非数组 questions 指到 `questions`（发送前即拒）。
    #[test]
    fn executor_rejects_malformed_payload_naming_fields() {
        let rt = ActorRuntime::new();
        let svc = spawn_missive(&rt); // 不绑工作区：结构错在发送前即被拒
        let exec = ask_user_executor(ctx_for(&rt, &svc));

        let bad_item = exec(
            ASK_USER,
            json!({"title": "q", "questions": [{"content": "缺标题"}]}),
        );
        assert!(bad_item.is_error, "条目缺 title 必须错误");
        assert!(
            bad_item.text.contains("questions[0].title"),
            "点名条目: {}",
            bad_item.text
        );

        let bad_shape = exec(
            ASK_USER,
            json!({"title": "q", "questions": "不是数组"}),
        );
        assert!(bad_shape.is_error, "questions 非数组必须错误");
        assert!(
            bad_shape.text.contains("questions"),
            "点名字段: {}",
            bad_shape.text
        );
    }

    /// 失败路径 (spec: failed creation stores nothing / failure does not
    /// idle)：无工作区 → 点名错误、不收束；形状错同样归错误族；
    /// 事后绑定后快照仍空。
    #[test]
    fn executor_unbound_workspace_errors_and_stores_nothing() {
        let rt = ActorRuntime::new();
        let svc = spawn_missive(&rt); // 不绑
        let exec = ask_user_executor(ctx_for(&rt, &svc));

        let result = exec(
            ASK_USER,
            json!({"title": "q", "questions": [{"title": "t", "content": "c"}]}),
        );
        assert!(result.is_error, "无工作区必须错误结果");
        assert!(
            result.text.contains("no workspace bound"),
            "点名原因: {}",
            result.text
        );
        assert!(!result.terminate, "失败不收束（spec: turn stays with model）");

        let bad = exec(ASK_USER, json!({"title": "q"}));
        assert!(bad.is_error, "缺 questions 必须字段错误");
        assert!(bad.text.contains("questions"), "点名字段: {}", bad.text);

        // 事后绑定：快照仍空 → 失败创建零记录。
        let dir = temp_dir("unbound");
        bind(&svc, &dir);
        std::thread::sleep(Duration::from_millis(100));
        let snap = snapshot(&rt, &svc);
        assert!(snap.missives.is_empty(), "失败创建不得留记录");
        assert!(snap.finished.is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// 停服路径 (task 1.3: stopped service errors promptly)：kill 后
    /// 快速失败，绝不等满 10s 截止（挂死 = 模型悬等）。
    #[test]
    fn executor_stopped_service_errors_promptly() {
        let rt = ActorRuntime::new();
        let svc = spawn_missive(&rt);
        svc.kill();
        let exec = ask_user_executor(ctx_for(&rt, &svc));

        let started = Instant::now();
        let result = exec(
            ASK_USER,
            json!({"title": "q", "questions": [{"title": "t", "content": "c"}]}),
        );
        let elapsed = started.elapsed();
        assert!(result.is_error, "停服必须错误结果: {}", result.text);
        assert!(!result.terminate);
        assert!(
            elapsed < Duration::from_secs(2),
            "不得等满截止（ask_timeout=10s）: {elapsed:?}"
        );
    }
}
