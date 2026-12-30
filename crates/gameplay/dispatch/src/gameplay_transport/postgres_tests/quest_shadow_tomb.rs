//! Crystal 201189f8 item_unmovable.lua:184, Fandom A Father's Burden.
use super::TestResult;
use super::source_map_walk_fixtures::{Place, tile, walk_premium};
use oteryn_protocol_oteryn::world_object::UseDisposition::{Committed, NothingToUse};

#[test]
fn shadow_tomb_shovel_opens_only_marked_sand() -> TestResult {
    let place = Place {
        from: tile(33253, 32832, -7),
        to: tile(33256, 32834, -7),
        start: tile(33254, 32833, -7),
    };
    walk_premium("shadow-tomb", place, |w| {
        Box::pin(async move {
            let at = tile(33255, 32833, -7);
            let shovel = "oteryn:item.tibia.i3457";
            w.give(shovel, at).await?;
            assert_eq!(w.shows(at, 0), Some(231));
            for _ in 0..100 {
                let command = crate::gameplay_transport::connection::UseCommand {
                    game_session_id: w.admitted.game_session_id,
                    command_id: w.admitted.continuity.next_command_id,
                    item_fence: w.admitted.item_fence,
                };
                let (result, payload) = w.use_tool_command(shovel, at, 0).await?;
                assert_eq!(result, Committed);
                if w.shows(at, 0) == Some(615) {
                    let intent = oteryn_protocol_oteryn::world_object::decode_use_intent_target(
                        w.admitted.continuity.selected_capabilities.as_slice(),
                        &payload,
                    )
                    .map_err(super::fixture::debug)?;
                    let replay = w
                        .owner
                        .items()
                        .use_terrain_tool(
                            w.admitted.runtime_actor.ok_or("actor")?,
                            command,
                            &intent,
                            None,
                            None,
                        )
                        .await
                        .map_err(|_| "terrain receipt")?;
                    assert_eq!(replay.map(|o| o.disposition), Some(Committed));
                    break;
                }
            }
            assert_eq!(w.shows(at, 0), Some(615));
            assert_eq!(w.use_tool(shovel, at, 0).await?, NothingToUse);
            assert_eq!(w.shows(at, 0), Some(615));
            Ok(())
        })
    })
}
