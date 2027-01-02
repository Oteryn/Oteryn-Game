use super::*;
use crate::quest::world_callbacks::Position;

#[test]
fn ghost_clue_preserves_bearing_distance_and_depth() {
    let point = Position {
        x: 32197,
        y: 32527,
        floor: -8,
    };
    let survey = Survey {
        selection: Selection::Personal,
        areas: vec![SelfTarget {
            minimum: point,
            maximum: point,
        }],
    };
    assert_eq!(
        survey.clue(&[0; 16], 0, 0, 32197, 32517, 8).as_deref(),
        Some("The detector points to the south.")
    );
    assert_eq!(
        survey.clue(&[0; 16], 0, 0, 32197, 32517, 7).as_deref(),
        Some("The detector points on a lower level to the south.")
    );
    assert_eq!(
        survey.clue(&[0; 16], 0, 0, 32497, 32527, 9).as_deref(),
        Some("The detector points very far to the west.")
    );
}

#[test]
fn renewed_spike_commission_can_be_reported_from_a_native_site() -> Result<(), String> {
    let survey = super::super::load()?
        .into_iter()
        .find(|row| row.key == "oteryn:quest-reward/l12-spike-tracking-survey-1")
        .and_then(|row| row.survey)
        .ok_or("presence detector")?;
    let character = 0x00000000_0000_4000_8000_000000000031_u128.to_be_bytes();
    assert_eq!(
        survey.presence(&character, 1_800_000_000),
        Some((32197, 32527, 8))
    );
    let renewed = 0x01900000_0000_7000_8000_000000000031_u128.to_be_bytes();
    assert_eq!(
        survey.presence(&renewed, 1_795_000_006),
        Some((32197, 32527, 8))
    );
    assert_eq!(
        survey.clue(&renewed, 1_795_000_006, 0, 32197, 32527, 8),
        None
    );
    let reported_at = 1_800_000_329;
    assert!(
        [(32197, 32527), (32327, 32572), (32217, 32661)]
            .into_iter()
            .any(|(x, y)| survey.clue(&character, reported_at, 0, x, y, 8).is_none())
    );
    Ok(())
}
