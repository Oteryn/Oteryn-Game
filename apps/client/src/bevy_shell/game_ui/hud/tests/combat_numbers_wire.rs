//! Numbers over a creature from the frame of the hit until they fade away.
use super::*;
use crate::{bevy_shell::game_ui::hud::wire_tests, play::run_session};
use oteryn_session::test_support::wire::{
    self, DomainSnapshot,
    presentation::{
        self, ActorCooldowns, PresentationColor, PresentationEvent, PresentationEventKind,
        PresentationValue, PresentationValueKind,
    },
    world_spatial::ActorPosition,
    world_spatial_entities::EntityRef,
};
use std::time::Duration;

/// The digit pixels on the scene: top left corner and colour.
fn digits(view: &PlayView) -> Vec<([f32; 2], [u8; 3])> {
    let scene = view.scene();
    let atlas = scene.atlas();
    scene
        .sprites()
        .instances()
        .iter()
        .filter(|quad| quad.size == [2., 2.])
        .filter_map(|quad| {
            let x = (quad.uv[0] * atlas.width() as f32) as usize;
            let y = (quad.uv[1] * atlas.height() as f32) as usize;
            let at = (y * atlas.width() as usize + x) * 4;
            let colour = atlas.rgba().get(at..at + 3)?.try_into().ok()?;
            Some((quad.position, colour))
        })
        .collect()
}

/// OTClient's `Color::from8bit` of a server's text colour code.
fn from8bit(code: u8) -> [u8; 3] {
    [code / 36 % 6 * 51, code / 6 % 6 * 51, code % 6 * 51]
}

/// OTClient's `AnimatedText`: the number starts 8 px below the top of its tile, rises 48 px in
/// one second over the tile's middle and is gone.
#[test]
fn each_hit_frame_floats_its_number_up_in_the_colour_of_the_damage() -> TestResult {
    wire_tests::run(|| {
        let presentation = presentation::encode_presentation_snapshot();
        let cooldowns = presentation::encode_actor_cooldowns(&ActorCooldowns {
            server_now_ms: 1,
            rtt_ms: None,
            entries: Vec::new(),
        })
        .map_err(|error| format!("{error:?}"))?;
        let domains = [
            (presentation::STATE_DOMAIN_WORLD_PRESENTATION, &presentation),
            (presentation::STATE_DOMAIN_ACTOR_COOLDOWNS, &cooldowns),
        ]
        .map(|(domain_id, payload)| DomainSnapshot {
            domain_id,
            revision: 1,
            snapshot_type: 1,
            payload,
        });
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .start_paused(true)
            .build()?
            .block_on(async {
                let (session, mut peer) =
                    wire_tests::admit(&[6, presentation::CAPABILITY_PRESENTATION_V1], &domains)
                        .await?;
                let mut view = PlayView::from_join(session.join_snapshot())?;
                let (link, commands, outbox) = play_channel();
                let task = tokio::spawn(run_session(session, commands, outbox));
                for _ in 0..100 {
                    tokio::time::advance(Duration::from_millis(1)).await;
                    view.tick(&link).map_err(|error| format!("{error:?}"))?;
                }
                // Other marks of this pixel size on the map, drawn before the numbers.
                let marks = digits(&view).len();

                let position = ActorPosition {
                    x: 101,
                    y: 100,
                    floor: 7,
                };
                // The text colours of the Tibia servers: TEXTCOLOR_RED, _ORANGE and so on.
                for (index, (kind, color, code)) in (1_u64..).zip([
                    // Physical, fire, energy, holy and death damage.
                    (
                        PresentationValueKind::DamageDealt,
                        PresentationColor::Red,
                        180,
                    ),
                    (
                        PresentationValueKind::DamageDealt,
                        PresentationColor::Orange,
                        198,
                    ),
                    (
                        PresentationValueKind::DamageReceived,
                        PresentationColor::Purple,
                        155,
                    ),
                    (
                        PresentationValueKind::DamageOthers,
                        PresentationColor::Yellow,
                        210,
                    ),
                    (
                        PresentationValueKind::DamageDealt,
                        PresentationColor::DarkRed,
                        108,
                    ),
                    (PresentationValueKind::Mana, PresentationColor::Blue, 5),
                    (
                        PresentationValueKind::Healed,
                        PresentationColor::PastelRed,
                        194,
                    ),
                    (
                        PresentationValueKind::Experience,
                        PresentationColor::White,
                        215,
                    ),
                ]) {
                    let batch = presentation::encode_presentation_batch(&[PresentationEvent {
                        decision_ordinal: 1,
                        emission_ordinal: 1,
                        kind: PresentationEventKind::ValueText {
                            kind,
                            position,
                            target: EntityRef {
                                identity: [2, 2, 2, 2, 2, 2, 0x70, 2, 0x80, 2, 2, 2, 2, 2, 2, 2],
                                generation: 7,
                            },
                            attacker: None,
                            primary: PresentationValue { value: 8, color },
                            secondary: None,
                            perfect_shot: false,
                        },
                    }])
                    .map_err(|error| format!("{error:?}"))?;
                    let frame = wire::encode_state_delta(
                        1,
                        index,
                        presentation::STATE_DOMAIN_WORLD_PRESENTATION,
                        index,
                        index + 1,
                        presentation::DELTA_TYPE_WORLD_PRESENTATION_BATCH_V1,
                        &batch,
                    )?;
                    oteryn_session::write_frame(&mut peer, &frame).await?;
                    let mut waited = 0;
                    while digits(&view).len() == marks {
                        assert!(waited < 5_000, "no {color:?} number");
                        waited += 1;
                        tokio::time::advance(Duration::from_millis(1)).await;
                        view.tick(&link).map_err(|error| format!("{error:?}"))?;
                    }

                    let mut age: u16 = 0;
                    for step in [0_u16, 250, 250, 250, 249] {
                        tokio::time::advance(Duration::from_millis(step.into())).await;
                        age += step;
                        view.tick(&link).map_err(|error| format!("{error:?}"))?;
                        let shown = digits(&view).split_off(marks);
                        // The built-in 3x5 digit 8.
                        assert_eq!(shown.len(), 13);
                        for (_, colour) in &shown {
                            assert_eq!(*colour, from8bit(code), "{color:?}");
                        }
                        let edge = |axis: usize, pick: fn(f32, f32) -> f32, start| {
                            shown
                                .iter()
                                .map(|(corner, _)| corner[axis])
                                .fold(start, pick)
                        };
                        let [x, y] = view
                            .scene()
                            .view()
                            .tile_to_screen(oteryn_renderer::TileCoord::new(101, 100));
                        let middle =
                            (edge(0, f32::min, f32::MAX) + edge(0, f32::max, f32::MIN) + 2.) / 2.;
                        assert!((middle - (x + 24.)).abs() <= 1., "{middle} over {x}");
                        let top = edge(1, f32::min, f32::MAX);
                        let expected = y + 8. - 48. * f32::from(age) / 1000.;
                        assert!(
                            (top - expected).abs() <= 1.,
                            "{color:?} is at {top}, not {expected}, after {age} ms"
                        );
                    }
                    tokio::time::advance(Duration::from_millis(1)).await;
                    view.tick(&link).map_err(|error| format!("{error:?}"))?;
                    assert_eq!(digits(&view).len(), marks, "{color:?} stayed");
                }
                task.abort();
                Ok(())
            })
    })
}
