//! 会话身份复合与匹配（change `add-agent-ask-tool` design D8）：
//! `ask_user` 的 `from.id` 载荷与回答侧的路由词汇 —— **宿主自造、服务不解析**。
//!
//! 形态 = `<project_root>` + 单元分隔符 + `<name>`。为何不是裸 `name`：
//! 会话名只在**容器内**唯一（`/a/foo` 与 `/b/foo` 都产出 `foo/pi-1`），
//! 送达错会话比复合丑更糟。为何不解析：路由一律**重建比较** —— 用
//! `SessionInfo` 重建同一串再 `==`，分隔符内容不参与判定；只有展示
//! （红条点名会话）才在最后一处分段取 `name`。
//!
//! 构造点本身在 `app_core::vocab`（change `add-handoff-to-implement`
//! design D4：agent-subsystem 的 `QueryAgents` 同串），本模块 re-export。
//!
//! spec 锚（agent-ask）: dead-session 边界要求点名会话 —— 展示分段即此用。

use agent_subsystem::contract::SessionInfo;
use app_core::kameo::actor::ActorRef;
use app_core::serde_json::{Value, json};
use missive_subsystem::content::parse_ask;
use missive_subsystem::contract::{KIND_CREATE, MissiveSnapshot, OpCall};
use missive_subsystem::ops::{self, ParsedRequest};
use missive_subsystem::service::MissiveService;
use pi_shell_rs::rpc::bridge::ToolSpec;
use pi_shell_rs::rpc::{ToolExecResult, ToolExecutor};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

/// 复合身份词汇（change `add-handoff-to-implement` design D4：构造点升
/// `app_core::vocab` —— agent-subsystem 的 `QueryAgents` 必须产出与书信
/// `from.id` 同串的复合标识）。本路径继续可用，全仓既有 use 零改写。
pub use app_core::vocab::{ID_SEPARATOR, composite_id};

/// 按复合身份找归属会话（**重建比较**，从不拆串判定）。
///
/// 输入: sessions — 会话投影切片; from_id — missive `from.id` 原文
/// 输出: 恰好归属的那条; 无归属 → `None`（调用方走死会话路径）
pub fn find_session<'a>(sessions: &'a [SessionInfo], from_id: &str) -> Option<&'a SessionInfo> {
    sessions
        .iter()
        .find(|s| composite_id(s.working_dir(), &s.name) == from_id)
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

/// `handoff_to_implement` 工具名（change add-handoff-to-implement design
/// D2）：与书信体裁 wire 名同词 —— 保留名拒绝面同款检查（不撞内置、
/// 不带 `mcp__` 前缀）。
pub const HANDOFF: &str = "handoff_to_implement";

/// `common_missive` 工具名（change add-common-missive 4.1）：不撞 pi 内置、
/// 不带 `mcp__` 前缀。
pub const COMMON_MISSIVE: &str = "common_missive";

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
            "use ask_user to ask user for any questions ".to_string(),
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

/// `handoff_to_implement` 的模型可见面（change add-handoff-to-implement
/// design D2）：参数 = `{title, content}` 双参（content = 平铺 md 任务书），
/// **一句话描述、无 prompt 面**（`prompt_snippet` / `prompt_guidelines`
/// 均不给）—— 调用由使用者的 Skill 在项目工作流中显式驱动，不靠模型
/// 自发（spec: minimal description / invoked explicitly by user-authored
/// skills）。
///
/// 输入: 无
/// 输出: 名字/描述/参数 schema 齐全、无 prompt 面的 [`ToolSpec`]
pub fn handoff_spec() -> ToolSpec {
    ToolSpec {
        name: HANDOFF.to_string(),
        label: Some("移交实现工作".to_string()),
        description: "把一块实现工作写成任务书信交给操作者，会话随即空闲等待转发。title 是一句话标题；content 是平铺 markdown 任务描述。".to_string(),
        parameters: json!({
            "type": "object",
            "properties": {
                "title": {"type": "string", "description": "任务标题（一句话）"},
                "content": {"type": "string", "description": "任务描述（平铺 markdown）"}
            },
            "required": ["title", "content"],
            "additionalProperties": false
        }),
        prompt_snippet: None,
        prompt_guidelines: None,
    }
}

/// `common_missive` 的模型可见面（change add-common-missive 4.1）：参数 =
/// `{title, content}` 双参（content = 平铺 md 文本），**无 prompt 面**
/// （`prompt_snippet` / `prompt_guidelines` 均不给，与 handoff 同款）——
/// 描述本身限定只在用户明确要求创建 CommonMissive 时使用。
///
/// 输入: 无
/// 输出: 名字/描述/参数 schema 齐全、无 prompt 面的 [`ToolSpec`]
pub fn common_spec() -> ToolSpec {
    ToolSpec {
        name: COMMON_MISSIVE.to_string(),
        label: Some("创建普通书信".to_string()),
        description: "仅当用户明确要求创建 CommonMissive（普通书信）时使用：创建一封自由文本的书信交给操作者，会话随即空闲等待处理。title 是一句话标题；content 是平铺 markdown 正文。".to_string(),
        parameters: json!({
            "type": "object",
            "properties": {
                "title": {"type": "string", "description": "书信标题（一句话）"},
                "content": {"type": "string", "description": "书信正文（平铺 markdown）"}
            },
            "required": ["title", "content"],
            "additionalProperties": false
        }),
        prompt_snippet: None,
        prompt_guidelines: None,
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
    /// 截止等待所依的运行时（`Handle::block_on` + `app_core::tokio::time`）。
    pub runtime: app_core::tokio::runtime::Handle,
    /// 会话归属 project 节点 id（change `iterate-handoff-forward-dialog`
    /// D1：由会话创建时记录的 `SessionLocation.project` 传入，不再在工具
    /// 调用时读工作区树解析）。
    pub project: String,
}

/// 构造注入桥的执行器（design D4/D5；change add-handoff-to-implement
/// design D2 扩为双工具；change add-common-missive 4.1 加 `common_missive`）：
/// 清单 = [`ask_user_spec`] + [`handoff_spec`] + [`common_spec`]，执行 = 本
/// 闭包按名分派；每次调用一个桥线程，同步阻塞到回执/截止。
///
/// 输入: ctx — 会话上下文（工厂侧组装）
/// 输出: 交 `ToolInjection` 的 [`ToolExecutor`]
pub fn session_tool_executor(ctx: AskContext) -> ToolExecutor {
    Arc::new(move |name, args| match name {
        ASK_USER => execute_ask(&ctx, args),
        HANDOFF => execute_handoff(&ctx, args),
        COMMON_MISSIVE => execute_common(&ctx, args),
        // 桥侧已按清单拦截；防御臂与上游 message_box 同款。
        other => ToolExecResult::error(format!("unknown tool: {other}")),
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

    let mut payload = app_core::serde_json::Map::new();
    if let Some(context) = context {
        payload.insert("context".to_string(), Value::String(context));
    }
    payload.insert("questions".to_string(), Value::Array(questions));
    let text = Value::Object(payload).to_string();

    // D4 同源校验器：条目语义点名到 questions[i].title 等路径。
    parse_ask(&text).map_err(|fields| {
        fields
            .iter()
            .map(ToString::to_string)
            .collect::<Vec<_>>()
            .join("; ")
    })?;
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
    // 宿主身份后覆盖（project 不填 —— ask 现状；handoff 见 execute_handoff）。
    host_overrides(ctx, &mut raw, Value::Null);
    match submit_create(ctx, raw) {
        Ok(id) => ToolExecResult::ok(format!("已创建书信 #{id}，等待操作者回答（会话将暂停）"))
            .with_terminate(),
        Err(message) => ToolExecResult::error(message),
    }
}

/// 宿主身份**后覆盖**（design D3：不信入站的 from/to/会话对/前驱）。
///
/// 输入: ctx — 会话上下文; raw — 待提交的 CreateReq JSON（原地改写）;
///       project — 归属 project 节点 id（ask = `Null` 不填，handoff =
///       `project_node_id(root)`，change add-handoff-to-implement D3）
fn host_overrides(ctx: &AskContext, raw: &mut Value, project: Value) {
    raw["from_session"] = json!(composite_id(&ctx.root, &ctx.name));
    raw["to_session"] = Value::Null;
    raw["from"] = json!({
        "type": "agent",
        "id": composite_id(&ctx.root, &ctx.name),
    });
    raw["to"] = json!({ "type": "user", "id": OPERATOR_ID });
    raw["prev"] = Value::Null;
    raw["solution"] = Value::Null;
    raw["project"] = project;
}

/// 单次 `handoff_to_implement` 执行（change add-handoff-to-implement
/// design D2；spec: A handoff call records one missive / A successful handoff
/// call ends the turn）。
///
/// 双参数当场点名（`title` / `content` 必须是字符串），体裁与身份由宿主
/// 填：type = `handoff_to_implement`、content 原文照存（平铺 md 不校验）、
/// `project = project_node_id(root)`、solution 不填。成功 → 报新书信 id +
/// 交接语 + `terminate` 转 idle；任何失败 → 错误结果、零记录、不
/// `terminate`（spec: failure leaves the turn to the model）。
fn execute_handoff(ctx: &AskContext, args: Value) -> ToolExecResult {
    let mut raw = args;
    if !raw.is_object() {
        return ToolExecResult::error("arguments must be a JSON object");
    }
    let mut errors: Vec<String> = Vec::new();
    for field in ["title", "content"] {
        match raw.get(field) {
            Some(Value::String(_)) => {}
            Some(_) => errors.push(format!("{field}: expected string")),
            None => errors.push(format!("{field}: missing required field")),
        }
    }
    if !errors.is_empty() {
        return ToolExecResult::error(errors.join("; "));
    }
    raw["type"] = json!("handoff_to_implement");
    // 归属归一：直接记会话创建时确定的属主 project（wt 会话造的信也说
    // 自己属于 project P）；会话元数据已在创建时把归属定下来。
    host_overrides(ctx, &mut raw, json!(ctx.project));
    match submit_create(ctx, raw) {
        Ok(id) => ToolExecResult::ok(format!(
            "已创建交接书信 #{id}，实现工作已移交操作者（会话将暂停，待操作者转发）"
        ))
        .with_terminate(),
        Err(message) => ToolExecResult::error(message),
    }
}

/// 单次 `common_missive` 执行（change add-common-missive 4.1；spec: A
/// common_missive call records one missive / A successful common_missive call
/// ends the turn）。
///
/// 双参数当场点名（`title` / `content` 必须是字符串），体裁与身份由宿主
/// 填：type = `common`、content 原文照存（平铺 md 不校验）、
/// `project = ctx.project`（转发查候选会话的前提）、solution 不填。成功 →
/// 报新书信 id + `terminate` 转 idle；任何失败 → 错误结果、零记录、不
/// `terminate`（spec: failure leaves the turn to the model）。
fn execute_common(ctx: &AskContext, args: Value) -> ToolExecResult {
    let mut raw = args;
    if !raw.is_object() {
        return ToolExecResult::error("arguments must be a JSON object");
    }
    let mut errors: Vec<String> = Vec::new();
    for field in ["title", "content"] {
        match raw.get(field) {
            Some(Value::String(_)) => {}
            Some(_) => errors.push(format!("{field}: expected string")),
            None => errors.push(format!("{field}: missing required field")),
        }
    }
    if !errors.is_empty() {
        return ToolExecResult::error(errors.join("; "));
    }
    raw["type"] = json!("common");
    // 归属归一：直接记会话创建时确定的属主 project（与 handoff 同口径；
    // 转发按 missive.project 查空闲会话）。
    host_overrides(ctx, &mut raw, json!(ctx.project));
    match submit_create(ctx, raw) {
        Ok(id) => ToolExecResult::ok(format!("已创建书信 #{id}，内容已交给操作者（会话将暂停）"))
            .with_terminate(),
        Err(message) => ToolExecResult::error(message),
    }
}

/// 提交一次 `Create` 并等回执（截止自持；design D5）。成功 = 新书信 id。
///
/// 输入: ctx — 会话上下文; raw — 已填好字段的 CreateReq JSON
/// 输出: `Ok(id)` 或点名原因的 `Err`（形状错 / 服务不可达 / 超时）
fn submit_create(ctx: &AskContext, raw: Value) -> Result<i64, String> {
    let request = match ops::parse(KIND_CREATE, &raw.to_string()) {
        Ok(ParsedRequest::Create(req)) => req,
        Ok(_) => {
            // KIND_CREATE 恒派 Create；防御臂不 panic（executor 线程 panic = 模型悬等）。
            return Err("internal: create dispatch mismatch".to_string());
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
            return Err(text);
        }
    };

    let (tx, rx) = app_core::tokio::sync::oneshot::channel();
    let call = OpCall {
        op: ParsedRequest::Create(request),
        reply: tx,
    };
    if ctx.missive.tell(call).try_send().is_err() {
        // 邮箱满 / actor 已停 —— 立即失败，不进截止等待。
        return Err("missive service unreachable (mailbox full or stopped)".to_string());
    }
    // 截止等待（design D5：无截止 = 服务挂起时模型永远拿不到结果）。
    // timeout 必须在 async block 内构造 —— 与 `rt.block_on(sleep(..))`
    // 同款陷阱：参数急切求值发生在进 runtime 之前，timer 句柄拿不到。
    let outcome = ctx
        .runtime
        .block_on(async { app_core::tokio::time::timeout(ctx.ask_timeout, rx).await });
    match outcome {
        Ok(Ok(Ok(snapshot))) => newest_id(&snapshot)
            .ok_or_else(|| "created, but published snapshot carries no missive".to_string()),
        Ok(Ok(Err(e))) => Err(e.to_string()),
        Ok(Err(_)) => Err("missive service stopped".to_string()),
        Err(_) => Err("missive operation timed out".to_string()),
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
    use agent_subsystem::contract::{SessionId, SessionStatus};
    use std::path::Path;

    /// 造一条会话投影条目（root/name 由用例给定）。
    fn info(root: &str, name: &str) -> SessionInfo {
        SessionInfo {
            id: SessionId(1),
            name: name.to_string(),
            display_name: None,
            location: agent_subsystem::contract::SessionLocation::from_working_dir(
                Path::new(root).to_path_buf(),
            ),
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
        assert_eq!(hit.working_dir(), Path::new("/repos/b/foo"));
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
    use missive_subsystem::contract::{
        ActorType, GetState, MissiveSnapshot, SetWorkspaceReq, Status,
    };
    use std::time::Instant;

    /// 起独立运行时 + missive 服务（crash 空钩；每测自持，互不干扰）。
    fn spawn_missive(rt: &ActorRuntime) -> ActorRef<MissiveService> {
        missive_subsystem::service::spawn_service(rt.handle(), || {}).expect("spawn missive")
    }

    /// 每测独立临时工作区（存储 = `<dir>/.balabala.missive.db`）。
    fn temp_dir(tag: &str) -> PathBuf {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .expect("clock")
            .as_nanos();
        let dir =
            std::env::temp_dir().join(format!("ask-tool-{tag}-{}-{nanos}", std::process::id()));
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
            project: workspace_subsystem::contract::project_node_id(Path::new("/repos/a/foo")),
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
        let exec = session_tool_executor(ctx_for(&rt, &svc));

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
        assert!(
            result.text.contains("等待"),
            "结果要点明等待: {}",
            result.text
        );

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
            missive_subsystem::contract::MissiveType::AskQuestions,
            "体裁 = ask_questions"
        );
        assert_eq!(
            m.from_session.as_deref(),
            Some(composite_id(Path::new("/repos/a/foo"), "foo/pi-1").as_str()),
            "来源会话对记录"
        );
        assert_eq!(m.to_session, None, "操作者不是会话");
        let payload =
            missive_subsystem::content::parse_ask(&m.content).expect("content 是合法 ask payload");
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
        let exec = session_tool_executor(ctx_for(&rt, &svc));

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

        let bad_shape = exec(ASK_USER, json!({"title": "q", "questions": "不是数组"}));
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
        let exec = session_tool_executor(ctx_for(&rt, &svc));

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
        assert!(
            !result.terminate,
            "失败不收束（spec: turn stays with model）"
        );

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
        let exec = session_tool_executor(ctx_for(&rt, &svc));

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

    // ---- change add-handoff-to-implement task 2.1–2.3 ----

    /// task 2.1 (spec: The session declares the tool)：handoff spec 形状 ——
    /// `{title, content}` 双参、一句话描述、**无 prompt 面**、过保留名。
    #[test]
    fn handoff_spec_is_minimal_and_reserved_safe() {
        let spec = handoff_spec();
        assert_eq!(spec.name, HANDOFF);
        assert!(
            pi_shell_rs::rpc::bridge::reserved_tool_name(&spec.name).is_none(),
            "不得撞内置名/mcp__ 前缀"
        );
        assert!(!spec.description.is_empty(), "一句话描述在场");
        assert_eq!(spec.parameters["required"], json!(["title", "content"]));
        let props = spec.parameters["properties"]
            .as_object()
            .expect("properties 是对象");
        assert_eq!(props.len(), 2, "恰双参");
        assert_eq!(props["title"]["type"], json!("string"));
        assert_eq!(props["content"]["type"], json!("string"));
        assert_eq!(spec.parameters["additionalProperties"], json!(false));
        assert!(
            spec.prompt_snippet.is_none(),
            "无 prompt 面（Skill 显式驱动）"
        );
        assert!(spec.prompt_guidelines.is_none(), "无 guidelines");
        // 注入清单两件（工具声明照常注入每个会话）。
        assert_eq!(ask_user_spec().name, ASK_USER);
    }

    /// task 2.2/2.3 (spec: A handoff call records one missive / A successful
    /// handoff call ends the turn)：成功造且仅造一封 —— type/from/to/
    /// status/project/solution 全断言，正文原样，结果点名 id + 交接语 +
    /// `terminate`。
    #[test]
    fn handoff_executor_records_one_missive_and_ends_turn() {
        use missive_subsystem::contract::MissiveType;

        let rt = ActorRuntime::new();
        let svc = spawn_missive(&rt);
        let dir = temp_dir("handoff");
        bind(&svc, &dir);
        let exec = session_tool_executor(ctx_for(&rt, &svc));

        let md = "# 交接任务\n\n- [ ] 第一步\n正文原样";
        let deadline = Instant::now() + Duration::from_secs(5);
        let result = loop {
            let r = exec(HANDOFF, json!({"title": "实现转发闭环", "content": md}));
            if r.is_error && r.text.contains("no workspace bound") && Instant::now() < deadline {
                std::thread::sleep(Duration::from_millis(20)); // 绑定在途
                continue;
            }
            break r;
        };
        assert!(!result.is_error, "创建必须成功: {}", result.text);
        assert!(result.terminate, "成功必须收束（spec: becomes idle）");
        assert!(
            result.text.contains("交接"),
            "结果点明交接: {}",
            result.text
        );

        let snap = snapshot(&rt, &svc);
        assert_eq!(snap.missives.len(), 1, "恰好一封");
        assert!(snap.finished.is_empty());
        let m = &snap.missives[0];
        assert_eq!(m.missive_type, MissiveType::HandoffToImplement, "体裁");
        assert_eq!(m.status, Status::New, "状态 new");
        assert!(m.prev.is_none(), "无前驱");
        assert_eq!(m.from.kind, ActorType::Agent);
        let composite = composite_id(Path::new("/repos/a/foo"), "foo/pi-1");
        assert_eq!(m.from.id, composite, "from = 复合身份");
        assert_eq!(
            m.from_session.as_deref(),
            Some(composite.as_str()),
            "会话对"
        );
        assert_eq!(m.to.kind, ActorType::User);
        assert_eq!(m.to.id, OPERATOR_ID, "to = user:operator");
        assert_eq!(m.to_session, None, "操作者不是会话");
        assert_eq!(m.content, md, "平铺正文原样存取");
        assert_eq!(
            m.project.as_deref(),
            Some(
                workspace_subsystem::contract::project_node_id(Path::new("/repos/a/foo")).as_str()
            ),
            "补填 project = project_node_id(root)"
        );
        assert!(m.solution.is_none(), "solution 不填");
        assert!(
            result.text.contains(&format!("#{}", m.id)),
            "结果必须点名 id: {}",
            result.text
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// task 2.2/2.3 (spec: A failed call stores nothing and says why /
    /// Failure leaves the turn to the model)：失败点名原因、零记录、
    /// 不 terminate；结构错点名字段；未知工具名走防御臂。
    #[test]
    fn handoff_failure_is_named_stores_nothing_and_keeps_the_turn() {
        let rt = ActorRuntime::new();
        let svc = spawn_missive(&rt); // 不绑工作区
        let exec = session_tool_executor(ctx_for(&rt, &svc));

        let result = exec(HANDOFF, json!({"title": "t", "content": "c"}));
        assert!(result.is_error, "无工作区必须错误结果");
        assert!(
            result.text.contains("no workspace bound"),
            "点名原因: {}",
            result.text
        );
        assert!(
            !result.terminate,
            "失败不收束（spec: turn stays with model）"
        );

        let missing = exec(HANDOFF, json!({"title": "t"}));
        assert!(missing.is_error, "缺 content 必须错误");
        assert!(
            missing.text.contains("content"),
            "点名字段: {}",
            missing.text
        );
        assert!(!missing.terminate);

        let wrong = exec(HANDOFF, json!({"title": "t", "content": 42}));
        assert!(
            wrong.is_error && wrong.text.contains("content"),
            "{wrong:?}"
        );

        let unknown = exec("not_a_tool", json!({}));
        assert!(unknown.is_error && unknown.text.contains("unknown tool"));

        // 事后绑定：快照仍空 —— 失败零记录。
        let dir = temp_dir("handoff-unbound");
        bind(&svc, &dir);
        std::thread::sleep(Duration::from_millis(100));
        let snap = snapshot(&rt, &svc);
        assert!(snap.missives.is_empty(), "失败创建不得留记录");
        assert!(snap.finished.is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// 造一封 handoff 并读回 `project`（每例独立服务 + 临时工作区）。
    fn handoff_project_of(project: &str) -> String {
        let rt = ActorRuntime::new();
        let svc = spawn_missive(&rt);
        let dir = temp_dir("owner");
        bind(&svc, &dir);
        let mut ctx = ctx_for(&rt, &svc);
        ctx.project = project.to_string();
        let exec = session_tool_executor(ctx);
        let deadline = Instant::now() + Duration::from_secs(5);
        let result = loop {
            let r = exec(HANDOFF, json!({"title": "t", "content": "c"}));
            if r.is_error && r.text.contains("no workspace bound") && Instant::now() < deadline {
                std::thread::sleep(Duration::from_millis(20)); // 绑定在途
                continue;
            }
            break r;
        };
        assert!(!result.is_error, "{}", result.text);
        let snap = snapshot(&rt, &svc);
        let project = snap.missives[0]
            .project
            .clone()
            .expect("handoff 必带 project");
        let _ = std::fs::remove_dir_all(&dir);
        project
    }

    /// change `iterate-handoff-forward-dialog` 1.5：handoff 记会话自己的
    /// 归属 project（wt 会话造的信也记属主 project 节点 id，逐字不解析）。
    #[test]
    fn handoff_project_uses_session_owning_project() {
        let owning = handoff_project_of("project:///ws/proj");
        assert_eq!(owning, "project:///ws/proj", "记属主 project 节点 id");
        let fallback = handoff_project_of("project:///repos/a/foo");
        assert_eq!(fallback, "project:///repos/a/foo", "缺省口径由工厂传入");
    }

    // ---- change add-common-missive task 4.1 ----

    /// spec: The session declares the tool / The description restricts use to
    /// explicit requests：common spec 形状 —— `{title, content}` 双参、
    /// 描述限定仅在用户明确要求创建 CommonMissive 时使用、**无 prompt 面**、
    /// 过保留名。
    #[test]
    fn common_spec_is_minimal_restricted_and_reserved_safe() {
        let spec = common_spec();
        assert_eq!(spec.name, COMMON_MISSIVE);
        assert!(
            pi_shell_rs::rpc::bridge::reserved_tool_name(&spec.name).is_none(),
            "不得撞内置名/mcp__ 前缀"
        );
        assert!(
            spec.description.contains("明确要求") && spec.description.contains("CommonMissive"),
            "描述须限定只在明确要求时使用: {}",
            spec.description
        );
        assert_eq!(spec.parameters["required"], json!(["title", "content"]));
        let props = spec.parameters["properties"]
            .as_object()
            .expect("properties 是对象");
        assert_eq!(props.len(), 2, "恰双参");
        assert_eq!(props["title"]["type"], json!("string"));
        assert_eq!(props["content"]["type"], json!("string"));
        assert_eq!(spec.parameters["additionalProperties"], json!(false));
        assert!(spec.prompt_snippet.is_none(), "无 prompt 面");
        assert!(spec.prompt_guidelines.is_none(), "无 guidelines");
    }

    /// spec: A common_missive call records one missive / A successful
    /// common_missive call ends the turn：成功造且仅造一封 —— type/from/to/
    /// status/project/solution 全断言，正文原样，结果点名 id + `terminate`。
    #[test]
    fn common_executor_records_one_missive_and_ends_turn() {
        use missive_subsystem::contract::MissiveType;

        let rt = ActorRuntime::new();
        let svc = spawn_missive(&rt);
        let dir = temp_dir("common");
        bind(&svc, &dir);
        let exec = session_tool_executor(ctx_for(&rt, &svc));

        let md = "# 说明\n\n- [ ] 一条待办\n正文原样";
        let deadline = Instant::now() + Duration::from_secs(5);
        let result = loop {
            let r = exec(
                COMMON_MISSIVE,
                json!({"title": "给操作者的信", "content": md}),
            );
            if r.is_error && r.text.contains("no workspace bound") && Instant::now() < deadline {
                std::thread::sleep(Duration::from_millis(20)); // 绑定在途
                continue;
            }
            break r;
        };
        assert!(!result.is_error, "创建必须成功: {}", result.text);
        assert!(result.terminate, "成功必须收束（spec: becomes idle）");
        assert!(
            result.text.contains("操作者"),
            "结果点明交给操作者: {}",
            result.text
        );

        let snap = snapshot(&rt, &svc);
        assert_eq!(snap.missives.len(), 1, "恰好一封");
        assert!(snap.finished.is_empty());
        let m = &snap.missives[0];
        assert_eq!(m.missive_type, MissiveType::Common, "体裁 common");
        assert_eq!(m.status, Status::New, "状态 new");
        assert!(m.prev.is_none(), "无前驱");
        assert_eq!(m.from.kind, ActorType::Agent);
        let composite = composite_id(Path::new("/repos/a/foo"), "foo/pi-1");
        assert_eq!(m.from.id, composite, "from = 复合身份");
        assert_eq!(
            m.from_session.as_deref(),
            Some(composite.as_str()),
            "会话对"
        );
        assert_eq!(m.to.kind, ActorType::User);
        assert_eq!(m.to.id, OPERATOR_ID, "to = user:operator");
        assert_eq!(m.to_session, None, "操作者不是会话");
        assert_eq!(m.title, "给操作者的信");
        assert_eq!(m.content, md, "平铺正文原样存取");
        assert_eq!(
            m.project.as_deref(),
            Some(
                workspace_subsystem::contract::project_node_id(Path::new("/repos/a/foo")).as_str()
            ),
            "补填 project = ctx.project（转发前提）"
        );
        assert!(m.solution.is_none(), "solution 不填");
        assert!(
            result.text.contains(&format!("#{}", m.id)),
            "结果必须点名 id: {}",
            result.text
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// spec: A failed call stores nothing and says why / Failure leaves the
    /// turn to the model：失败点名原因、零记录、不 terminate；结构错点名
    /// 字段。
    #[test]
    fn common_failure_is_named_stores_nothing_and_keeps_the_turn() {
        let rt = ActorRuntime::new();
        let svc = spawn_missive(&rt); // 不绑工作区
        let exec = session_tool_executor(ctx_for(&rt, &svc));

        let result = exec(COMMON_MISSIVE, json!({"title": "t", "content": "c"}));
        assert!(result.is_error, "无工作区必须错误结果");
        assert!(
            result.text.contains("no workspace bound"),
            "点名原因: {}",
            result.text
        );
        assert!(
            !result.terminate,
            "失败不收束（spec: turn stays with model）"
        );

        let missing = exec(COMMON_MISSIVE, json!({"title": "t"}));
        assert!(missing.is_error, "缺 content 必须错误");
        assert!(
            missing.text.contains("content"),
            "点名字段: {}",
            missing.text
        );
        assert!(!missing.terminate);

        let wrong = exec(COMMON_MISSIVE, json!({"title": "t", "content": 42}));
        assert!(
            wrong.is_error && wrong.text.contains("content"),
            "{wrong:?}"
        );

        // 事后绑定：快照仍空 —— 失败零记录。
        let dir = temp_dir("common-unbound");
        bind(&svc, &dir);
        std::thread::sleep(Duration::from_millis(100));
        let snap = snapshot(&rt, &svc);
        assert!(snap.missives.is_empty(), "失败创建不得留记录");
        assert!(snap.finished.is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// spec: A failed call stores nothing and says why：停服路径 —— 快速
    /// 失败、不等满截止、不收束（与 ask/handoff 同口径）。
    #[test]
    fn common_stopped_service_errors_promptly() {
        let rt = ActorRuntime::new();
        let svc = spawn_missive(&rt);
        svc.kill();
        let exec = session_tool_executor(ctx_for(&rt, &svc));

        let started = Instant::now();
        let result = exec(COMMON_MISSIVE, json!({"title": "t", "content": "c"}));
        let elapsed = started.elapsed();
        assert!(result.is_error, "停服必须错误结果: {}", result.text);
        assert!(!result.terminate);
        assert!(
            elapsed < Duration::from_secs(2),
            "不得等满截止: {elapsed:?}"
        );
    }

    /// change add-common-missive 4.2：注入候选清单（ask_user + handoff +
    /// common_missive）经模板开关过滤 —— 启用模板声明含 common_missive，
    /// 禁用模板整个剔除（描述限制随候选下发给模型）。
    #[test]
    fn manifest_includes_common_missive_through_template_switch() {
        use agent_subsystem::template::{LaunchRecipe, default_template};

        let names = |recipe: &LaunchRecipe| -> Vec<String> {
            let candidates = vec![ask_user_spec(), handoff_spec(), common_spec()];
            agent_subsystem::rpc_io::filter_injected_tools(recipe, candidates)
                .into_iter()
                .map(|t| t.name)
                .collect()
        };
        let enabled = default_template().recipe();
        assert_eq!(
            names(&enabled),
            vec!["ask_user", "handoff_to_implement", "common_missive"],
            "启用模板声明 common_missive"
        );
        let mut disabled = enabled.clone();
        disabled.tools.common_missive = false;
        assert_eq!(
            names(&disabled),
            vec!["ask_user", "handoff_to_implement"],
            "禁用模板剔除 common_missive"
        );
        let spec = common_spec();
        assert!(
            spec.description.contains("CommonMissive"),
            "模型可见描述限定显式请求"
        );
    }

    /// change add-common-missive 5.1：模板 → 工具创建 → 发布行描述符 →
    /// `完成` 集成流。Default 模板启用 common_missive，工具造出的 common
    /// 行带 打开/转发/完成 描述符；`完成` 后移入历史面且只剩 打开；转发
    /// 前置（新鲜读）对该行成立（逐字节注入与记录见 missive-subsystem
    /// `common_missive_forwards_verbatim_and_records`）。
    #[test]
    fn common_missive_flows_from_template_tool_to_actions_and_complete() {
        use agent_subsystem::template::default_template;
        use missive_subsystem::contract::MissiveType;
        use missive_subsystem::forward::fresh_new_forwardable;
        use missive_subsystem::vm::MissiveDomain;

        let rt = ActorRuntime::new();
        let svc = spawn_missive(&rt);
        let dir = temp_dir("integration");
        let dom = MissiveDomain::spawn(Some(svc.clone()));
        assert!(dom.bind_workspace(dir.clone()), "绑定命令受理");
        let deadline = Instant::now() + Duration::from_secs(5);
        while dom.view().is_none() && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(10));
        }
        assert!(dom.view().is_some(), "绑定推送落镜像");

        // 模板开关决定注入清单：Default 启用 common_missive，关闭则剔除。
        let recipe = default_template().recipe();
        let candidates = vec![ask_user_spec(), handoff_spec(), common_spec()];
        let names: Vec<String> =
            agent_subsystem::rpc_io::filter_injected_tools(&recipe, candidates.clone())
                .into_iter()
                .map(|t| t.name)
                .collect();
        assert!(
            names.iter().any(|n| n == COMMON_MISSIVE),
            "Default 模板声明 common_missive: {names:?}"
        );
        let mut off = recipe.clone();
        off.tools.common_missive = false;
        assert!(
            !agent_subsystem::rpc_io::filter_injected_tools(&off, candidates)
                .iter()
                .any(|t| t.name == COMMON_MISSIVE),
            "禁用模板剔除 common_missive"
        );

        let exec = session_tool_executor(ctx_for(&rt, &svc));
        let deadline = Instant::now() + Duration::from_secs(5);
        let first = loop {
            let r = exec(
                COMMON_MISSIVE,
                json!({"title": "第一封", "content": "正文甲"}),
            );
            if r.is_error && r.text.contains("no workspace bound") && Instant::now() < deadline {
                std::thread::sleep(Duration::from_millis(20));
                continue;
            }
            break r;
        };
        assert!(!first.is_error, "{}", first.text);
        let second = exec(
            COMMON_MISSIVE,
            json!({"title": "第二封", "content": "正文乙"}),
        );
        assert!(!second.is_error, "{}", second.text);

        let wait_for = |cond: &dyn Fn(&MissiveSnapshot) -> bool| {
            let deadline = Instant::now() + Duration::from_secs(5);
            while Instant::now() < deadline {
                if dom.view().is_some_and(|v| cond(&v)) {
                    return true;
                }
                std::thread::sleep(Duration::from_millis(10));
            }
            false
        };
        assert!(wait_for(&|v| v.missives.len() == 2), "两封落行动面");

        let labels = |m: &missive_subsystem::contract::MissiveInfo| -> Vec<String> {
            m.actions.iter().map(|d| d.label.clone()).collect()
        };
        let view = dom.view().expect("view");
        let first_row = view
            .missives
            .iter()
            .find(|m| m.title == "第一封")
            .expect("第一封在行动面");
        assert_eq!(first_row.missive_type, MissiveType::Common);
        assert_eq!(first_row.status, Status::New);
        assert_eq!(labels(first_row), vec!["打开", "转发", "完成"]);
        let second_row = view
            .missives
            .iter()
            .find(|m| m.title == "第二封")
            .expect("第二封在行动面");
        assert_eq!(labels(second_row), vec!["打开", "转发", "完成"]);
        let second_id = second_row.id;

        // 转发前置：工具造出的 common-new 行通过新鲜读（可转发）。
        assert!(
            rt.handle()
                .block_on(fresh_new_forwardable(&svc, second_id))
                .expect("读")
                .is_some(),
            "common-new 可转发"
        );

        // 完成 → 历史面 PhaseDone，离开活跃面，行描述符只剩 打开。
        assert!(dom.complete(second_id), "完成命令受理");
        assert!(
            wait_for(&|v| v
                .finished
                .iter()
                .any(|m| m.id == second_id && m.status == Status::PhaseDone)),
            "完成 → 历史面 PhaseDone"
        );
        let view = dom.view().expect("view");
        assert!(
            !view.missives.iter().any(|m| m.id == second_id),
            "离开活跃面"
        );
        let finished_row = view
            .finished
            .iter()
            .find(|m| m.id == second_id)
            .expect("已完成行");
        assert_eq!(labels(finished_row), vec!["打开"], "完成行只带 打开");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// task 2.2：停服路径 —— 快速失败、不等满截止、不收束（与 ask 同口径）。
    #[test]
    fn handoff_stopped_service_errors_promptly() {
        let rt = ActorRuntime::new();
        let svc = spawn_missive(&rt);
        svc.kill();
        let exec = session_tool_executor(ctx_for(&rt, &svc));

        let started = Instant::now();
        let result = exec(HANDOFF, json!({"title": "t", "content": "c"}));
        let elapsed = started.elapsed();
        assert!(result.is_error, "停服必须错误结果: {}", result.text);
        assert!(!result.terminate);
        assert!(
            elapsed < Duration::from_secs(2),
            "不得等满截止: {elapsed:?}"
        );
    }
}
