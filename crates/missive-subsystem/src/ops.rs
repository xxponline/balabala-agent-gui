//! 结构化操作规格（change add-missive-subsystem design D8/D9）。
//!
//! 每个书信操作的 [`OpSpec`] 都由它的请求类型派生（`app_core::schemars`）—— schema
//! 文档与校验类型同源，不会漂移。debug 视图按这里的表列出操作、取 JSON
//! 模板、校验并分发；未来 agent 工具复用同一份规格与同一个校验器。
//!
//! 校验是**形状级**的（spec: op-schema / Schema validation is shape-only）：
//! 业务不变量（前驱状态、链条线性、删除前置）由服务在存储侧拒绝。

use app_core::schema::{FieldError, OpSpec, validate};
use app_core::schemars;
use app_core::schemars::JsonSchema;
use app_core::serde::Serialize;
use app_core::serde_json::Value;

use crate::contract::{
    ClaimReq, CompleteReq, CreateReq, DeleteReq, FinalizeReq, KIND_CLAIM, KIND_COMPLETE,
    KIND_CREATE, KIND_DELETE, KIND_FINALIZE, KIND_UPDATE, UpdateReq,
};

/// 全部暴露给结构化调用的书信操作（顺序 = 下拉菜单顺序）。
pub fn op_specs() -> Vec<OpSpec> {
    vec![
        OpSpec {
            op: KIND_CREATE,
            description: "Create a missive (optionally continuing a chain)",
            schema: schema_of::<CreateReq>(),
        },
        OpSpec {
            op: KIND_UPDATE,
            description: "Edit a missive's content fields (status moves are separate verbs)",
            schema: schema_of::<UpdateReq>(),
        },
        OpSpec {
            op: KIND_CLAIM,
            description: "Claim a new missive (new -> processing)",
            schema: schema_of::<ClaimReq>(),
        },
        OpSpec {
            op: KIND_COMPLETE,
            description: "Complete a phase (new|processing -> PhaseDone)",
            schema: schema_of::<CompleteReq>(),
        },
        OpSpec {
            op: KIND_FINALIZE,
            description: "Finalize the tail of a chain (PhaseDone -> Done)",
            schema: schema_of::<FinalizeReq>(),
        },
        OpSpec {
            op: KIND_DELETE,
            description: "Delete a Done missive together with its whole chain",
            schema: schema_of::<DeleteReq>(),
        },
    ]
}

/// 按操作 id 取规格。
pub fn spec_for(op: &str) -> Option<OpSpec> {
    op_specs().into_iter().find(|spec| spec.op == op)
}

/// 操作 id 对应的手写 JSON 起始模板（debug 视图预填）。
pub fn template_for(op: &str) -> &'static str {
    match op {
        KIND_CREATE => {
            r#"{
  "title": "Review the parser change",
  "content": "Please check the new tokenizer path.",
  "from": { "type": "agent", "id": "agent-1" },
  "to": { "type": "user", "id": "operator" },
  "solution": "solution:///tmp/workspace/sol",
  "project": "project:///tmp/workspace/sol",
  "prev": null
}"#
        }
        KIND_UPDATE => {
            r#"{
  "id": 1,
  "title": "Updated title"
}"#
        }
        KIND_CLAIM => r#"{ "id": 1 }"#,
        KIND_COMPLETE => r#"{ "id": 1 }"#,
        KIND_FINALIZE => r#"{ "id": 1 }"#,
        KIND_DELETE => r#"{ "id": 1 }"#,
        _ => "{}",
    }
}

/// 校验通过后的强类型请求（debug 视图据此分发到对应 verb）。
#[derive(Clone, Debug, PartialEq)]
pub enum ParsedRequest {
    Create(CreateReq),
    Update(UpdateReq),
    Claim(ClaimReq),
    Complete(CompleteReq),
    Finalize(FinalizeReq),
    Delete(DeleteReq),
}

/// 按操作 id 校验手写 JSON 并产出强类型请求。
///
/// 未知操作 id 视为字段级错误（debug 视图不会发出这种 id，防防御性）。
pub fn parse(op: &str, raw: &str) -> Result<ParsedRequest, Vec<FieldError>> {
    let Some(spec) = spec_for(op) else {
        return Err(vec![FieldError {
            path: String::new(),
            message: format!("unknown operation: {op}"),
        }]);
    };
    match spec.op {
        KIND_CREATE => validate::<CreateReq>(&spec, raw).map(ParsedRequest::Create),
        KIND_UPDATE => validate::<UpdateReq>(&spec, raw).map(ParsedRequest::Update),
        KIND_CLAIM => validate::<ClaimReq>(&spec, raw).map(ParsedRequest::Claim),
        KIND_COMPLETE => validate::<CompleteReq>(&spec, raw).map(ParsedRequest::Complete),
        KIND_FINALIZE => validate::<FinalizeReq>(&spec, raw).map(ParsedRequest::Finalize),
        KIND_DELETE => validate::<DeleteReq>(&spec, raw).map(ParsedRequest::Delete),
        other => Err(vec![FieldError {
            path: String::new(),
            message: format!("unknown operation: {other}"),
        }]),
    }
}

fn schema_of<T: JsonSchema + Serialize>() -> Value {
    app_core::serde_json::to_value(app_core::schemars::schema_for!(T)).unwrap_or(Value::Null)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 2.1: 每个请求类型都产出含全部字段的 schema 文档。
    #[test]
    fn schemas_list_every_request_field() {
        let create = schema_of::<CreateReq>();
        let text = create.to_string();
        for field in [
            "title", "content", "from", "to", "solution", "project", "prev",
        ] {
            assert!(text.contains(&format!("\"{field}\"")), "CreateReq.{field}");
        }
        let update = schema_of::<UpdateReq>().to_string();
        for field in [
            "id", "title", "content", "from", "to", "solution", "project",
        ] {
            assert!(
                update.contains(&format!("\"{field}\"")),
                "UpdateReq.{field}"
            );
        }
        assert!(schema_of::<FinalizeReq>().to_string().contains("\"id\""));
    }

    /// 2.1 / 6.1: 规格表覆盖全部暴露操作，且每个都有模板。
    #[test]
    fn every_operation_has_a_spec_and_template() {
        let specs = op_specs();
        assert_eq!(specs.len(), 6);
        for spec in specs {
            assert!(
                !spec.description.is_empty(),
                "{} has a description",
                spec.op
            );
            assert!(spec_for(spec.op).is_some(), "{} resolvable", spec.op);
            assert_ne!(template_for(spec.op), "{}", "{} has a template", spec.op);
            assert!(
                spec.schema.get("properties").is_some(),
                "{} schema has properties",
                spec.op
            );
        }
    }

    /// 6.1: 合法 JSON → 强类型请求；非法 JSON → 字段错误；未知 op → 错误。
    #[test]
    fn parse_dispatches_by_op_and_reports_field_errors() {
        assert_eq!(
            parse(KIND_CLAIM, r#"{"id": 7}"#).expect("valid"),
            ParsedRequest::Claim(ClaimReq { id: 7 })
        );
        let errors = parse(KIND_CREATE, r#"{"title":"x"}"#).expect_err("missing fields");
        assert!(
            errors.iter().any(|e| e.path == "content"),
            "names a missing field: {errors:?}"
        );
        let errors = parse("missive.unknown", "{}").expect_err("unknown op");
        assert!(errors[0].message.contains("unknown operation"));
    }

    /// 6.1: `UpdateReq` 只接受内容字段（状态不进 update 的 schema）。
    #[test]
    fn update_schema_has_no_status_field() {
        let text = schema_of::<UpdateReq>().to_string();
        assert!(
            !text.contains("\"status\""),
            "status moves via separate verbs"
        );
    }
}
