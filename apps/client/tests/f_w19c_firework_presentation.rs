use std::num::NonZeroU64;

use oteryn_protocol_oteryn::presentation::decode_item_effect_batch;
use oteryn_protocol_oteryn::world_object::{UseIntent, UseTarget, decode_use_intent_target};
use oteryn_session::{ActorPosition, PresentationEvent, PresentationEventKind, PresentationSource};

// USE and observer payloads captured from the ground-rocket PostgreSQL case.
// The production inventory and map projection published the rocket as handle 3.
const USE_ROCKET: &[u8] = &[0x12, 2, 0x08, 3];
// Observer ITEM-EFFECTS payload for a yellow firework at (6, 0, 7).
const OBSERVER_EFFECT: &[u8] = &[
    0x0a, 16, 0x08, 1, 0x10, 1, 0x1a, 10, 0x0a, 4, 0x08, 12, 0x18, 14, 0x10, 29, 0x18, 2,
];

#[test]
fn f_w19c_observer_wire_firework_contains_one_burst() -> Result<(), Box<dyn std::error::Error>> {
    assert_eq!(
        decode_use_intent_target(&[4, 15], USE_ROCKET).map_err(|error| format!("{error:?}"))?,
        UseIntent {
            target: UseTarget::Item(NonZeroU64::new(3).ok_or("recorded rocket handle")?),
            use_with: None,
            use_with_map_item: None,
            use_with_position: None,
        }
    );
    let effects =
        decode_item_effect_batch(OBSERVER_EFFECT).map_err(|error| format!("{error:?}"))?;
    assert_eq!(
        effects,
        [PresentationEvent {
            decision_ordinal: 1,
            emission_ordinal: 1,
            kind: PresentationEventKind::MagicEffect {
                position: ActorPosition {
                    x: 6,
                    y: 0,
                    floor: 7
                },
                effect_id: 29,
                source: PresentationSource::Others,
            },
        }]
    );

    Ok(())
}
