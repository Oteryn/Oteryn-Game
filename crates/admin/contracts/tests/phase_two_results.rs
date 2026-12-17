use oteryn_admin_contracts::{ECONOMY_QUERY_IDS, Operation, WireError, parse_json};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{collections::BTreeMap, fs, path::Path};

fn root() -> std::path::PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../docs/contracts/admin-control/v1")
}

#[test]
fn phase_two_result_samples_match_vectors_and_schemas() -> Result<(), WireError> {
    let root = root();
    for op in Operation::ALL.into_iter().filter(|op| {
        op.phase() == 2 && *op != Operation::CharacterTransferPlacement && !op.is_staff_write()
    }) {
        let queries: Vec<_> = if op == Operation::AnalyticsQuery {
            ECONOMY_QUERY_IDS.iter().copied().map(Some).collect()
        } else {
            vec![None]
        };
        let fixtures = match op {
            Operation::DbBackupList => "fixtures/adm-g7",
            _ => "vectors/phase-2",
        };
        for query in queries {
            let stem = query.map_or_else(|| op.name().to_owned(), |q| format!("{}.{q}", op.name()));
            let sample = parse_json(&fs::read(
                root.join(format!("{fixtures}/{stem}.result.json")),
            )?)?;
            let vector = parse_json(&fs::read(
                root.join(format!("{fixtures}/{stem}-valid.json")),
            )?)?;
            assert_eq!(sample, vector["result"], "{stem}");
            op.validate_result(&sample)?;
            let schema = parse_json(&fs::read(root.join(format!("{stem}.result.schema.json")))?)?;
            assert!(valid(&schema, &schema, &sample), "{stem}: {sample}");
        }
    }
    Ok(())
}

#[test]
fn uncovered_gold_source_is_partial_without_rows() -> Result<(), WireError> {
    let root = root();
    let sample = parse_json(&fs::read(root.join(
        "vectors/phase-2/analytics.query.gold_sources_sinks.uncovered.result.json",
    ))?)?;
    let wire_sample = parse_json(&fs::read(
        root.join("vectors/phase-2/analytics.query.gold_sources_sinks.result.json"),
    )?)?;
    let schema = parse_json(&fs::read(
        root.join("analytics.query.gold_sources_sinks.result.schema.json"),
    )?)?;
    Operation::AnalyticsQuery.validate_result(&sample)?;
    assert!(valid(&schema, &schema, &sample));
    assert_eq!(sample["filters"], wire_sample["filters"]);
    assert_eq!(sample["filters"]["params"]["source"], "ADMIN");
    assert_eq!(sample["completeness"], "PARTIAL");
    assert_eq!(sample["rows"], json!([]));
    Ok(())
}

#[test]
fn contract_lock_matches_every_file() -> Result<(), WireError> {
    let root = root();
    let lock = fs::read_to_string(root.join("LOCK.md"))?;
    let mut actual = BTreeMap::new();
    hash_files(&root, &root, &mut actual)?;
    let mut recorded = BTreeMap::new();
    let mut previous = String::new();
    for line in lock.lines().filter(|line| line.starts_with("| `")) {
        let columns: Vec<_> = line.split('|').map(str::trim).collect();
        assert_eq!(columns.len(), 4, "malformed lock row: {line}");
        let path = columns[1].trim_matches('`');
        let hash = columns[2].trim_matches('`');
        assert!(
            path > previous.as_str(),
            "lock paths must be unique and sorted"
        );
        previous = path.to_owned();
        assert_eq!(hash.len(), 64);
        assert!(
            hash.bytes()
                .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
        );
        recorded.insert(path.to_owned(), hash.to_owned());
    }
    assert_eq!(recorded, actual, "LOCK.md drift or missing/extra file");
    Ok(())
}

fn hash_files(
    root: &Path,
    dir: &Path,
    out: &mut BTreeMap<String, String>,
) -> Result<(), WireError> {
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        let path = entry.path();
        let kind = entry.file_type()?;
        assert!(!kind.is_symlink(), "contract files must not be symlinks");
        if kind.is_dir() {
            hash_files(root, &path, out)?;
        } else if path != root.join("LOCK.md") {
            let relative = path
                .strip_prefix(root)?
                .to_str()
                .ok_or("non-UTF8 contract path")?;
            out.insert(
                relative.to_owned(),
                Sha256::digest(fs::read(&path)?)
                    .iter()
                    .map(|b| format!("{b:02x}"))
                    .collect::<String>(),
            );
        }
    }
    Ok(())
}

// Dependency-free validator for the keywords emitted by these result schemas.
// Unknown keywords/formats/patterns fail closed so schema growth needs an explicit update.
fn valid(root: &Value, schema: &Value, value: &Value) -> bool {
    let Some(object) = schema.as_object() else {
        return false;
    };
    if object.keys().any(|k| {
        !matches!(
            k.as_str(),
            "$schema"
                | "$defs"
                | "title"
                | "description"
                | "$ref"
                | "type"
                | "anyOf"
                | "enum"
                | "properties"
                | "required"
                | "additionalProperties"
                | "items"
                | "minimum"
                | "maximum"
                | "minLength"
                | "maxLength"
                | "maxItems"
                | "pattern"
                | "format"
        )
    }) {
        return false;
    }
    if let Some(reference) = schema["$ref"].as_str()
        && !reference
            .strip_prefix('#')
            .and_then(|pointer| root.pointer(pointer))
            .is_some_and(|s| valid(root, s, value))
    {
        return false;
    }
    if let Some(variants) = schema["anyOf"].as_array()
        && !variants.iter().any(|s| valid(root, s, value))
    {
        return false;
    }
    if let Some(allowed) = schema["enum"].as_array()
        && !allowed.contains(value)
    {
        return false;
    }
    let matches_type = |ty: &str| match ty {
        "object" => value.is_object(),
        "array" => value.is_array(),
        "string" => value.is_string(),
        "boolean" => value.is_boolean(),
        "integer" => value.is_i64() || value.is_u64(),
        "number" => value.is_number(),
        "null" => value.is_null(),
        _ => false,
    };
    if let Some(ty) = schema["type"].as_str() {
        if !matches_type(ty) {
            return false;
        }
    } else if let Some(types) = schema["type"].as_array()
        && !types.iter().any(|t| t.as_str().is_some_and(matches_type))
    {
        return false;
    }
    if let Some(fields) = value.as_object() {
        if schema["required"].as_array().is_some_and(|names| {
            names
                .iter()
                .any(|n| !n.as_str().is_some_and(|n| fields.contains_key(n)))
        }) {
            return false;
        }
        for (name, field) in fields {
            if let Some(property) = schema["properties"].get(name) {
                if !valid(root, property, field) {
                    return false;
                }
            } else if schema["additionalProperties"] == false {
                return false;
            }
        }
    }
    if let Some(items) = value.as_array()
        && (schema["maxItems"]
            .as_u64()
            .is_some_and(|max| items.len() as u64 > max)
            || schema
                .get("items")
                .is_some_and(|item_schema| items.iter().any(|v| !valid(root, item_schema, v))))
    {
        return false;
    }
    if let Some(n) = value.as_f64()
        && (schema["minimum"].as_f64().is_some_and(|min| n < min)
            || schema["maximum"].as_f64().is_some_and(|max| n > max))
    {
        return false;
    }
    if let Some(s) = value.as_str() {
        let len = s.chars().count() as u64;
        if schema["minLength"].as_u64().is_some_and(|min| len < min)
            || schema["maxLength"].as_u64().is_some_and(|max| len > max)
        {
            return false;
        }
        if let Some(pattern) = schema["pattern"].as_str() {
            let digits = !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit());
            let positive = digits && !s.starts_with('0');
            let ok = match pattern {
                "^(0|[1-9][0-9]*)$" => s == "0" || positive,
                "^[1-9][0-9]*$" => positive,
                "^[0-9]{8}T[0-9]{6}Z$" => {
                    s.len() == 16
                        && s.bytes().enumerate().all(|(i, b)| match i {
                            8 => b == b'T',
                            15 => b == b'Z',
                            _ => b.is_ascii_digit(),
                        })
                }
                "^[0-9]{4}-[0-9]{2}-[0-9]{2}T[0-9]{2}:[0-9]{2}:[0-9]{2}Z$" => {
                    s.len() == 20
                        && s.bytes().enumerate().all(|(i, b)| match i {
                            4 | 7 => b == b'-',
                            10 => b == b'T',
                            13 | 16 => b == b':',
                            19 => b == b'Z',
                            _ => b.is_ascii_digit(),
                        })
                }
                "^[0-9a-f]{64}$" => {
                    s.len() == 64
                        && s.bytes()
                            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
                }
                "^[A-Za-z0-9._:/+-]+$" => {
                    !s.is_empty()
                        && s.bytes()
                            .all(|b| b.is_ascii_alphanumeric() || b"._:/+-".contains(&b))
                }
                "^[0-9a-f]{8}-[0-9a-f]{4}-7[0-9a-f]{3}-[89ab][0-9a-f]{3}-[0-9a-f]{12}$" => {
                    s.len() == 36
                        && s.bytes().enumerate().all(|(i, b)| match i {
                            8 | 13 | 18 | 23 => b == b'-',
                            14 => b == b'7',
                            19 => b"89ab".contains(&b),
                            _ => b.is_ascii_digit() || (b'a'..=b'f').contains(&b),
                        })
                }
                _ => false,
            };
            if !ok {
                return false;
            }
        }
    }
    match schema["format"].as_str() {
        None | Some("double") => true,
        Some("uint16") => {
            value.is_null() || value.as_u64().is_some_and(|n| u16::try_from(n).is_ok())
        }
        Some("uint32") => {
            value.is_null() || value.as_u64().is_some_and(|n| u32::try_from(n).is_ok())
        }
        Some("uint64") => value.is_null() || value.is_u64(),
        Some("int32") => {
            value.is_null() || value.as_i64().is_some_and(|n| i32::try_from(n).is_ok())
        }
        _ => false,
    }
}

#[test]
fn result_schema_validator_rejects_constraints() {
    for (schema, value) in [
        (
            json!({"type":"object","additionalProperties":false}),
            json!({"extra":1}),
        ),
        (json!({"type":"object","required":["id"]}), json!({})),
        (json!({"type":"integer","minimum":0}), json!(-1)),
        (json!({"type":"array","maxItems":0}), json!([1])),
        (
            json!({"type":"string","pattern":"^[1-9][0-9]*$"}),
            json!("01"),
        ),
        (json!({"type":"string","maxLength":1}), json!("ab")),
        (json!({"type":"integer","format":"uint16"}), json!(65536)),
        (json!({"enum":["accepted"]}), json!("other")),
        (json!({"unknownKeyword":true}), json!(null)),
    ] {
        assert!(!valid(&schema, &schema, &value), "{schema}: {value}");
    }
}
