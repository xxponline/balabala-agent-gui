//! `op-schema` — 中立结构化操作层 (change add-missive-service design D1).
//!
//! 每个可被结构化调用的操作由一份 [`OpSpec`] 描述：稳定操作 id、人类可读
//! 描述、以及从请求类型派生出的 JSON Schema 文档。手写 JSON 经
//! [`validate`] 先做**形状校验**（结构/类型，产出带字段路径的
//! [`FieldError`]），通过后再反序列化为操作的强类型请求。
//!
//! 本 crate **不认识任何具体操作**，也**不依赖 schemars**：schema 文档由
//! 持有请求类型的服务 crate 用 `schemars` 派生后填入，校验器只消费
//! `serde_json::Value`。这样 debug 工具与将来的 agent 工具调用共享同一份
//! 规格与同一个校验器，而零依赖的 `contracts`/`service-core` 仍保持零依赖。
//!
//! **形状校验只查结构与类型**：业务不变量（例如"前驱必须已完成"）属于
//! 执行服务，校验器不替它判断，也不会因为业务非法而报字段错误。

use serde::de::DeserializeOwned;
use serde_json::Value;

/// 一个可结构化调用的操作规格。
#[derive(Clone, Debug, PartialEq)]
pub struct OpSpec {
    /// 稳定操作 id（例如 `missive.create`）。
    pub op: &'static str,
    /// 菜单/帮助显示的操作说明。
    pub description: &'static str,
    /// 从请求类型派生出的 JSON Schema 文档。
    pub schema: Value,
}

/// 单字段校验错误：定位到具体字段路径 + 失败原因。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FieldError {
    /// 出错字段路径（顶层字段即字段名；嵌套为 `a.b`，数组为 `a[0]`）。
    /// JSON 解析级错误路径为空（错误在整份输入而非某个字段）。
    pub path: String,
    /// 失败原因（可读文案）。
    pub message: String,
}

impl std::fmt::Display for FieldError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        if self.path.is_empty() {
            f.write_str(&self.message)
        } else {
            write!(f, "{}: {}", self.path, self.message)
        }
    }
}

/// 按操作的 schema 校验并反序列化手写 JSON。
///
/// 功能：JSON 解析 → 形状校验（结构/类型）→ 反序列化为 `T`。
/// 输入：`op` — 操作规格（含 schema 文档）；`raw` — 手写 JSON 文本。
/// 输出：合法时返回强类型请求；否则返回**全部**字段级错误（非首个即停）。
/// JSON 文本本身不可解析时返回单条路径为空的错误。
pub fn validate<T: DeserializeOwned>(op: &OpSpec, raw: &str) -> Result<T, Vec<FieldError>> {
    let value: Value = serde_json::from_str(raw).map_err(|e| {
        vec![FieldError {
            path: String::new(),
            message: format!("invalid JSON: {e}"),
        }]
    })?;
    let mut errors = Vec::new();
    check(&op.schema, &op.schema, &value, "", &mut errors);
    if !errors.is_empty() {
        return Err(errors);
    }
    // 形状已通过时这一步几乎不会失败；若派生 schema 与类型不一致仍给出
    // 明确错误（而不是 panic）。
    serde_json::from_value(value).map_err(|e| {
        vec![FieldError {
            path: String::new(),
            message: e.to_string(),
        }]
    })
}

/// 递归形状校验。`root` 用于解析本地 `$ref`。
fn check(root: &Value, schema: &Value, value: &Value, path: &str, errors: &mut Vec<FieldError>) {
    // bool schema：true = 任意，false = 不可能。
    match schema {
        Value::Bool(true) => return,
        Value::Bool(false) => {
            push(errors, path, "no value is allowed here");
            return;
        }
        Value::Object(_) => {}
        _ => return,
    }

    // 本地引用（schemars 的 `#/$defs/Name`）。
    if let Some(reference) = schema.get("$ref").and_then(Value::as_str) {
        if let Some(resolved) = resolve_ref(root, reference) {
            check(root, resolved, value, path, errors);
        }
        return;
    }

    // anyOf / oneOf：命中任一分支即通过；全不中只报一条（避免噪音爆炸）。
    for key in ["anyOf", "oneOf"] {
        if let Some(branches) = schema.get(key).and_then(Value::as_array) {
            let matched = branches.iter().any(|branch| {
                let mut branch_errors = Vec::new();
                check(root, branch, value, path, &mut branch_errors);
                branch_errors.is_empty()
            });
            if !matched {
                push(errors, path, "does not match any allowed shape");
            }
            return;
        }
    }

    if let Some(branches) = schema.get("allOf").and_then(Value::as_array) {
        for branch in branches {
            check(root, branch, value, path, errors);
        }
        return;
    }

    if let Some(expected) = schema.get("type")
        && !matches_type(expected, value)
    {
        push(
            errors,
            path,
            &format!(
                "expected {}, found {}",
                type_label(expected),
                kind_of(value)
            ),
        );
        return;
    }

    if let Some(allowed) = schema.get("enum").and_then(Value::as_array)
        && !allowed.iter().any(|candidate| candidate == value)
    {
        push(errors, path, "value is not one of the allowed values");
        return;
    }
    if let Some(expected) = schema.get("const")
        && expected != value
    {
        push(errors, path, "value does not match the required constant");
        return;
    }

    if let Some(object) = value.as_object() {
        if let Some(required) = schema.get("required").and_then(Value::as_array) {
            for key in required.iter().filter_map(Value::as_str) {
                if !object.contains_key(key) {
                    push(&mut *errors, &child(path, key), "missing required field");
                }
            }
        }
        if let Some(properties) = schema.get("properties").and_then(Value::as_object) {
            for (key, subschema) in properties {
                if let Some(child_value) = object.get(key) {
                    check(root, subschema, child_value, &child(path, key), errors);
                }
            }
        }
        // additionalProperties 不校验：形状校验取宽松面（serde 反序列化
        // 决定是否为未知字段报错）。
    }

    if let Some(items) = schema.get("items")
        && let Some(array) = value.as_array()
    {
        for (ix, item) in array.iter().enumerate() {
            check(root, items, item, &format!("{path}[{ix}]"), errors);
        }
    }
}

fn push(errors: &mut Vec<FieldError>, path: &str, message: &str) {
    errors.push(FieldError {
        path: path.to_string(),
        message: message.to_string(),
    });
}

fn child(path: &str, key: &str) -> String {
    if path.is_empty() {
        key.to_string()
    } else {
        format!("{path}.{key}")
    }
}

/// 解析 JSON Pointer 形式的本地引用（`#/$defs/Name`、`#/definitions/Name`）。
fn resolve_ref<'a>(root: &'a Value, reference: &str) -> Option<&'a Value> {
    let pointer = reference.strip_prefix('#')?;
    root.pointer(pointer)
}

fn matches_type(expected: &Value, value: &Value) -> bool {
    match expected {
        Value::String(ty) => matches_one_type(ty, value),
        Value::Array(types) => types
            .iter()
            .filter_map(Value::as_str)
            .any(|ty| matches_one_type(ty, value)),
        _ => true,
    }
}

fn matches_one_type(ty: &str, value: &Value) -> bool {
    match ty {
        "object" => value.is_object(),
        "array" => value.is_array(),
        "string" => value.is_string(),
        "number" => value.is_number(),
        "integer" => {
            value.as_i64().is_some()
                || value.as_u64().is_some()
                || value.as_f64().is_some_and(|f| f.fract() == 0.0)
        }
        "boolean" => value.is_boolean(),
        "null" => value.is_null(),
        // 未知类型词保持宽松（schemars 的 format 等不参与形状判定）。
        _ => true,
    }
}

fn type_label(expected: &Value) -> String {
    match expected {
        Value::String(ty) => ty.clone(),
        Value::Array(types) => types
            .iter()
            .filter_map(Value::as_str)
            .collect::<Vec<_>>()
            .join(" or "),
        _ => "value".to_string(),
    }
}

fn kind_of(value: &Value) -> &'static str {
    match value {
        Value::Null => "null",
        Value::Bool(_) => "boolean",
        Value::Number(n) if n.is_f64() => "number",
        Value::Number(_) => "integer",
        Value::String(_) => "string",
        Value::Array(_) => "array",
        Value::Object(_) => "object",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde::Deserialize;

    /// 测试请求：形状 = title(string) + count(integer)。
    #[derive(Debug, Deserialize, PartialEq)]
    struct Plain {
        title: String,
        count: i64,
    }

    fn plain_spec() -> OpSpec {
        OpSpec {
            op: "test.plain",
            description: "plain op",
            schema: serde_json::json!({
                "type": "object",
                "required": ["title", "count"],
                "properties": {
                    "title": { "type": "string" },
                    "count": { "type": "integer" }
                }
            }),
        }
    }

    /// 1.1: 合法输入产出强类型请求。
    #[test]
    fn valid_input_produces_typed_request() {
        let typed: Plain =
            validate(&plain_spec(), r#"{"title":"hello","count":3}"#).expect("valid");
        assert_eq!(
            typed,
            Plain {
                title: "hello".into(),
                count: 3
            }
        );
    }

    /// 1.1: 缺必填字段 → 错误点名该字段路径。
    #[test]
    fn missing_required_field_reports_its_path() {
        let errors = validate::<Plain>(&plain_spec(), r#"{"count":3}"#).expect_err("missing");
        assert_eq!(errors.len(), 1, "只缺一个字段: {errors:?}");
        assert_eq!(errors[0].path, "title");
        assert!(errors[0].message.contains("missing"));
    }

    /// 1.1: 类型不符 → 错误点名该字段路径。
    #[test]
    fn wrong_type_reports_its_path() {
        let errors =
            validate::<Plain>(&plain_spec(), r#"{"title":"x","count":"three"}"#).expect_err("type");
        assert_eq!(errors.len(), 1, "只有一个字段类型错: {errors:?}");
        assert_eq!(errors[0].path, "count");
        assert!(errors[0].message.contains("expected integer"), "{errors:?}");
    }

    /// 1.1: 不可解析的 JSON → 单条空路径错误（整份输入）。
    #[test]
    fn unparseable_json_reports_input_error() {
        let errors = validate::<Plain>(&plain_spec(), "{not json").expect_err("parse");
        assert_eq!(errors.len(), 1);
        assert!(errors[0].path.is_empty());
        assert!(errors[0].message.contains("invalid JSON"));
    }

    /// 1.2: 形状校验**只管结构与类型** —— 业务语义（count 必须为正）不在
    /// 本层判断，由执行服务拒绝。
    #[test]
    fn validation_is_shape_only() {
        // 语义上 count 不该为负，但 schema 没有 minimum，形状合法。
        let typed: Plain = validate(&plain_spec(), r#"{"title":"x","count":-5}"#)
            .expect("shape-valid input passes the validator");
        assert_eq!(typed.count, -5);
    }

    /// 本地 $ref（schemars 的 $defs 形态）与嵌套路径。
    #[test]
    fn local_refs_and_nested_paths_resolve() {
        #[derive(Debug, Deserialize, PartialEq)]
        struct Nested {
            actor: Actor,
        }
        #[derive(Debug, Deserialize, PartialEq)]
        struct Actor {
            id: String,
        }
        let spec = OpSpec {
            op: "test.nested",
            description: "nested",
            schema: serde_json::json!({
                "type": "object",
                "required": ["actor"],
                "properties": { "actor": { "$ref": "#/$defs/Actor" } },
                "$defs": {
                    "Actor": {
                        "type": "object",
                        "required": ["id"],
                        "properties": { "id": { "type": "string" } }
                    }
                }
            }),
        };
        assert_eq!(
            validate::<Nested>(&spec, r#"{"actor":{"id":"a"}}"#).expect("valid"),
            Nested {
                actor: Actor { id: "a".into() }
            }
        );
        let errors =
            validate::<Nested>(&spec, r#"{"actor":{}}"#).expect_err("missing nested field");
        assert_eq!(errors[0].path, "actor.id", "{errors:?}");
    }

    /// Option 的 anyOf 形态：null 与缺省都应通过（缺省由 serde default 决定，
    /// 这里只验证 null 分支）。
    #[test]
    fn optional_anyof_accepts_null() {
        #[derive(Debug, Deserialize, PartialEq)]
        struct Opt {
            note: Option<String>,
        }
        let spec = OpSpec {
            op: "test.opt",
            description: "opt",
            schema: serde_json::json!({
                "type": "object",
                "properties": {
                    "note": { "anyOf": [{ "type": "string" }, { "type": "null" }] }
                }
            }),
        };
        assert_eq!(
            validate::<Opt>(&spec, r#"{"note":null}"#).expect("null allowed"),
            Opt { note: None }
        );
        let errors = validate::<Opt>(&spec, r#"{"note":5}"#).expect_err("number rejected");
        assert_eq!(errors[0].path, "note");
    }
}
