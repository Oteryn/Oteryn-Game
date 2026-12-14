use std::num::NonZeroU64;
use std::time::Duration;

use oteryn_client::play::{PlayView, play_channel};
use oteryn_protocol_oteryn::presentation::decode_item_effect_batch;
use oteryn_protocol_oteryn::world_object::{UseIntent, UseTarget, decode_use_intent_target};
use oteryn_renderer::TileCoord;
use oteryn_session::{
    ActorPosition, AppliedDelta, PresentationEvent, PresentationEventKind, PresentationSource,
    SessionEvent,
};

// USE and observer payloads captured from the ground-rocket PostgreSQL case.
// The production inventory and map projection published the rocket as handle 3.
const USE_ROCKET: &[u8] = &[0x12, 2, 0x08, 3];
// Observer ITEM-EFFECTS payload for a yellow firework at (6, 0, 7).
const OBSERVER_EFFECT: &[u8] = &[
    0x0a, 16, 0x08, 1, 0x10, 1, 0x1a, 10, 0x0a, 4, 0x08, 12, 0x18, 14, 0x10, 29, 0x18, 2,
];

#[test]
fn f_w19c_observer_wire_firework_renders_one_burst_then_expires()
-> Result<(), Box<dyn std::error::Error>> {
    tokio::runtime::Builder::new_current_thread()
        .enable_time()
        .start_paused(true)
        .build()?
        .block_on(replay())
}

async fn replay() -> Result<(), Box<dyn std::error::Error>> {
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

    let (link, _, outbox) = play_channel();
    let mut view = PlayView::new(TileCoord::new(6, 0), 7, &[])?;
    let mut preferences = view.preferences().clone();
    preferences.effect_opacity = [0, 100, 0];
    view.set_preferences(preferences)?;
    let baseline = view.scene().sprites().len();

    outbox.push(vec![SessionEvent::ItemEffects(AppliedDelta {
        server_sequence: 42,
        base_revision: 0,
        new_revision: 1,
        value: effects,
    })]);
    let tick = |view: &mut PlayView| view.tick(&link).map_err(|error| format!("{error:?}"));
    tick(&mut view)?;
    // Crystal 201189f8 data/scripts/actions/items/fireworks_rocket.lua:4-5 selects one burst.
    // The default play scene renders one firework as eight sparks.
    assert_eq!(view.scene().sprites().len(), baseline + 8);
    let atlas = view.scene().atlas();
    for spark in &view.scene().sprites().instances()[baseline..] {
        assert_eq!(spark.size, [3.0, 3.0]);
        let x = (spark.uv[0] * atlas.width() as f32) as usize;
        let y = (spark.uv[1] * atlas.height() as f32) as usize;
        let rgba = 4 * (y * usize::try_from(atlas.width())? + x);
        assert_eq!(&atlas.rgba()[rgba..rgba + 4], &[255, 255, 0, 255]);
    }
    tick(&mut view)?;
    assert_eq!(view.scene().sprites().len(), baseline + 8);

    tokio::time::advance(Duration::from_millis(499)).await;
    tick(&mut view)?;
    assert_eq!(view.scene().sprites().len(), baseline + 8);
    tokio::time::advance(Duration::from_millis(1)).await;
    tick(&mut view)?;
    assert_eq!(
        view.scene().sprites().len(),
        baseline,
        "sparks expire at 500 ms"
    );
    tick(&mut view)?;
    assert_eq!(view.scene().sprites().len(), baseline);
    Ok(())
}
