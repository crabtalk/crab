//! JSON Schema shapes used in service manifests.

use serde_json::Value;
use std::collections::BTreeMap;

/// The non-null branch of an `anyOf` containing one schema and `null`.
pub fn nullable(schema: &Value) -> Option<&Value> {
    let variants = schema["anyOf"].as_array()?;
    if variants.len() != 2 || !variants.iter().any(|variant| variant["type"] == "null") {
        return None;
    }
    variants.iter().find(|variant| variant["type"] != "null")
}

/// Every titled schema in `schema`, by title, into `titled`.
pub fn titled(schema: &Value, titled: &mut BTreeMap<String, Value>) {
    if let Some(title) = schema["title"].as_str() {
        titled.insert(title.to_owned(), schema.clone());
    }
    for property in schema["properties"].as_object().into_iter().flatten() {
        self::titled(property.1, titled);
    }
    for union in ["anyOf", "oneOf"] {
        for variant in schema[union].as_array().into_iter().flatten() {
            self::titled(variant, titled);
        }
    }
    for inner in [&schema["items"], &schema["additionalProperties"]] {
        if inner.is_object() {
            self::titled(inner, titled);
        }
    }
}

/// The names an object schema requires.
pub fn required(schema: &Value) -> Vec<&str> {
    schema["required"]
        .as_array()
        .map(|names| names.iter().filter_map(Value::as_str).collect())
        .unwrap_or_default()
}

/// Named branches of a string enum or an externally tagged payload enum.
pub fn variants(schema: &Value) -> Option<BTreeMap<&str, Option<&Value>>> {
    if schema["type"] == "string" {
        return Some(
            values(schema)?
                .into_iter()
                .map(|name| (name, None))
                .collect(),
        );
    }
    let mut branches = BTreeMap::new();
    for branch in schema["oneOf"].as_array()? {
        let (name, payload) = if branch["type"] == "string" {
            let names = branch["enum"].as_array()?;
            if names.len() != 1 {
                return None;
            }
            (names[0].as_str()?, None)
        } else if branch["type"] == "object" {
            let fields = branch["properties"].as_object()?;
            if fields.len() != 1 || branch["additionalProperties"] != false {
                return None;
            }
            let (name, payload) = fields.iter().next()?;
            if branch["required"] != serde_json::json!([name]) {
                return None;
            }
            (name.as_str(), Some(payload))
        } else {
            return None;
        };
        if branches.insert(name, payload).is_some() {
            return None;
        }
    }
    Some(branches)
}

/// The string values listed by an enum schema.
pub fn values(schema: &Value) -> Option<Vec<&str>> {
    Some(
        schema["enum"]
            .as_array()?
            .iter()
            .filter_map(Value::as_str)
            .collect(),
    )
}

/// Schema validation has no HTTP or filesystem reference retrieval.
#[cfg(feature = "jsonschema")]
pub fn validate(schema: &Value, input: &Value) -> anyhow::Result<()> {
    Validator::try_from(schema)?.validate(input)
}

#[cfg(feature = "jsonschema")]
pub struct Validator(jsonschema::Validator);

#[cfg(feature = "jsonschema")]
impl TryFrom<&Value> for Validator {
    type Error = anyhow::Error;

    fn try_from(schema: &Value) -> anyhow::Result<Self> {
        jsonschema::validator_for(schema)
            .map(Self)
            .map_err(|error| anyhow::anyhow!("invalid schema: {error}"))
    }
}

#[cfg(feature = "jsonschema")]
impl Validator {
    pub fn validate(&self, input: &Value) -> anyhow::Result<()> {
        self.0
            .validate(input)
            .map_err(|error| anyhow::anyhow!("input does not match its schema: {error}"))
    }
}
