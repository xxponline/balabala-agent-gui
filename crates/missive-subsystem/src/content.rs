//! content 载荷校验（change add-structured-ask-questions design D4）。
//!
//! "type 与 content 同构" 是服务侧数据完整性不变量：每个体裁一份校验器，
//! schema 文档与校验同源（`app_core::schemars` 派生 + `app_core::schema::validate` —— 与
//! [`crate::ops`] 同一范式）。detail-content 渲染端复用这里的解析
//! （design D4），不另写第二套。
//!
//! - `ask_questions`：content = JSON 对象 `{context?, questions[]}`，经
//!   [`parse_ask`] 结构校验，字段路径点名到 `questions[i].title`；
//! - `ack_questions`：content = 平铺对账文本（格式由 [`compose_ack`] 定义，
//!   校验是文本扫描 —— 它不是 JSON，不走 app_core::schema 的 JSON 通路）；
//! - `common` / `handoff_to_implement`：裸文本，永不校验（v1 老数据零迁移
//!   兼容；change add-handoff-to-implement D1 与 `common` 同列）。
//!
//! 已知格式约束（平铺文本的固有歧义）：答案文本若独占一行且形如
//! `[<index>] <title>` 题头，会被对账扫描视作下一题的题头 —— 表单侧的
//! 答案是自由短文本，实践中不触发；规范上答案不应逐字复述题头行。

use app_core::schema::{FieldError, OpSpec, validate as shape_validate};
use app_core::schemars;
use app_core::schemars::JsonSchema;
use app_core::serde::{Deserialize, Serialize};
use app_core::serde_json::Value;

use crate::contract::MissiveType;

/// `ask_questions` 载荷：共享上下文（可选）+ 问题数组。
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(crate = "app_core::serde")]
pub struct AskPayload {
    /// 共享上下文（渲染时题前展示一次；不进对账文本）。
    pub context: Option<String>,
    /// 问题数组（至少一题）。
    pub questions: Vec<QuestionItem>,
}

/// 单个问题条目。
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(crate = "app_core::serde")]
pub struct QuestionItem {
    /// 展示标签（宿主可按位补 `"1"`、`"2"`…；仅展示，不作键）。
    pub index: Option<String>,
    /// 标题（一行）。
    pub title: String,
    /// 正文（markdown）。
    pub content: String,
    /// 单选预设（纯字符串数组）。
    pub suggestions: Option<Vec<String>>,
}

/// `ask_questions` 的 JSON Schema —— 文档与校验同源（同一类型派生）。
pub fn ask_schema() -> Value {
    app_core::serde_json::to_value(app_core::schemars::schema_for!(AskPayload)).unwrap_or(Value::Null)
}

/// 各体裁的内容规格（schema 从类型派生；`common` 无规格 = 不校验）。
///
/// debug 视图 / 结构化调用可用它列出体裁的内容形状；服务写路径直接走
/// [`validate`]。
pub fn content_spec(missive_type: MissiveType) -> Option<OpSpec> {
    match missive_type {
        MissiveType::AskQuestions => Some(OpSpec {
            op: "content.ask_questions",
            description: "Structured questions payload: {context?, questions[]}",
            schema: ask_schema(),
        }),
        // 对账文本不是 JSON：规格只给形状说明，校验走文本扫描（见 validate_ack）。
        MissiveType::AckQuestions => Some(OpSpec {
            op: "content.ack_questions",
            description: "Flat reconciliation text: [index] title blocks, each with an answer",
            schema: Value::String("flat text".into()),
        }),
        MissiveType::Common => None,
        // 平铺裸文本，无规格 = 不校验（change add-handoff-to-implement D1）。
        MissiveType::HandoffToImplement => None,
    }
}

/// 按体裁校验 content（服务写路径收口；`common` / `handoff_to_implement`
/// 永不校验）。
///
/// 输出：`Ok(())` 或**全部**字段级错误（路径点名到具体条目，非首个即停）。
pub fn validate(missive_type: MissiveType, content: &str) -> Result<(), Vec<FieldError>> {
    match missive_type {
        MissiveType::Common | MissiveType::HandoffToImplement => Ok(()),
        MissiveType::AskQuestions => parse_ask(content).map(|_| ()),
        MissiveType::AckQuestions => validate_ack(content),
    }
}

/// 校验并解析 `ask_questions` 载荷（detail-content 渲染端复用同一校验器）。
pub fn parse_ask(content: &str) -> Result<AskPayload, Vec<FieldError>> {
    let spec = content_spec(MissiveType::AskQuestions).expect("ask spec exists");
    let payload = shape_validate::<AskPayload>(&spec, content)?;
    if payload.questions.is_empty() {
        return Err(vec![FieldError {
            path: "questions".to_string(),
            message: "at least one question is required".to_string(),
        }]);
    }
    Ok(payload)
}

/// 对账文本的一题（[`compose_ack`] 的输入）。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AckItem {
    /// 展示标签（非空；与题头两侧 trim 后一致）。
    pub index: String,
    /// 标题（非空，单行）。
    pub title: String,
    /// 答案文本（提交时已保证非空）。
    pub answer: String,
}

/// 组合平铺对账文本 —— 格式的单一来源（组合器与校验器同住本模块，
/// detail-content 表单复用）。
///
/// 格式：每题 `[<index>] <title>` 题头行 + 答案文本（可多行），块间空行
/// 分隔。组合结果保证通过 [`validate_ack`]。
pub fn compose_ack(items: &[AckItem]) -> String {
    items
        .iter()
        .map(|item| {
            format!(
                "[{}] {}\n{}",
                item.index.trim(),
                item.title.trim(),
                item.answer.trim()
            )
        })
        .collect::<Vec<_>>()
        .join("\n\n")
}

/// 校验 `ack_questions` 平铺对账文本：非空、以题头起、每题有答案。
fn validate_ack(content: &str) -> Result<(), Vec<FieldError>> {
    if content.trim().is_empty() {
        return Err(vec![FieldError {
            path: String::new(),
            message: "ack content must not be empty".to_string(),
        }]);
    }

    let mut errors = Vec::new();
    // (题头, 答案行数) —— 按出现顺序。
    let mut blocks: Vec<(String, usize)> = Vec::new();
    let mut preamble: Option<String> = None;
    for line in content.lines() {
        if let Some((index, title)) = ack_header(line) {
            blocks.push((format!("[{index}] {title}"), 0));
        } else if let Some(last) = blocks.last_mut() {
            if !line.trim().is_empty() {
                last.1 += 1;
            }
        } else if preamble.is_none() && !line.trim().is_empty() {
            preamble = Some(line.trim().to_string());
        }
    }

    if blocks.is_empty() {
        errors.push(FieldError {
            path: String::new(),
            message: "no question header `[index] title` found".to_string(),
        });
    } else if let Some(text) = preamble {
        errors.push(FieldError {
            path: String::new(),
            message: format!(
                "expected a question header `[index] title`, found text before the first header: {text}"
            ),
        });
    }
    for (header, answers) in &blocks {
        if *answers == 0 {
            errors.push(FieldError {
                path: String::new(),
                message: format!("question {header} has no answer"),
            });
        }
    }

    if errors.is_empty() {
        Ok(())
    } else {
        Err(errors)
    }
}

/// 题头行：`[<index>] <title>`（两侧 trim 后均非空才算题头）。
fn ack_header(line: &str) -> Option<(&str, &str)> {
    let rest = line.strip_prefix('[')?;
    let (index, rest) = rest.split_once("] ")?;
    let index = index.trim();
    let title = rest.trim();
    if index.is_empty() || title.is_empty() {
        return None;
    }
    Some((index, title))
}

#[cfg(test)]
mod tests {
    use super::*;

    const VALID_ASK: &str = r#"{
        "context": "背景说明",
        "questions": [
            {"index": "1", "title": "用哪个方案？", "content": "正文 A",
             "suggestions": ["方案 A", "方案 B"]},
            {"title": "何时合并？", "content": "正文 B"}
        ]
    }"#;

    /// 1.3: 合法载荷解析出全部字段（含缺省 index / 无 suggestions 的条目）。
    #[test]
    fn ask_payload_parses_all_fields() {
        let payload = parse_ask(VALID_ASK).expect("valid ask payload");
        assert_eq!(payload.context.as_deref(), Some("背景说明"));
        assert_eq!(payload.questions.len(), 2);
        let first = &payload.questions[0];
        assert_eq!(first.index.as_deref(), Some("1"));
        assert_eq!(first.title, "用哪个方案？");
        assert_eq!(
            first.suggestions.as_deref(),
            Some(&["方案 A".to_string(), "方案 B".to_string()][..])
        );
        let second = &payload.questions[1];
        assert_eq!(second.index, None, "index 缺省可解析");
        assert_eq!(second.suggestions, None);
    }

    /// 1.3: schema 文档与校验同源 —— 同一类型派生，覆盖全部字段。
    #[test]
    fn ask_schema_documents_every_field() {
        let text = ask_schema().to_string();
        for field in ["context", "questions", "index", "title", "content", "suggestions"] {
            assert!(text.contains(&format!("\"{field}\"")), "schema 缺 {field}");
        }
    }

    /// 1.3: 缺 questions → 点名字段路径。
    #[test]
    fn ask_rejects_missing_questions_naming_field() {
        let errors = parse_ask(r#"{"context": "x"}"#).expect_err("no questions");
        assert_eq!(errors[0].path, "questions", "{errors:?}");
        assert!(errors[0].message.contains("missing"), "{errors:?}");
    }

    /// 1.3: 条目缺 title → 点名到具体下标（questions[1].title）。
    #[test]
    fn ask_rejects_item_missing_title_naming_index() {
        let errors = parse_ask(
            r#"{"questions": [
                {"title": "ok", "content": "c"},
                {"content": "c2"}
            ]}"#,
        )
        .expect_err("second item lacks title");
        assert_eq!(errors[0].path, "questions[1].title", "{errors:?}");
    }

    /// 1.3: 类型不符 → 点名路径（context / suggestions 元素下标）。
    #[test]
    fn ask_rejects_wrong_types_naming_paths() {
        let errors = parse_ask(r#"{"context": 7, "questions": []}"#).expect_err("bad context");
        assert!(errors.iter().any(|e| e.path == "context"), "{errors:?}");

        let errors = parse_ask(
            r#"{"questions": [{"title": "t", "content": "c",
                 "suggestions": ["ok", 42]}]}"#,
        )
        .expect_err("bad suggestion element");
        assert_eq!(errors[0].path, "questions[0].suggestions[1]", "{errors:?}");
    }

    /// 1.3: 空 questions 数组被拒（ask 体裁必须真的有问题）。
    #[test]
    fn ask_rejects_empty_questions() {
        let errors = parse_ask(r#"{"questions": []}"#).expect_err("empty");
        assert_eq!(errors[0].path, "questions");
        assert!(errors[0].message.contains("at least one"), "{errors:?}");
    }

    /// 1.3: 非 JSON → 整份输入级错误（空路径）。
    #[test]
    fn ask_rejects_non_json_content() {
        let errors = parse_ask("不是 JSON").expect_err("not json");
        assert!(errors[0].path.is_empty(), "{errors:?}");
        assert!(errors[0].message.contains("invalid JSON"), "{errors:?}");
    }

    /// 1.3: common 永不校验（裸文本原样通过，含空串）。
    #[test]
    fn common_content_never_validates() {
        assert!(validate(MissiveType::Common, "").is_ok());
        assert!(validate(MissiveType::Common, "任意\n文本 [1] 似题头").is_ok());
    }

    /// change add-handoff-to-implement 1.1（spec: Handoff content is stored
    /// verbatim）：handoff 正文是平铺 md 裸文本，与 `common` 同列 ——
    /// 任意文本（含空串、题头样文本）原样通过、无规格。
    #[test]
    fn handoff_content_is_plain_text_and_never_validates() {
        assert!(content_spec(MissiveType::HandoffToImplement).is_none(), "无规格");
        assert!(validate(MissiveType::HandoffToImplement, "").is_ok());
        let md = "# 任务\n\n- [ ] 第一步\n任意 [1] 似题头";
        assert!(validate(MissiveType::HandoffToImplement, md).is_ok());
        // 对照：typed 体裁仍走各自校验器（分派不被新词破坏）。
        assert!(validate(MissiveType::AskQuestions, "{}").is_err());
    }

    /// 1.3: 按体裁分派校验器。
    #[test]
    fn validate_dispatches_by_type() {
        assert!(validate(MissiveType::AskQuestions, VALID_ASK).is_ok());
        assert!(validate(MissiveType::AskQuestions, "{}").is_err());
        let ack = compose_ack(&[AckItem {
            index: "1".into(),
            title: "用哪个方案？".into(),
            answer: "方案 A".into(),
        }]);
        assert!(validate(MissiveType::AckQuestions, &ack).is_ok());
        assert!(validate(MissiveType::AckQuestions, "裸答案无题头").is_err());
    }

    /// 1.3: compose → validate 往返（格式单一来源：组合器产出必过校验器）。
    #[test]
    fn composed_ack_passes_validation() {
        let items = vec![
            AckItem {
                index: "1".into(),
                title: "用哪个方案？".into(),
                answer: "方案 A\n细节补充两行".into(),
            },
            AckItem {
                index: "2".into(),
                title: "何时合并？".into(),
                answer: "明天".into(),
            },
        ];
        let text = compose_ack(&items);
        assert!(text.starts_with("[1] 用哪个方案？\n"), "{text}");
        validate(MissiveType::AckQuestions, &text).expect("composed text validates");
    }

    /// 1.3: 对账文本拒空 / 拒无题头 / 拒题头无答案 / 拒题头前正文。
    #[test]
    fn ack_validation_rejects_malformed_texts() {
        let empty =
            validate(MissiveType::AckQuestions, "   ").expect_err("empty is rejected");
        assert!(empty[0].message.contains("empty"), "{empty:?}");

        let no_header =
            validate(MissiveType::AckQuestions, "裸文本").expect_err("no header");
        assert!(no_header[0].message.contains("no question header"), "{no_header:?}");

        let no_answer = validate(
            MissiveType::AckQuestions,
            "[1] 有题无答\n\n[2] 有题有答\n答案",
        )
        .expect_err("first block lacks answer");
        assert!(
            no_answer[0].message.contains("[1] 有题无答 has no answer"),
            "{no_answer:?}"
        );

        let preamble =
            validate(MissiveType::AckQuestions, "前置说明\n[1] 题\n答").expect_err("preamble");
        assert!(preamble[0].message.contains("before the first header"), "{preamble:?}");
    }

    /// 1.3: content_spec 覆盖两个 typed 体裁，common / handoff 无规格。
    #[test]
    fn content_specs_cover_typed_missives() {
        let ask = content_spec(MissiveType::AskQuestions).expect("ask spec");
        assert_eq!(ask.op, "content.ask_questions");
        assert!(ask.schema.get("properties").is_some());
        let ack = content_spec(MissiveType::AckQuestions).expect("ack spec");
        assert_eq!(ack.op, "content.ack_questions");
        assert!(content_spec(MissiveType::Common).is_none(), "common 不校验");
        assert!(
            content_spec(MissiveType::HandoffToImplement).is_none(),
            "handoff 不校验"
        );
    }
}
