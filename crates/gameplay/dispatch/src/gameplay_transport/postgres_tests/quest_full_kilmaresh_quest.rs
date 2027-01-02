//! Fafnar's Wrath, through the investigation on the ambassador's rooftop.
//! Crystal 201189f8, 2-ambassadors-treason.lua and Kilmaresh Quest/Spoiler (88780).
use super::TestResult;
use super::classic_quests_fixtures::{install_positions, progress, talk, travel};
use super::fixture::{debug, id};
use super::qengine_rewards_fixtures::talk_outcome;
use super::quest_world_callbacks_fixtures::{callback, scenario::quest_npc_scenario};
use super::stealth_ring_quest_journey_fixtures::use_placement;
use crate::map::overlay::TilePos;
use oteryn_gameplay_quests::quest::world_callbacks::Position;
use oteryn_protocol_oteryn::world_object::UseDisposition;
use std::{sync::Arc, time::Instant};

const NAME: &str = "kilmaresh_ambassador_investigation";

#[test]
fn kilmaresh_ambassador_investigation() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    let start = Instant::now();
    let result = super::kill_reward_e2e_fixtures::scenario_thread::run_with_stack(
        NAME,
        256 << 20,
        investigate,
    );
    eprintln!(
        "POSTGRES_CASE_COMPLETED {NAME} duration={:?} success={}",
        start.elapsed(),
        result.is_ok()
    );
    result
}

fn giver() -> TestResult<(String, Position)> {
    let script: serde_json::Value = serde_json::from_str(include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../../content/dialogues/quest-rules-supplemental/q115-kilmaresh-investigation.json"
    )))?;
    let offer = &script["rules"][0];
    let npc = offer["npc"].as_str().ok_or("quest giver")?;
    let placement = super::npc_placement_fixtures::published(npc)?.ok_or("Eshaya placement")?;
    let cell = &placement["cell"];
    let at = Position {
        x: serde_json::from_value(cell["x"].clone())?,
        y: serde_json::from_value(cell["y"].clone())?,
        floor: -serde_json::from_value::<i8>(cell["floor"].clone())?,
    };
    Ok((npc.into(), at))
}

fn investigate() -> TestResult {
    let (_, at) = giver()?;
    // Premium, ordinary starting level, no quest items or progress.
    quest_npc_scenario(at, None, true, 16, |owner, a, _| {
        Box::pin(async move {
            let scrolls = callback("kilmaresh-scrolls")?;
            let soot = callback("kilmaresh-soot-paper")?;
            let scraps = callback("kilmaresh-paper-scraps")?;
            let track = &scrolls.storage[0].track;
            let (npc, at) = giver()?;
            let [eshaya] = install_positions(owner, a, [&npc], [at]).await?;
            talk(owner, a, eshaya, 601, "hi").await?;
            talk_outcome(owner, a, eshaya, 602, "yes").await?;
            assert_eq!(progress(owner, a, owner.character, track).await?, 0);
            let offer = talk(owner, a, eshaya, 603, "mission").await?;
            assert!(
                offer
                    .iter()
                    .any(|line| line.contains("Rathleton ambassador")),
                "{offer:?}"
            );
            assert_eq!(progress(owner, a, owner.character, track).await?, 0);
            let accepted = talk(owner, a, eshaya, 604, "yes").await?;
            assert!(
                accepted.iter().any(|line| line.contains("residence")),
                "{accepted:?}"
            );
            assert_eq!(progress(owner, a, owner.character, track).await?, 1);
            talk_outcome(owner, a, eshaya, 605, "mission").await?;
            assert_eq!(progress(owner, a, owner.character, track).await?, 1);

            let pile = scrolls.selector.native.as_ref().ok_or("pile of scrolls")?;
            let burnt = soot.selector.native.as_ref().ok_or("half burnt scroll")?;
            let paper = scraps
                .selector
                .native
                .as_ref()
                .ok_or("torn piece of paper")?;
            let roof = callback("kilmaresh-roof-landing")?
                .selector
                .position
                .ok_or("roof landing")?;
            let base = pile.position;
            let start = TilePos {
                x: base.x + 1,
                y: base.y,
                floor: base.floor,
            };
            let house = super::source_world_crop::compiled_region(
                TilePos {
                    x: base.x - 1,
                    y: roof.y - 1,
                    floor: base.floor,
                },
                TilePos {
                    x: paper.position.x + 2,
                    y: paper.position.y + 1,
                    floor: roof.floor,
                },
                start,
                owner
                    .active_generation
                    .and_then(|g| g.native_gameplay())
                    .ok_or("native gameplay")?,
            )?;
            // STEP checks the field ingress room as well as the movement cells.
            // Pin both and the travelling actor to the ambassador's house.
            let (_, activation) =
                super::death_ml_loss_composed_fixtures::production_generation_with_pin(
                    a.world_id,
                    "content-1",
                )?;
            let entry = activation.qualified_room();
            let cells = house
                .movement_cells(entry.movement_cells())
                .map_err(debug)?;
            let origin =
                super::quest_world_callbacks_fixtures::local(Position { x: start.x, ..base });
            // Keep the frame registered by the NPC harness for durable callbacks.
            let room = entry
                .bundle_view(
                    cells.clone(),
                    activation.frame_binding().digest(),
                    house.map_revision_digest(),
                    crate::content::NativeEntryStart {
                        x: origin.x,
                        y: origin.y,
                        floor: origin.floor,
                    },
                )
                .ok_or("ambassador's house room")?;
            let generation = owner.active_generation.ok_or("generation")?.identity();
            let pin = crate::foundation::ChannelContentPin::from_activation(
                a.world_id,
                1,
                generation.server_artifact_digest(),
                generation.client_artifact_digest(),
                room.frame_binding().digest(),
                room.map_revision_digest(),
                (origin.x, origin.y, origin.floor),
            );
            let mut runtime = crate::foundation::ChannelRuntimeV1::from_committed_assignment(
                a.world_id,
                a.channel_id,
                crate::foundation::NodeId::decode(&id(1)).map_err(debug)?,
                1,
                1,
                1,
                "runtime-scope-assignment:1",
                16,
                pin,
            )
            .map_err(debug)?;
            let reservation = runtime
                .reserve_fresh_session(a.game_session_id)
                .map_err(debug)?;
            let actor = runtime.commit_fresh_session(reservation).map_err(debug)?;
            assert_eq!(Some(actor), a.runtime_actor);
            runtime
                .initialize_pinned_test_position(actor, origin)
                .map_err(debug)?;
            owner.rooms = crate::gameplay_transport::SeamRooms::owned(Arc::new(room), false);
            owner.movement_cells = Arc::new(cells).into();
            *owner.runtime.lock().await = runtime;
            super::bind_admitted_lease(
                &owner.runtime,
                actor,
                a.item_fence.ok_or("house item fence")?,
            )
            .await?;
            for (item, stage) in [(pile, 2), (burnt, 3), (paper, 4)] {
                let p = item.position;
                travel(owner, a, Position { x: p.x + 1, ..p }).await?;
                let tile = TilePos {
                    x: p.x,
                    y: p.y,
                    floor: p.floor,
                };
                use_placement(owner, a, tile, item.ordinal, UseDisposition::Committed).await?;
                assert_eq!(progress(owner, a, owner.character, track).await?, stage);
            }
            // Move to the upper floor, then walk onto the roof through normal STEP dispatch.
            travel(
                owner,
                a,
                Position {
                    y: roof.y + 1,
                    ..roof
                },
            )
            .await?;
            assert_eq!(progress(owner, a, owner.character, track).await?, 4);
            super::classic_quest_native_fixtures::walk_to(owner, a, roof, 0).await?;
            assert_eq!(progress(owner, a, owner.character, track).await?, 5);
            Ok(())
        })
    })
}
