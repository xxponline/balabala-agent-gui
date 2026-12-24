//! 表单提交组包（add-structured-ask-questions 3.3，vm `ask_questions`
//! 模块）：**全答校验**（任一题空 → 点名缺答题、不派发）+ **平铺对账
//! 组包**（逐题 index+title+答案；共享 context 不进，spec: the shared
//! context SHALL NOT appear in it）。校验与组包同处一处 —— 视图提交口
//! 只管读框、派发，判定不散落。

use app_core::contract::missive_content::{AckItem, AskPayload, compose_ack};

/// 全答校验 + 组包。
///
/// 输入: `payload` — 该成员的 ask 载荷（渲染同源）；`answers` — 逐题
/// 自答框文本（按题序）。
/// 输出: `Ok` = 平铺对账文本（既有 submit 端口的载荷）；`Err` = 点名
/// 缺答题的文案（调用方**不派发**，spec: nothing SHALL be dispatched and
/// the form SHALL name the questions lacking an answer）。
pub fn compose_form(payload: &AskPayload, answers: &[String]) -> Result<String, String> {
    // 防御：视图按同一 payload 渲染，长度必合；不静默兜。
    if answers.len() != payload.questions.len() {
        return Err(format!(
            "answers {} do not match questions {}",
            answers.len(),
            payload.questions.len()
        ));
    }

    let mut empty = Vec::new();
    for (ix, (question, answer)) in payload.questions.iter().zip(answers).enumerate() {
        if answer.trim().is_empty() {
            empty.push(format!("第 {} 题 {}", ix + 1, question_label(question)));
        }
    }
    if !empty.is_empty() {
        return Err(format!("{}未作答", empty.join("、")));
    }

    let items: Vec<AckItem> = payload
        .questions
        .iter()
        .zip(answers)
        .enumerate()
        .map(|(ix, (question, answer))| AckItem {
            // 展示标签缺省按位补号（与 ask_user 宿主侧同一规则）。
            index: question
                .index
                .clone()
                .unwrap_or_else(|| (ix + 1).to_string()),
            title: question.title.clone(),
            answer: answer.clone(),
        })
        .collect();
    Ok(compose_ack(&items))
}

/// 题目标签：有 index 用 `[index] title`，否则裸 title。
fn question_label(question: &app_core::contract::missive_content::QuestionItem) -> String {
    match question.index.as_deref() {
        Some(index) => format!("[{index}] {}", question.title),
        None => question.title.clone(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use app_core::contract::missive_content::QuestionItem;

    fn payload() -> AskPayload {
        AskPayload {
            context: Some("共享背景".to_string()),
            questions: vec![
                QuestionItem {
                    index: Some("1".to_string()),
                    title: "选哪个方案？".to_string(),
                    content: "正文 A".to_string(),
                    suggestions: Some(vec!["方案 A".to_string(), "方案 B".to_string()]),
                },
                QuestionItem {
                    index: None,
                    title: "何时合并？".to_string(),
                    content: "正文 B".to_string(),
                    suggestions: None,
                },
            ],
        }
    }

    /// 3.3: 任一题空 → 拒绝并点名缺答题（不派发由调用方依 Err 执行）。
    #[test]
    fn empty_answer_names_the_missing_questions() {
        let payload = payload();
        let err = compose_form(&payload, &["方案 A".to_string(), "  ".to_string()])
            .expect_err("第 2 题空必须拒绝");
        assert!(err.contains("第 2 题"), "点名题号: {err}");
        assert!(err.contains("何时合并？"), "点名题面: {err}");
        assert!(!err.contains("第 1 题"), "已答题不点名: {err}");

        let err =
            compose_form(&payload, &["".to_string(), "".to_string()]).expect_err("全空必须拒绝");
        assert!(err.contains("第 1 题") && err.contains("第 2 题"), "{err}");
    }

    /// 3.3: 组包内容 = 平铺对账（逐题 index+title+答案、缺省 index 按位
    /// 补号、context 不进）。
    #[test]
    fn composes_flat_reconciliation_without_context() {
        let payload = payload();
        let text =
            compose_form(&payload, &["方案 A".to_string(), "明天".to_string()]).expect("全答通过");
        assert!(text.starts_with("[1] 选哪个方案？\n方案 A"), "{text}");
        assert!(
            text.contains("[2] 何时合并？\n明天"),
            "缺省 index 补号: {text}"
        );
        assert!(!text.contains("共享背景"), "context 不进对账: {text}");

        // 组包产物必过体裁校验器（格式单一来源的回环）。
        app_core::contract::missive_content::validate(
            app_core::contract::missive::MissiveType::AckQuestions,
            &text,
        )
        .expect("composed text passes ack validation");
    }

    /// 3.3: 长度不合（防御臂）→ 点名。
    #[test]
    fn mismatched_answer_count_is_named() {
        let err = compose_form(&payload(), &["仅一题".to_string()]).expect_err("长度不合");
        assert!(err.contains("do not match"), "{err}");
    }
}
