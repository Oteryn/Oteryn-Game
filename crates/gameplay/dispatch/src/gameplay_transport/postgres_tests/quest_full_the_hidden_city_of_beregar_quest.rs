//! Native route through the mine, crane station, Pythius and boots.
//! Premium characters travel from Mistrock through Fenrock to the lair at
//! levels 99 and 100 with a pick and mug. A level 130 character takes the
//! mine missions and defeats Pythius. Travel between distant sites is staged.
use super::fixture::id;
use super::{
    AdmittedSession, ComposedFreshAdmission, TestResult, beregar_railway_fixtures as railway,
    classic_quests_fixtures::{install_positions, talk},
    fixture::{Harness, debug},
    npc_placement_fixtures::published,
    quest_world_callbacks_fixtures::{input_item, scenario, scenario::quest_npc_scenario, wire},
};
use crate::content::channel_content_pin::ChannelContentPin;
use crate::foundation::ChannelRuntimeV1;
use crate::gameplay_transport::SeamRooms;
use oteryn_gameplay_entities::content_adapters::NativeGameplayRuntimeExt;
use oteryn_gameplay_quests::quest::world_callbacks::{self, Offering, Position};
use oteryn_protocol_oteryn::world_spatial::{StepDirection, encode_step_intent};
use oteryn_protocol_oteryn::{world_object::UseDisposition, world_spatial_entities::EntityRef};
use std::{sync::Arc, time::Instant};

fn contact(key: &str) -> TestResult<Position> {
    let row = published(key)?.ok_or("Beregar NPC")?;
    let mut p: Position = serde_json::from_value(row["cell"].clone())?;
    p.floor = -p.floor;
    Ok(p)
}

// STEP reads the field room as well as the movement index. Pin both to
// the same native scene before placing the player or any of the NPCs.
async fn install_world(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    a: &AdmittedSession,
    entry: Position,
    portal: Position,
    lair: Position,
    stone: Position,
    arena: Position,
) -> TestResult {
    use super::l6_world_pickups_fixtures::{NativeCrop, native_scene_with_appearances};
    use super::quest_world_callbacks_fixtures::{callback, local};
    let crack = callback("the_hidden_city_of_beregar/fenrock-pick-entrance")?;
    let discovery = callback("the_hidden_city_of_beregar/discover-ore-wagon")?;
    let target = crack.selector.position.ok_or("crack")?;
    let landing = crack.teleport.ok_or("landing")?;
    let wagon = discovery.selector.position.ok_or("wagon")?;
    macro_rules! crop {
        ($at:expr,$file:literal) => {{
            let pos = $at;
            NativeCrop {
                bytes: include_bytes!(concat!(
                    env!("CARGO_MANIFEST_DIR"),
                    "/../../../content/world/placements/region-",
                    $file,
                    ".b3"
                )),
                region: (u8::try_from(-pos.floor)?, pos.x / 256, pos.y / 256),
                bounds: (pos.x - 1, pos.y - 1, pos.x + 2, pos.y + 2),
                start: (pos.x, pos.y),
                expected: vec![],
            }
        }};
    }
    let native = owner
        .active_generation
        .and_then(|g| g.native_gameplay())
        .ok_or("native")?;
    let mut cave = crop!(stone, "z15-x127-y122");
    cave.bounds = (stone.x - 1, stone.y - 6, stone.x + 3, stone.y + 2);
    let mut boss = crop!(arena, "z15-x127-y122");
    boss.bounds = (arena.x - 1, arena.y - 5, arena.x + 14, arena.y + 10);
    let mut north = crop!(portal, "z15-x127-y122");
    north.bounds = (portal.x - 10, portal.y - 1, portal.x + 2, portal.y + 7);
    let mut tunnel = crop!(
        Position {
            x: 32616,
            y: 31513,
            floor: -9
        },
        "z09-x127-y123"
    );
    tunnel.bounds = (32614, 31512, 32625, 31515);
    let gates = |x| -> TestResult<NativeCrop> {
        let mut gate = crop!(
            Position {
                x,
                y: 31422,
                floor: -9
            },
            "z09-x127-y122"
        );
        gate.bounds = (x - 1, 31421, x + 2, 31423);
        Ok(gate)
    };
    let mut station = crop!(
        Position {
            x: 32699,
            y: 31492,
            floor: -11
        },
        "z11-x127-y123"
    );
    station.bounds = (32689, 31490, 32719, 31498);
    let mut maze = crop!(
        Position {
            x: 32687,
            y: 31470,
            floor: -13
        },
        "z13-x127-y122"
    );
    maze.bounds = (32681, 31454, 32693, 31473);
    let map = native_scene_with_appearances(
        native,
        vec![
            crop!(entry, "z07-x127-y122"),
            crop!(target, "z09-x127-y122"),
            crop!(landing, "z10-x127-y122"),
            crop!(wagon, "z09-x127-y122"),
            crop!(lair, "z14-x127-y122"),
            gates(32569)?,
            gates(32600)?,
            station,
            crop!(
                Position {
                    x: 32660,
                    y: 31494,
                    floor: -13
                },
                "z13-x127-y123"
            ),
            maze,
            crop!(
                Position {
                    x: 32638,
                    y: 31960,
                    floor: -10
                },
                "z10-x127-y124"
            ),
            tunnel,
            cave,
            boss,
            north,
        ],
        &[],
        &[
            1272, 1608, 1613, 1624, 1949, 5815, 7121, 7122, 7123, 7124, 7125, 7126, 7127, 7128,
            7129, 7130, 7132, 7813, 7921, 8914, 9120, 9126,
        ],
    )?;
    let start = local(entry);
    let (_, activated) = super::death_ml_loss_composed_fixtures::production_generation_with_pin(
        a.world_id,
        "content-1",
    )?;
    let generation = owner.active_generation.ok_or("generation")?;
    assert_eq!(
        generation.identity().server_artifact_digest(),
        activated.identity().server_artifact_digest()
    );
    let cells = map
        .movement_cells(activated.qualified_room().movement_cells())
        .map_err(debug)?;
    let frame = activated.frame_binding().digest();
    let room = activated
        .qualified_room()
        .bundle_view(
            cells.clone(),
            frame,
            map.map_revision_digest(),
            crate::content::NativeEntryStart {
                x: start.x,
                y: start.y,
                floor: start.floor,
            },
        )
        .ok_or("Beregar room")?;
    let pin = ChannelContentPin::from_activation(
        a.world_id,
        1,
        generation.identity().server_artifact_digest(),
        generation.identity().client_artifact_digest(),
        frame,
        map.map_revision_digest(),
        (start.x, start.y, start.floor),
    );
    let mut runtime = ChannelRuntimeV1::from_committed_assignment(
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
    runtime.use_classic_creature_deaths().map_err(debug)?;
    let reservation = runtime
        .reserve_fresh_session(a.game_session_id)
        .map_err(debug)?;
    let actor = runtime.commit_fresh_session(reservation).map_err(debug)?;
    assert_eq!(Some(actor), a.runtime_actor);
    runtime
        .initialize_pinned_test_position(actor, start)
        .map_err(debug)?;
    native
        .install_companion_policies(&mut runtime)
        .map_err(debug)?;
    owner.rooms = SeamRooms::owned(Arc::new(room), false);
    owner.movement_cells = Arc::new(cells).into();
    *owner.runtime.lock().await = runtime;
    Ok(())
}

async fn opening(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    a: &mut AdmittedSession,
    h: &Harness,
    npc: EntityRef,
) -> TestResult {
    use super::quest_world_callbacks_fixtures::callback;
    let crack = callback("the_hidden_city_of_beregar/fenrock-pick-entrance")?;
    let discovery = callback("the_hidden_city_of_beregar/discover-ore-wagon")?;
    let target = crack.selector.position.ok_or("crack")?;
    let landing = crack.teleport.ok_or("Fenrock landing")?;
    let wagon = discovery.selector.position.ok_or("discovery")?;
    talk(owner, a, npc, 4100, "hi").await?;
    let clue = talk(owner, a, npc, 4101, "mistrock").await?;
    assert!(clue.iter().any(|line| line.contains("Fenrock")));
    let stage = async |key: &str| -> TestResult<i64> {
        Ok(
            sqlx::query_scalar("SELECT value FROM game_character_quest_tracks WHERE track_key=$1")
                .bind(key)
                .fetch_one(&h.pool)
                .await?,
        )
    };
    assert_eq!(stage(&crack.storage[0].track).await?, 1);
    talk(owner, a, npc, 4102, "bye").await?;
    let actor = a.runtime_actor.ok_or("actor")?;
    let approach = [(1, 0), (-1, 0), (0, 1), (0, -1)]
        .into_iter()
        .map(|(x, y)| Position {
            x: target.x.saturating_add_signed(x),
            y: target.y.saturating_add_signed(y),
            ..target
        })
        .find(|p| super::classic_quest_native_fixtures::walkable(owner, *p))
        .ok_or("Fenrock approach")?;
    super::l6_native_signs_fixtures::relocate(owner, actor, a.game_session_id, approach).await?;
    let fence = owner
        .current_quest_fence(a.game_session_id)
        .await
        .map_err(debug)?
        .ok_or("fence")?;
    let pick = Offering {
        position: approach,
        item: crack.item_on_target.as_ref().ok_or("pick")?.item.clone(),
        count: 1,
    };
    input_item(owner, fence.item_fence(), &pick, 499, true).await?;
    owner.admit_quest_session(a).await;
    super::qd_world_fixtures::select_talk_capabilities(
        owner,
        a,
        &[3, 4, 6, 11, 12, 13, 15, 16, 17, 18],
    )?;
    assert_eq!(
        super::classic_quest_native_fixtures::use_tool(
            owner,
            a,
            3456,
            target,
            u8::try_from(crack.selector.ordinal.ok_or("crack ordinal")?)?,
            0
        )
        .await?,
        UseDisposition::Committed
    );
    assert_eq!(
        super::l6_paradox_native_fixtures::at(owner, a).await?,
        landing
    );
    let (at, direction) = [
        (1, 0, StepDirection::West),
        (-1, 0, StepDirection::East),
        (0, 1, StepDirection::North),
        (0, -1, StepDirection::South),
    ]
    .into_iter()
    .map(|(x, y, d)| {
        (
            Position {
                x: wagon.x.saturating_add_signed(x),
                y: wagon.y.saturating_add_signed(y),
                ..wagon
            },
            d,
        )
    })
    .find(|(p, _)| super::classic_quest_native_fixtures::walkable(owner, *p))
    .ok_or("wagon approach")?;
    super::l6_native_signs_fixtures::relocate(owner, actor, a.game_session_id, at).await?;
    step(owner, a, direction).await?;
    assert_eq!(stage(&discovery.storage[0].track).await?, 1);
    Ok(())
}

async fn crane(
    h: &Harness,
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    a: &mut AdmittedSession,
) -> TestResult {
    use super::classic_quest_native_fixtures::{use_object, use_tool};
    use super::l6_native_signs_fixtures::relocate;
    use UseDisposition::{Committed, Rejected};
    let actor = a.runtime_actor.ok_or("actor")?;
    let at = |x, y| Position { x, y, floor: -11 };

    let oven = at(32699, 31494);
    let fence = owner
        .current_quest_fence(a.game_session_id)
        .await
        .map_err(debug)?
        .ok_or("fence")?;
    for (id, tool) in [(520, 3457), (521, 5467)] {
        input_item(
            owner,
            fence.item_fence(),
            &Offering {
                position: oven,
                item: format!("oteryn:item.tibia.i{tool}"),
                count: 1,
            },
            id,
            true,
        )
        .await?;
    }
    owner.admit_quest_session(a).await;
    for rail in [32692, 32694] {
        let wagon = at(rail, 31495);
        let lever = at(rail + 1, 31495);
        relocate(owner, actor, a.game_session_id, at(rail, 31496)).await?;
        assert_eq!(
            use_object(owner, a, wagon, 1).await?,
            Rejected,
            "bare track"
        );
        assert_eq!(
            use_object(owner, a, lever, 1).await?,
            Rejected,
            "cold engine"
        );
        relocate(owner, actor, a.game_session_id, at(32699, 31493)).await?;
        assert_eq!(
            use_tool(owner, a, 5467, oven, 1, 0).await?,
            Rejected,
            "no fuel"
        );
        for x in [32699, 32702, 32705, 32708, 32711, 32714] {
            relocate(owner, actor, a.game_session_id, at(x, 31491)).await?;
            let ordinal = if x == 32699 { 2 } else { 1 };
            assert_eq!(
                use_object(owner, a, at(x, 31492), ordinal).await?,
                Committed,
                "outbound {x}"
            );
            assert_eq!(
                use_object(owner, a, at(x, 31492), ordinal).await?,
                Rejected,
                "vacated {x}"
            );
        }
        relocate(owner, actor, a.game_session_id, at(32716, 31492)).await?;
        owner.clock_origin -= std::time::Duration::from_secs(2);
        assert_eq!(
            use_tool(owner, a, 3457, at(32717, 31492), 1, 0).await?,
            Committed,
            "load"
        );
        for x in [32717, 32715, 32712, 32709, 32706, 32703, 32700] {
            // The north wall occupies the tile directly above the last bend.
            let stand = if x == 32703 { 32702 } else { x.min(32716) };
            relocate(owner, actor, a.game_session_id, at(stand, 31491)).await?;
            assert_eq!(
                use_object(owner, a, at(x, 31492), 1).await?,
                Committed,
                "return {x}"
            );
        }
        relocate(owner, actor, a.game_session_id, at(32699, 31493)).await?;
        owner.clock_origin -= std::time::Duration::from_secs(2);
        assert_eq!(
            use_tool(owner, a, 3457, at(32699, 31492), 2, 0).await?,
            Committed,
            "unload"
        );
        owner.clock_origin -= std::time::Duration::from_secs(2);
        assert_eq!(
            use_tool(owner, a, 5467, oven, 1, 0).await?,
            Committed,
            "ignite"
        );
        for ready in [false, true] {
            relocate(owner, actor, a.game_session_id, at(32699, 31496)).await?;
            step(owner, a, StepDirection::North).await?;
            assert_eq!(
                super::l6_paradox_native_fixtures::at(owner, a).await?,
                at(32699, 31495)
            );
            step(owner, a, StepDirection::South).await?;
            relocate(owner, actor, a.game_session_id, at(rail, 31496)).await?;
            assert_eq!(
                use_object(owner, a, lever, 1).await?,
                if ready { Committed } else { Rejected },
                "pressure"
            );
        }
        assert_eq!(
            use_object(owner, a, lever, 1).await?,
            Rejected,
            "cannot duplicate wagon"
        );
        assert_eq!(use_object(owner, a, wagon, 1).await?, Committed);
        if rail == 32694 {
            let patch = Position {
                x: 32659,
                y: 31493,
                floor: -13,
            };
            assert_eq!(
                super::l6_paradox_native_fixtures::at(owner, a).await?,
                Position {
                    x: 32661,
                    y: 31495,
                    floor: -13
                }
            );
            relocate(
                owner,
                actor,
                a.game_session_id,
                Position {
                    x: 32660,
                    y: 31494,
                    floor: -13,
                },
            )
            .await?;
            assert_eq!(use_object(owner, a, patch, 2).await?, Committed);
            owner.admit_quest_session(a).await;
            assert_ne!(use_object(owner, a, patch, 2).await?, Committed);
            let mushrooms:i64=sqlx::query_scalar("SELECT coalesce(sum(quantity),0)::bigint FROM game_item_instances WHERE lifecycle=1 AND definition_production_key='oteryn:item.tibia.i3725'").fetch_one(&h.pool).await?;
            assert_eq!(mushrooms, 10);
            continue;
        }
        assert_eq!(
            super::l6_paradox_native_fixtures::at(owner, a).await?,
            Position {
                x: 32687,
                y: 31470,
                floor: -13
            }
        );
        pathfinder(owner, a, h).await?;
    }
    Ok(())
}

async fn pathfinder(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    a: &mut AdmittedSession,
    h: &Harness,
) -> TestResult {
    use super::classic_quest_native_fixtures::use_object;
    use super::l6_native_signs_fixtures::relocate;
    let actor = a.runtime_actor.ok_or("maze actor")?;
    let pos = |x, y| Position { x, y, floor: -13 };
    let wagon = pos(32688, 31471);
    let awards = || {
        sqlx::query_scalar::<_,i64>("SELECT count(*) FROM game_account_achievements WHERE achievement_key='oteryn:achievement/unlikely_pathfinder'").fetch_one(&h.pool)
    };
    assert_ne!(
        use_object(owner, a, wagon, 2).await?,
        UseDisposition::Committed
    );
    assert_eq!(awards().await?, 0);
    // Native starting forms 7129, 7127, 7125, 7123. Crystal cycles 7121..7130.
    for (x, y, turns) in [
        (32689, 31470, 5),
        (32691, 31464, 8),
        (32685, 31465, 7),
        (32683, 31455, 1),
    ] {
        relocate(owner, actor, a.game_session_id, pos(x, y + 1)).await?;
        for turn in 0..turns {
            assert_eq!(
                use_object(owner, a, pos(x, y), 1).await?,
                UseDisposition::Committed,
                "lever {x} turn {turn}"
            );
        }
    }
    for _ in 0..2 {
        relocate(owner, actor, a.game_session_id, pos(32687, 31470)).await?;
        assert_eq!(
            use_object(owner, a, wagon, 2).await?,
            UseDisposition::Committed
        );
        assert_eq!(
            super::l6_paradox_native_fixtures::at(owner, a).await?,
            Position {
                x: 32638,
                y: 31960,
                floor: -10
            }
        );
        assert_eq!(awards().await?, 1);
        owner.admit_quest_session(a).await;
    }
    Ok(())
}

async fn tavern_gates(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    a: &mut AdmittedSession,
) -> TestResult {
    use super::classic_quest_native_fixtures::use_object;
    use super::l6_native_signs_fixtures::relocate;
    use crate::map::{overlay::TilePos, view::MapFacts};
    let actor = a.runtime_actor.ok_or("actor")?;
    let at = |x, y| Position { x, y, floor: -9 };
    for gate in [32569, 32600] {
        // Each lever must operate the same two bars, regardless of its own orientation.
        for (x, closed) in [
            (gate - 1, true),
            (gate + 1, false),
            (gate + 1, true),
            (gate - 1, false),
        ] {
            relocate(owner, actor, a.game_session_id, at(x, 31422)).await?;
            assert_eq!(
                use_object(owner, a, at(x, 31421), 1).await?,
                UseDisposition::Committed
            );
            for y in [31421, 31422] {
                let mut objects: Vec<_> = owner
                    .bundle_map()
                    .ok_or("gate map")?
                    .facts
                    .movement_items(TilePos {
                        x: gate,
                        y,
                        floor: -9,
                    })
                    .iter()
                    .map(|item| item.facts.appearance_id)
                    .collect();
                objects.sort_unstable();
                assert_eq!(objects, if closed { vec![1608, 1613] } else { vec![] });
            }
        }
        relocate(owner, actor, a.game_session_id, at(gate, 31422)).await?;
        assert_eq!(
            use_object(owner, a, at(gate - 1, 31421), 1).await?,
            UseDisposition::Occupied
        );
    }
    Ok(())
}

async fn tunnel_repair(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    a: &mut AdmittedSession,
    h: &Harness,
) -> TestResult {
    use super::classic_quest_native_fixtures::{use_object, use_tool};
    use super::l6_native_signs_fixtures::relocate;
    let actor = a.runtime_actor.ok_or("actor")?;
    let at = |x, y| Position { x, y, floor: -9 };
    let rubble = at(32619, 31514);
    let wall = at(32617, 31513);
    relocate(owner, actor, a.game_session_id, at(32618, 31514)).await?;
    owner.clock_origin -= std::time::Duration::from_secs(2);
    assert_eq!(
        use_tool(owner, a, 3456, rubble, 3, 0).await?,
        UseDisposition::Rejected,
        "unsupported rubble must hold up the tunnel"
    );
    let fence = owner
        .current_quest_fence(a.game_session_id)
        .await
        .map_err(debug)?
        .ok_or("fence")?;
    let kit = Offering {
        position: wall,
        item: "oteryn:item.tibia.i7785".into(),
        count: 1,
    };
    for id in [510, 511] {
        input_item(owner, fence.item_fence(), &kit, id, true).await?;
    }
    owner.admit_quest_session(a).await;
    for expected in [UseDisposition::Committed, UseDisposition::NothingToUse] {
        owner.clock_origin -= std::time::Duration::from_secs(2);
        assert_eq!(use_tool(owner, a, 7785, wall, 0, 0).await?, expected);
    }
    let remaining: i64 = sqlx::query_scalar(
        "SELECT coalesce(sum(quantity),0)::bigint FROM game_item_instances WHERE lifecycle=1 AND definition_production_key=$1",
    ).bind(&kit.item).fetch_one(&h.pool).await?;
    assert_eq!(remaining, 1);
    owner.clock_origin -= std::time::Duration::from_secs(2);
    assert_eq!(
        use_tool(owner, a, 3456, rubble, 3, 0).await?,
        UseDisposition::Committed
    );
    relocate(owner, actor, a.game_session_id, at(32616, 31513)).await?;
    assert_eq!(
        use_object(owner, a, at(32615, 31514), 2).await?,
        UseDisposition::Committed
    );
    assert_eq!(
        super::l6_paradox_native_fixtures::at(owner, a).await?,
        at(32624, 31514)
    );
    relocate(owner, actor, a.game_session_id, at(32618, 31514)).await?;
    owner.clock_origin -= std::time::Duration::from_secs(2);
    assert_eq!(
        use_tool(owner, a, 3456, rubble, 3, 0).await?,
        UseDisposition::Rejected
    );
    Ok(())
}

async fn step(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    a: &mut AdmittedSession,
    direction: StepDirection,
) -> TestResult {
    let actor = a.runtime_actor.ok_or("actor")?;
    owner.clock_origin -= std::time::Duration::from_secs(2);
    wire(
        owner,
        a,
        a.continuity.next_command_id,
        1,
        encode_step_intent(direction),
    )
    .await?;
    assert!(
        crate::gameplay_transport::within_operation(
            tokio::time::Instant::now() + crate::durability::ROOT_RECOVERY_WINDOW,
            owner.settle_step_publications(actor, a.game_session_id)
        )
        .await?
    );
    Ok(())
}

async fn lair(
    can_enter: bool,
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    a: &mut AdmittedSession,
    h: &Harness,
) -> TestResult {
    let keys = ["oteryn:npc.maris_mistrock", "oteryn:npc.pythius_the_rotten"];
    let p = contact(keys[1])?;
    let rows =
        world_callbacks::resolved_callbacks(owner.quest_catalogue.as_ref().ok_or("catalogue")?)?;
    let dungeon = rows
        .iter()
        .find(|r| r.key.ends_with("/beregar/pythius-dungeon"))
        .ok_or("dungeon")?
        .clone();
    let chamber = rows
        .iter()
        .find(|r| r.key.ends_with("/beregar/open-pythius-portal"))
        .ok_or("chamber")?
        .clone();
    let entrance = rows
        .iter()
        .find(|r| r.key.ends_with("/beregar/fight-pythius"))
        .ok_or("fight")?
        .clone();
    let exit = rows
        .iter()
        .find(|r| r.key.ends_with("/beregar/reward-room"))
        .ok_or("exit")?
        .clone();
    let portal = dungeon.selector.position.ok_or("dungeon tile")?;
    let player = &entrance
        .effects
        .encounter
        .as_ref()
        .ok_or("encounter")?
        .players[0];
    let stone = chamber.selector.native.as_ref().ok_or("stone")?.position;
    let start = Position {
        y: contact(keys[0])?.y + 2,
        ..contact(keys[0])?
    };
    install_world(
        owner,
        a,
        start,
        portal,
        dungeon.teleport.ok_or("landing")?,
        stone,
        player.to,
    )
    .await?;
    let [maris, npc] = install_positions(owner, a, keys, [contact(keys[0])?, p]).await?;
    opening(owner, a, h, maris).await?;
    if can_enter {
        tunnel_repair(owner, a, h).await?;
        tavern_gates(owner, a).await?;
        crane(h, owner, a).await?;
    }
    eprintln!(
        "POSTGRES_BEREGAR Fenrock and wagon discovery committed, chamber eligible={can_enter}"
    );
    let actor = a.runtime_actor.ok_or("actor")?;
    super::l6_native_signs_fixtures::relocate(
        owner,
        actor,
        a.game_session_id,
        Position { x: p.x + 1, ..p },
    )
    .await?;
    let fence = owner
        .current_quest_fence(a.game_session_id)
        .await
        .map_err(debug)?
        .ok_or("fence")?;
    let mug = Offering {
        item: "oteryn:item.tibia.i2903".into(),
        count: 1,
        position: p,
    };
    input_item(owner, fence.item_fence(), &mug, 500, true).await?;
    owner.admit_quest_session(a).await;
    let count = async || -> TestResult<i64> {
        Ok(sqlx::query_scalar("SELECT coalesce(sum(quantity),0)::bigint FROM game_item_instances WHERE lifecycle=1 AND definition_production_key=$1").bind(&mug.item).fetch_one(&h.pool).await?)
    };
    assert_eq!(count().await?, 1);
    for (i, word) in [
        "hi",
        "mission",
        "undead",
        "treasure",
        "yes",
        "offer",
        "yes",
        "golden mug",
        "bye",
    ]
    .into_iter()
    .enumerate()
    {
        talk(owner, a, npc, 5000 + u64::try_from(i)?, word).await?;
    }
    assert_eq!(count().await?, 0);
    let paid: i64 =
        sqlx::query_scalar("SELECT value FROM game_character_quest_tracks WHERE track_key=$1")
            .bind(&dungeon.state_ops[0].track)
            .fetch_one(&h.pool)
            .await?;
    assert!(paid > 0);
    super::l6_native_signs_fixtures::relocate(
        owner,
        actor,
        a.game_session_id,
        Position {
            y: portal.y + 1,
            ..portal
        },
    )
    .await?;
    step(owner, a, StepDirection::North).await?;
    assert_eq!(
        super::l6_paradox_native_fixtures::at(owner, a).await?,
        dungeon.teleport.ok_or("landing")?
    );
    let entered: i64 =
        sqlx::query_scalar("SELECT value FROM game_character_quest_tracks WHERE track_key=$1")
            .bind(&dungeon.storage[0].track)
            .fetch_one(&h.pool)
            .await?;
    assert_eq!(entered, 1);
    let stone = chamber.selector.native.ok_or("stone")?;
    super::l6_native_signs_fixtures::relocate(
        owner,
        actor,
        a.game_session_id,
        Position {
            x: stone.position.x + 1,
            y: stone.position.y - 1,
            ..stone.position
        },
    )
    .await?;
    let result = super::classic_quest_native_fixtures::use_tool(
        owner,
        a,
        3456,
        stone.position,
        stone.ordinal,
        0,
    )
    .await?;
    let opened: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM game_character_quest_tracks WHERE track_key=$1 AND value>0)",
    )
    .bind(&chamber.storage[0].track)
    .fetch_one(&h.pool)
    .await?;
    if !can_enter {
        assert_ne!(result, UseDisposition::Committed);
        assert!(!opened, "level 99 must not open the chamber");
        return Ok(());
    }
    assert_eq!(result, UseDisposition::Committed);
    assert!(opened);
    let encounter = entrance.effects.encounter.as_ref().ok_or("encounter")?;
    let player = &encounter.players[0];
    super::l6_native_signs_fixtures::relocate(
        owner,
        actor,
        a.game_session_id,
        Position {
            x: player.from.x + 1,
            ..player.from
        },
    )
    .await?;
    step(owner, a, StepDirection::West).await?;
    assert_eq!(
        super::l6_paradox_native_fixtures::at(owner, a).await?,
        player.to
    );
    let subjects = owner
        .runtime
        .lock()
        .await
        .current_live_creature_census()
        .map_err(debug)?;
    assert_eq!(subjects.len(), 1);
    let doorway = exit.selector.position.ok_or("escape tile")?;
    super::l6_native_signs_fixtures::relocate(
        owner,
        actor,
        a.game_session_id,
        Position {
            y: doorway.y - 1,
            ..doorway
        },
    )
    .await?;
    step(owner, a, StepDirection::South).await?;
    assert_eq!(
        super::l6_paradox_native_fixtures::at(owner, a).await?,
        exit.teleport.ok_or("escape landing")?
    );
    assert!(
        owner
            .runtime
            .lock()
            .await
            .current_live_creature_census()
            .map_err(debug)?
            .is_empty()
    );
    let fighting: i64 =
        sqlx::query_scalar("SELECT value FROM game_character_quest_tracks WHERE track_key=$1")
            .bind(&exit.storage[0].track)
            .fetch_one(&h.pool)
            .await?;
    assert_eq!(fighting, 0);
    let boots:i64=sqlx::query_scalar("SELECT count(*) FROM game_item_instances WHERE lifecycle=1 AND definition_production_key='oteryn:item.tibia.i9019'").fetch_one(&h.pool).await?;
    assert_eq!(boots, 0);
    Ok(())
}

fn play() -> TestResult {
    let maris = contact("oteryn:npc.maris_mistrock")?;
    let approach = Position {
        x: maris.x + 1,
        y: maris.y - 1,
        ..maris
    };
    scenario("npcfix-m38-mistrock-free", approach, false)?;
    quest_npc_scenario(approach, Some(99), true, 16, |owner, a, h| {
        Box::pin(lair(false, owner, a, h))
    })?;
    quest_npc_scenario(approach, Some(100), true, 16, |owner, a, h| {
        Box::pin(lair(true, owner, a, h))
    })?;
    // This route prepares three gear wheels, cake, coins, mug and pick. It earns
    // the ring, fights Pythius, checks one pair, refuses a second USE and equips it.
    let entry = railway::lift_callback()?.selector.position.ok_or("lift")?;
    scenario(railway::NAME, entry, false)
}

#[test]
fn beregar_mistrock_lair_and_boots_slice() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    let start = Instant::now();
    let result = super::kill_reward_e2e_fixtures::scenario_thread::run_with_stack(
        "beregar-slice",
        256 << 20,
        play,
    );
    eprintln!(
        "POSTGRES_CASE_COMPLETED beregar-slice duration={:?} success={}",
        start.elapsed(),
        result.is_ok()
    );
    result
}
