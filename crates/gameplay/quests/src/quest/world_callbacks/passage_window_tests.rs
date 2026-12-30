use super::super::*;

#[test]
fn shared_passage_requires_a_paid_native_step_and_landing() -> Result<(), String> {
    let callback = load()?
        .into_iter()
        .find(|c| c.effects.shared_passage_seconds.is_some())
        .ok_or("shared passage")?;
    validate_callbacks(std::slice::from_ref(&callback))?;
    let mut value = serde_json::to_value(callback).map_err(|e| e.to_string())?;
    for (field, invalid) in [
        ("teleport", serde_json::Value::Null),
        ("item_on_target", serde_json::Value::Null),
        ("return_on_failure", false.into()),
        ("effects", serde_json::json!({"shared_passage_seconds": 0})),
    ] {
        let before = value[field].take();
        value[field] = invalid;
        assert!(
            parse(&serde_json::json!({"schema":1,"callbacks":[value]}).to_string()).is_err(),
            "{field}"
        );
        value[field] = before;
    }
    Ok(())
}
