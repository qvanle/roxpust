//! Generates the API types from `api/openapi.yaml`, so a change to the contract is a change to the code.
use serde_json::{Map, Value, json};
use std::collections::BTreeSet;

const REF: &str = "#/components/schemas/";

fn main() {
    // sqlx::migrate! embeds this folder; a new file alone must rebuild the crate
    println!("cargo:rerun-if-changed=migrations");
    println!("cargo:rerun-if-changed=api/openapi.yaml");

    let text = std::fs::read_to_string("api/openapi.yaml").expect("api/openapi.yaml");
    let spec: Value = serde_yaml::from_str(&text).expect("api/openapi.yaml is not YAML");
    // served as it is, with only `servers` set at run time
    let out_dir = std::path::PathBuf::from(std::env::var("OUT_DIR").unwrap());
    std::fs::write(out_dir.join("openapi.json"), spec.to_string()).expect("cannot write the contract");
    let mut schemas = spec["components"]["schemas"].as_object().expect("components.schemas").clone();

    // request bodies refuse unknown fields
    let mut requests = BTreeSet::new();
    for path in spec["paths"].as_object().expect("paths").values() {
        for operation in path.as_object().expect("path item").values() {
            collect(&operation["requestBody"], &schemas, &mut requests);
        }
    }
    for name in requests {
        if let Some(schema) = schemas.get_mut(&name).and_then(Value::as_object_mut)
            && schema.contains_key("properties")
        {
            schema.entry("additionalProperties").or_insert(json!(false));
        }
    }

    let definitions: Vec<(String, schemars::schema::Schema)> = schemas
        .into_iter()
        .map(|(name, mut schema)| {
            adapt(&mut schema);
            let schema = serde_json::from_value(schema).unwrap_or_else(|e| panic!("schema {name}: {e}"));
            (name, schema)
        })
        .collect();

    let mut space = typify::TypeSpace::new(typify::TypeSpaceSettings::default().with_derive("PartialEq".into()));
    space.add_ref_types(definitions).expect("cannot generate the API types");
    let file = syn::parse2(space.to_stream()).expect("generated code does not parse");
    let out = std::path::Path::new(&std::env::var("OUT_DIR").unwrap()).join("api.rs");
    std::fs::write(out, prettyplease::unparse(&file)).expect("cannot write the API types");
}

/// The schema names reachable from `value`.
fn collect(value: &Value, schemas: &Map<String, Value>, seen: &mut BTreeSet<String>) {
    match value {
        Value::Object(map) => {
            if let Some(name) = map.get("$ref").and_then(Value::as_str).and_then(|r| r.strip_prefix(REF))
                && seen.insert(name.to_string())
            {
                collect(&schemas[name], schemas, seen);
            }
            map.values().for_each(|v| collect(v, schemas, seen));
        }
        Value::Array(items) => items.iter().for_each(|v| collect(v, schemas, seen)),
        _ => {}
    }
}

/// OpenAPI to what typify reads. Length, range and pattern limits are left out: the handlers check them, so that a
/// broken limit names its field instead of failing to parse.
fn adapt(value: &mut Value) {
    match value {
        Value::Object(map) => {
            for limit in [
                "minLength",
                "maxLength",
                "pattern",
                "minimum",
                "maximum",
                "minItems",
                "maxItems",
            ] {
                if map.get(limit).is_some_and(|v| !v.is_object()) {
                    map.remove(limit);
                }
            }
            if map.get("type").and_then(Value::as_str) == Some("integer") {
                map.remove("enum");
            }
            if let Some(Value::String(r)) = map.get_mut("$ref") {
                *r = r.replace(REF, "#/definitions/");
            }
            map.values_mut().for_each(adapt);
        }
        Value::Array(items) => items.iter_mut().for_each(adapt),
        _ => {}
    }
}
