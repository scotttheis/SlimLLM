//! A small JSON Schema checker for the shapes `rmcp`/`schemars` produce (draft 2020-12):
//! `type` (one or a list), `properties`, `required`, `additionalProperties`, `items`,
//! `enum`, `const`, `$ref` to `$defs`/`definitions`, `anyOf`/`oneOf`/`allOf`, number,
//! string and array bounds. An unknown keyword is ignored, as JSON Schema does. No new
//! dependency (the project plan Section 6).

use serde_json::{Map, Value};

/// `Ok` when `value` satisfies `schema`; otherwise the first problem, with its JSON path.
pub fn validate(value: &Value, schema: &Map<String, Value>) -> Result<(), String> {
    check(value, &Value::Object(schema.clone()), schema, "$")
}

fn check(value: &Value, schema: &Value, root: &Map<String, Value>, at: &str) -> Result<(), String> {
    let schema = match schema {
        Value::Bool(true) => return Ok(()),
        Value::Bool(false) => return Err(format!("{at}: nothing is allowed here")),
        Value::Object(map) => map,
        other => return Err(format!("{at}: schema is not an object: {other}")),
    };
    if let Some(Value::String(reference)) = schema.get("$ref") {
        let target =
            resolve(reference, root).ok_or_else(|| format!("{at}: unknown $ref {reference}"))?;
        check(value, target, root, at)?;
    }
    for key in ["anyOf", "oneOf"] {
        if let Some(Value::Array(options)) = schema.get(key)
            && !options
                .iter()
                .any(|option| check(value, option, root, at).is_ok())
        {
            return Err(format!("{at}: matches none of {key}"));
        }
    }
    if let Some(Value::Array(all)) = schema.get("allOf") {
        for part in all {
            check(value, part, root, at)?;
        }
    }
    if let Some(Value::Array(allowed)) = schema.get("enum")
        && !allowed.contains(value)
    {
        return Err(format!("{at}: {value} is not one of {allowed:?}"));
    }
    if let Some(constant) = schema.get("const")
        && constant != value
    {
        return Err(format!("{at}: must be {constant}"));
    }
    if let Some(types) = schema.get("type") {
        let names: Vec<&str> = match types {
            Value::String(one) => vec![one.as_str()],
            Value::Array(many) => many.iter().filter_map(Value::as_str).collect(),
            _ => Vec::new(),
        };
        if !names.iter().any(|name| is_type(value, name)) {
            return Err(format!("{at}: {value} is not {names:?}"));
        }
    }
    bounds(value, schema, at)?;
    if let Value::Object(object) = value {
        object_rules(object, schema, root, at)?;
    }
    if let (Value::Array(items), Some(item_schema)) = (value, schema.get("items")) {
        for (index, item) in items.iter().enumerate() {
            check(item, item_schema, root, &format!("{at}[{index}]"))?;
        }
    }
    Ok(())
}

fn resolve<'a>(reference: &str, root: &'a Map<String, Value>) -> Option<&'a Value> {
    let name = reference
        .strip_prefix("#/$defs/")
        .map(|name| ("$defs", name))
        .or_else(|| {
            reference
                .strip_prefix("#/definitions/")
                .map(|name| ("definitions", name))
        })?;
    root.get(name.0)?.get(name.1)
}

fn is_type(value: &Value, name: &str) -> bool {
    match name {
        "null" => value.is_null(),
        "boolean" => value.is_boolean(),
        "object" => value.is_object(),
        "array" => value.is_array(),
        "string" => value.is_string(),
        "number" => value.is_number(),
        "integer" => {
            value.is_i64() || value.is_u64() || value.as_f64().is_some_and(|n| n.fract() == 0.0)
        }
        _ => false,
    }
}

fn bounds(value: &Value, schema: &Map<String, Value>, at: &str) -> Result<(), String> {
    let limit = |key: &str| schema.get(key).and_then(Value::as_f64);
    if let Some(number) = value.as_f64() {
        if limit("minimum").is_some_and(|min| number < min) {
            return Err(format!("{at}: {number} is below the minimum"));
        }
        if limit("maximum").is_some_and(|max| number > max) {
            return Err(format!("{at}: {number} is above the maximum"));
        }
    }
    let length = match value {
        Value::String(text) => Some((text.chars().count() as f64, "Length")),
        Value::Array(items) => Some((items.len() as f64, "Items")),
        _ => None,
    };
    if let Some((count, kind)) = length {
        if limit(&format!("min{kind}")).is_some_and(|min| count < min) {
            return Err(format!("{at}: too short"));
        }
        if limit(&format!("max{kind}")).is_some_and(|max| count > max) {
            return Err(format!("{at}: too long"));
        }
    }
    Ok(())
}

fn object_rules(
    object: &Map<String, Value>,
    schema: &Map<String, Value>,
    root: &Map<String, Value>,
    at: &str,
) -> Result<(), String> {
    let empty = Map::new();
    let properties = schema
        .get("properties")
        .and_then(Value::as_object)
        .unwrap_or(&empty);
    if let Some(Value::Array(required)) = schema.get("required") {
        for name in required.iter().filter_map(Value::as_str) {
            if !object.contains_key(name) {
                return Err(format!("{at}: missing required `{name}`"));
            }
        }
    }
    for (name, field) in object {
        let path = format!("{at}.{name}");
        match (properties.get(name), schema.get("additionalProperties")) {
            (Some(field_schema), _) => check(field, field_schema, root, &path)?,
            (None, Some(extra)) => check(field, extra, root, &path)?,
            (None, None) => {}
        }
    }
    Ok(())
}
