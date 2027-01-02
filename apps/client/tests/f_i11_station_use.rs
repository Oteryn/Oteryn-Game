//! Replay a station USE result through the live Session and client play driver.
#[path = "../../../crates/client-runtime/tests/support/world_item_actions.rs"]
mod wire;

use oteryn_client::play::{PlayView, play_channel, run_session};
use oteryn_input_actions::{ButtonState, KeyCode, Modifier, Modifiers, NormalizedInputEvent};
use oteryn_renderer::TileCoord;
use oteryn_session::world_context::world_object::{
    COMMAND_TYPE_USE_INTENT, MapUseTarget, UseTarget, WorldObjectTarget, encode_item_use_intent,
};
use oteryn_session::{ActorPosition, item_view, read_frame, world_map, write_frame};
use std::time::Duration;
use wire::{BoxError, GAME_SESSION, ORIGIN, envelope, field, handle, message, scalar};

fn delta(sequence: u64, domain: u32, base: u64, kind: u32, payload: &[u8]) -> Vec<u8> {
    envelope(
        9,
        1,
        sequence,
        &message(&[
            scalar(1, u64::from(domain)),
            scalar(2, base),
            scalar(3, base + 1),
            scalar(4, u64::from(kind)),
            field(5, payload),
        ]),
    )
}

#[test]
fn station_use_reply_clears_targeted_use_and_renders_bread() -> Result<(), BoxError> {
    wire::run(|| async {
        let (session, mut peer) = wire::joined().await?;
        let header = world_map::MapViewHeader {
            content_generation: [1; 32],
            bundle_digest: [2; 32],
            reset_epoch: 0,
            origin: ORIGIN,
            first_visible_floor: 0,
        };
        let station = ActorPosition { x: 1, ..ORIGIN };
        let map = world_map::encode_world_map_delta(
            &header,
            &world_map::WorldMapViewDelta {
                header,
                tiles: vec![world_map::MapTile {
                    position: station,
                    more: false,
                    ground_speed: 100,
                    items: vec![world_map::MapItem {
                        definition: world_map::MapDefinition::Item(2535.try_into()?),
                        count: 1,
                        sub_type: 0,
                        origin: world_map::MapOrigin::BaseOrdinal {
                            ordinal: 1,
                            object_revision: 0,
                        },
                        appearance_id: 0,
                    }],
                }],
                cleared: vec![],
            },
        )
        .map_err(|error| format!("oven tile: {error:?}"))?;
        write_frame(
            &mut peer,
            &delta(
                41,
                world_map::STATE_DOMAIN_WORLD_MAP_VIEW,
                1,
                world_map::DELTA_TYPE_WORLD_MAP_VIEW_DELTA_V1,
                &map,
            ),
        )
        .await?;

        // Domain 9 fixtures use local handle and definition references. The oven result
        // payload is the committed USE payload captured by the I11 qualification row.
        let backpack = field(1, &[8, 1, 16, 166, 22, 24, 1]);
        let dough = message(&[backpack.clone(), field(2, &[8, 2, 16, 148, 28, 24, 1])]);
        let bread = message(&[backpack, field(2, &[8, 3, 16, 144, 28, 24, 1])]);
        let result = if let Some(path) = std::env::var_os("E2E_ALL_CAPTURE_DIR") {
            std::fs::read(std::path::Path::new(&path).join("i11-result.bin"))?
        } else {
            vec![8, 1]
        };
        write_frame(
            &mut peer,
            &delta(
                42,
                item_view::STATE_DOMAIN_CHARACTER_INVENTORY,
                1,
                item_view::DELTA_TYPE_CHARACTER_INVENTORY_V1,
                &dough,
            ),
        )
        .await?;

        let (link, commands, outbox) = play_channel();
        let driver = tokio::spawn(run_session(session, commands, outbox));
        let tile = TileCoord::new(1, 0);
        let mut view = PlayView::new(TileCoord::new(0, 0), 0, &[])
            .map_err(|error| format!("play view: {error:?}"))?;
        tokio::time::timeout(Duration::from_secs(5), async {
            while !link
                .inventory_panel()
                .rows()
                .iter()
                .any(|item| item.item_definition_ref.get() == 3604)
            {
                view.tick(&link)
                    .map_err(|error| format!("play tick: {error:?}"))?;
                tokio::task::yield_now().await;
            }
            view.tick(&link)
                .map_err(|error| format!("play tick: {error:?}"))?;
            Ok::<(), BoxError>(())
        })
        .await??;

        assert!(link.inventory_input(&[NormalizedInputEvent::Key {
            code: KeyCode::new(12)?,
            state: ButtonState::Pressed,
            modifiers: Modifiers::one(Modifier::Control),
            repeat: false,
        }]));
        assert!(link.inventory_panel().open);
        assert!(link.inventory_select(handle(2)));
        assert!(link.inventory_use_with());
        assert!(link.use_with_armed());
        assert!(view.use_with_click(tile, &link));
        assert!(!link.use_with_armed());
        let mut placement = header.bundle_digest.to_vec();
        placement.extend_from_slice(&((1_u64 << 32) | 1).to_be_bytes());
        let payload =
            encode_item_use_intent(&oteryn_session::world_context::world_object::UseIntent {
                target: UseTarget::Item(handle(2)),
                use_with: None,
                use_with_map_item: Some(MapUseTarget::Object(WorldObjectTarget {
                    placement,
                    expected_revision: 0,
                })),
                use_with_position: None,
            })
            .map_err(|error| format!("oven command: {error:?}"))?;
        let request = message(&[
            scalar(1, 7),
            scalar(2, u64::from(COMMAND_TYPE_USE_INTENT)),
            field(4, &payload),
            field(16, &GAME_SESSION),
        ]);
        assert_eq!(
            tokio::time::timeout(Duration::from_secs(5), read_frame(&mut peer)).await??,
            envelope(7, 1, 0, &request),
        );

        assert!(
            !view.use_with_click(tile, &link),
            "the sent use took the crosshair away"
        );
        assert!(
            link.inventory_use_with(),
            "the next use does not wait for the answer"
        );
        assert!(link.use_with_cancel_input(&[NormalizedInputEvent::Key {
            code: KeyCode::ESCAPE,
            state: ButtonState::Pressed,
            modifiers: Modifiers::NONE,
            repeat: false,
        }]));
        assert!(!link.use_with_armed());
        let reply = message(&[scalar(1, 7), scalar(2, 1), field(5, &result)]);
        write_frame(&mut peer, &envelope(8, 1, 43, &reply)).await?;
        write_frame(
            &mut peer,
            &delta(
                44,
                item_view::STATE_DOMAIN_CHARACTER_INVENTORY,
                2,
                item_view::DELTA_TYPE_CHARACTER_INVENTORY_V1,
                &bread,
            ),
        )
        .await?;

        tokio::time::timeout(Duration::from_secs(5), async {
            while !link
                .inventory_panel()
                .rows()
                .iter()
                .any(|item| item.handle == handle(3))
            {
                tokio::task::yield_now().await;
            }
        })
        .await?;
        assert_eq!(
            link.world_context_feedback().as_deref(),
            Some("Use with: completed")
        );
        assert!(!view.use_with_click(tile, &link), "the reply arms nothing");
        assert!(link.inventory_panel().selected_item().is_none());
        assert!(!link.inventory_select(handle(2)));
        assert!(link.inventory_select(handle(3)));
        assert!(link.inventory_panel().text().contains("3600 ×1"));
        assert!(link.inventory_use_with(), "the next targeted use can arm");
        driver.abort();
        assert!(driver.await.is_err());
        Ok(())
    })
}
