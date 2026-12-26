use super::*;
#[test]
fn m02_nomads_window_records_the_shared_proof_and_preserves_its_source_readset()
-> Result<(), String> {
    let callbacks = super::super::load()?;
    let window = callbacks
        .iter()
        .find(|c| c.key == KEY)
        .ok_or("registered Nomads window")?;
    assert_eq!(window, &callback()?);
    assert!(window.has_personal_state());
    assert!(window.requires_world_admission);
    let [proof] = window.storage.as_slice() else {
        return Err("one window completion track".into());
    };
    assert_eq!(
        proof.track,
        "oteryn:quest-progress/authored/nomads_land_quest/s4_window_obscured"
    );
    assert_eq!((proof.minimum, proof.maximum, proof.set), (-1, 0, 1));
    assert_eq!(window.world_requirements.len(), 2);
    for case in 0..5 {
        let mut bad = window.clone();
        match case {
            0 => bad.world_requirements[0].ground_stack.as_mut().ok_or("stack")?.swap(0, 2),
            1 => bad.world_requirements[1].position.x += 1,
            2 => bad.selector.appearance = Some(1745),
            3 => bad.world_requirements[0].ground_stack.as_mut().ok_or("stack")?[0].count = 2,
            _ => bad.storage = serde_json::from_value(serde_json::json!([{
                "track":"oteryn:quest-progress/nomads-land/fabricated", "minimum":-1,"maximum":1,"set":1
            }])).map_err(|error|error.to_string())?,
        }
        assert!(
            super::super::parse(&serde_json::json!({"schema":1,"callbacks":[bad]}).to_string())
                .is_err(),
            "accepted altered window rule {case}"
        );
    }
    Ok(())
}
