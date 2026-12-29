//! Two hit frames on one creature: one number with the sum, or two numbers.
use super::*;
use crate::{
    bevy_shell::game_ui::hud::wire_tests,
    play::{PlayLink, run_session},
};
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
use tokio::io::DuplexStream;

/// How many pixels of 2 x 2 the built-in 3 x 5 digits 3, 5 and 8 have.
const THREE: usize = 11;
const FIVE: usize = 11;
const EIGHT: usize = 13;

/// OTClient's `Color::from8bit` of TEXTCOLOR_RED (180) and TEXTCOLOR_ORANGE (198).
const RED: [u8; 3] = [255, 0, 0];
const ORANGE: [u8; 3] = [255, 153, 0];

struct Fight {
    peer: DuplexStream,
    view: PlayView,
    link: PlayLink,
    hits: u64,
}

impl Fight {
    /// The colours of the digit pixels on the scene.
    fn digits(&self) -> Vec<[u8; 3]> {
        let scene = self.view.scene();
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
                atlas.rgba().get(at..at + 3)?.try_into().ok()
            })
            .collect()
    }

    async fn pass(&mut self, millis: u64) -> TestResult {
        tokio::time::advance(Duration::from_millis(millis)).await;
        self.view
            .tick(&self.link)
            .map_err(|error| format!("{error:?}"))?;
        Ok(())
    }

    /// The server reports a hit of `value`. Returns the digit pixels after the `marks` first
    /// ones and the milliseconds it took to show them.
    async fn hit(
        &mut self,
        marks: usize,
        value: u64,
        color: PresentationColor,
    ) -> Result<(Vec<[u8; 3]>, u64), Box<dyn std::error::Error>> {
        self.hits += 1;
        let batch = presentation::encode_presentation_batch(&[PresentationEvent {
            decision_ordinal: 1,
            emission_ordinal: 1,
            kind: PresentationEventKind::ValueText {
                kind: PresentationValueKind::DamageDealt,
                position: ActorPosition {
                    x: 101,
                    y: 100,
                    floor: 7,
                },
                target: EntityRef {
                    identity: [2, 2, 2, 2, 2, 2, 0x70, 2, 0x80, 2, 2, 2, 2, 2, 2, 2],
                    generation: 7,
                },
                attacker: None,
                primary: PresentationValue { value, color },
                secondary: None,
                perfect_shot: false,
            },
        }])
        .map_err(|error| format!("{error:?}"))?;
        let frame = wire::encode_state_delta(
            1,
            self.hits,
            presentation::STATE_DOMAIN_WORLD_PRESENTATION,
            self.hits,
            self.hits + 1,
            presentation::DELTA_TYPE_WORLD_PRESENTATION_BATCH_V1,
            &batch,
        )?;
        oteryn_session::write_frame(&mut self.peer, &frame).await?;
        let before = self.digits();
        let mut waited = 0;
        while self.digits() == before {
            assert!(waited < 90, "the hit of {value} changes no number");
            waited += 1;
            self.pass(1).await?;
        }
        Ok((self.digits().split_off(marks), waited))
    }
}

/// OTClient's `AnimatedText::merge`: a second number of the same colour on the same tile is
/// added to the first while that one is at most 400 ms old, and the sum keeps the first one's
/// time. A later number and one of another colour stand on their own.
#[test]
fn two_hits_of_one_colour_show_their_sum_only_within_the_merge_time() -> TestResult {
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
                let (session, peer) =
                    wire_tests::admit(&[6, presentation::CAPABILITY_PRESENTATION_V1], &domains)
                        .await?;
                let view = PlayView::from_join(session.join_snapshot())?;
                let (link, commands, outbox) = play_channel();
                let task = tokio::spawn(run_session(session, commands, outbox));
                let mut fight = Fight {
                    peer,
                    view,
                    link,
                    hits: 0,
                };
                for _ in 0..100 {
                    fight.pass(1).await?;
                }
                // Other marks of this pixel size on the map, drawn before the numbers.
                let marks = fight.digits().len();

                for (gap, second, merged) in [
                    (300, PresentationColor::Red, true),
                    (300, PresentationColor::Orange, false),
                    (401, PresentationColor::Red, false),
                ] {
                    let (first, _) = fight.hit(marks, 3, PresentationColor::Red).await?;
                    assert_eq!(first, [RED; THREE]);
                    fight.pass(gap).await?;
                    let (both, waited) = fight.hit(marks, 5, second).await?;
                    if merged {
                        assert_eq!(both, [RED; EIGHT], "3 and 5 are not one 8");
                    } else {
                        assert_eq!(both.len(), THREE + FIVE, "{second:?} after {gap} ms");
                        let other = match second {
                            PresentationColor::Red => RED,
                            _ => ORANGE,
                        };
                        let red = both.iter().filter(|colour| **colour == RED).count();
                        let coloured = both.iter().filter(|colour| **colour == other).count();
                        let expected = if other == RED {
                            [THREE + FIVE; 2]
                        } else {
                            [THREE, FIVE]
                        };
                        assert_eq!([red, coloured], expected);
                    }
                    // The first number, or the sum in its place, lives for one second.
                    let age = gap + waited;
                    fight.pass(999 - age).await?;
                    let shown = if merged { EIGHT } else { THREE + FIVE };
                    assert_eq!(fight.digits().len(), marks + shown);
                    fight.pass(1).await?;
                    let left = if merged { 0 } else { FIVE };
                    assert_eq!(fight.digits().len(), marks + left);
                    fight.pass(1000).await?;
                    assert_eq!(fight.digits().len(), marks);
                }
                task.abort();
                Ok(())
            })
    })
}
