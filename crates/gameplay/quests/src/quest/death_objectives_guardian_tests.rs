use super::*;

#[test]
fn bounded_guardian_groups_reject_duplicate_foreign_and_outside_cells() -> Result<(), String> {
    let objective: DeathObjective = serde_json::from_value(serde_json::json!({
        "key":"oteryn:quest-death/test", "quest":"oteryn:quest.test",
        "creature":"oteryn:creature.demon", "stage":"oteryn:stage",
        "stage_value":1,"counter":"oteryn:counter","required":8,
        "minimum":{"x":0,"y":0,"floor":-1},"maximum":{"x":10,"y":10,"floor":-1},
        "sources":["oteryn-authored:test"],
        "guardian":{"position":{"x":1,"y":1,"floor":-1},
            "additional_positions":[{"x":2,"y":1,"floor":-1}],"respawn_ms":90000}
    }))
    .map_err(|e| e.to_string())?;
    let mut guardian = objective.guardian.clone().ok_or("guardian")?;
    assert!(guardian.valid_for(&objective));
    guardian.additional_positions = (2..=8).map(|x| Position { x, y: 1, floor: -1 }).collect();
    assert!(guardian.valid_for(&objective));
    guardian.additional_positions.push(Position {
        x: 9,
        y: 1,
        floor: -1,
    });
    assert!(!guardian.valid_for(&objective));
    for position in [
        guardian.position,
        Position {
            x: 11,
            y: 1,
            floor: -1,
        },
        Position {
            x: 2,
            y: 1,
            floor: -2,
        },
    ] {
        guardian.additional_positions = vec![position];
        assert!(!guardian.valid_for(&objective));
    }
    guardian.additional_positions = vec![
        Position {
            x: 2,
            y: 1,
            floor: -1
        };
        2
    ];
    assert!(!guardian.valid_for(&objective));
    guardian.additional_positions.clear();
    assert!(guardian.valid_for(&objective));
    assert!(
        serde_json::to_value(&guardian)
            .map_err(|e| e.to_string())?
            .get("additional_positions")
            .is_none(),
        "old single-guardian definition hashes remain stable"
    );
    Ok(())
}
