//! The frames of the player's own spells after their option goes off, over the wire.
use crate::bevy_shell::{
    click_harness::{SIZES, TestResult, scenario},
    game_ui::live_client_tests::Live,
};
use bevy::prelude::*;
use oteryn_renderer::TileCoord;
use oteryn_session::test_support::wire::{
    DomainSnapshot,
    presentation::{
        self, ActorCooldowns, PresentationEvent, PresentationEventKind, PresentationSource,
    },
    world_spatial::ActorPosition,
};

/// The tile of the player's own effect and that of another player's effect.
const TILES: [[i32; 2]; 2] = [[97, 98], [103, 102]];

/// How many quads the scene has on each of the two tiles.
fn quads(app: &App) -> [usize; 2] {
    let Some(play) = Live::play(app) else {
        return [0; 2];
    };
    let scene = play.view.scene();
    let side = scene.view().tile_px() as f32;
    TILES.map(|[x, y]| {
        let min = Vec2::from_array(scene.view().tile_to_screen(TileCoord { x, y }));
        let tile = Rect::from_corners(min, min + side);
        scene
            .sprites()
            .instances()
            .iter()
            .filter(|quad| {
                let middle = Vec2::from_array(quad.position) + Vec2::from_array(quad.size) / 2.;
                tile.contains(middle)
            })
            .count()
    })
}

#[test]
fn own_effects_leave_the_map_with_their_option_and_those_of_others_stay() -> TestResult {
    scenario(|| {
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
        let mut live = Live::new(
            SIZES[1],
            &[6, presentation::CAPABILITY_PRESENTATION_V1],
            &domains,
        )?;
        let empty = quads(&live.client.app);
        let mut events = Vec::new();
        for (emission_ordinal, ([x, y], source)) in (1..).zip(
            TILES
                .into_iter()
                .zip([PresentationSource::Own, PresentationSource::Others]),
        ) {
            events.push(PresentationEvent {
                decision_ordinal: 1,
                emission_ordinal,
                kind: PresentationEventKind::MagicEffect {
                    position: ActorPosition { x, y, floor: 7 },
                    effect_id: 1,
                    source,
                },
            });
        }
        let batch = presentation::encode_presentation_batch(&events)
            .map_err(|error| format!("{error:?}"))?;

        for (revision, own) in [(1, true), (2, false), (3, true)] {
            if revision == 2 {
                live.client.open_options(&[
                    "options.advanced",
                    "options.page.Interface",
                    "options.page.GameWindow",
                    "game_window.own_spells",
                ])?;
                live.client.close_options()?;
            } else if revision == 3 {
                live.client.open_options(&["game_window.own_spells"])?;
                live.client.close_options()?;
            }
            live.client
                .wait("the end of the last effects", |app| quads(app) == empty)?;
            live.server.push(
                presentation::STATE_DOMAIN_WORLD_PRESENTATION,
                revision,
                presentation::DELTA_TYPE_WORLD_PRESENTATION_BATCH_V1,
                &batch,
            )?;
            live.client
                .wait("the effect of the other player", |app| {
                    quads(app)[1] > empty[1]
                })
                .map_err(|error| format!("batch {revision}: {error}"))?;
            // Both effects came in one frame, so they are drawn together or not at all.
            let shown = quads(&live.client.app);
            assert_eq!(
                shown[0] > empty[0],
                own,
                "batch {revision}: {shown:?} over {empty:?}"
            );
        }
        Ok(())
    })
}
