use oteryn_gameplay_world::map::view::MapFacts;
use super::fixture::{Harness, debug};

use super::{AdmittedSession, ComposedFreshAdmission, TestResult};

use crate::content::native_gameplay::NativeGameplayState;

use oteryn_gameplay_quests::quest::{
    QuestStateCatalogue,
    authored_bindings::Bindings,
    world_callbacks::{Callback, Position},
};

/// The Secret Library's credit for the Flaming Orchid.
const ORCHID_CREDIT: &str =
    "oteryn:quest-progress/quest/u11_80/the_secret_library/asuras/flamming_orchid";

pub(super) fn stage(name: &str) -> TestResult<&str> {
    name.rsplit('-').next().ok_or_else(|| "Asura stage".into())
}

fn bindings() -> TestResult<Bindings> {
    let b = Bindings::parse(include_bytes!(
        "../../../../../../../content/quests/authored-bindings/engenc-asura-palace.json"
    ))?;
    b.verify_embedded_recipe_evidence()?;
    Ok(b)
}

pub(super) fn callback(name: &str) -> TestResult<Callback> {
    let key = if name == FULL_JOURNEY {
        "oteryn:quest-callback/m01b/asura-palace/s1/entry".to_owned()
    } else {
        format!("oteryn:quest-callback/engenc/asura/{}/entry", stage(name)?)
    };
    bindings()?
        .world_callbacks()
        .find(|c| c.key == key)
        .cloned()
        .ok_or_else(|| "Asura entry".into())
}

pub(super) fn start(name: &str) -> TestResult<Position> {
    if name == FULL_JOURNEY {
        return Ok(PALACE_START);
    }
    if name.ends_with("-fire-side-orchid") {
        let door = callback(name)?.selector.native.ok_or("native door")?.position;
        return Ok(Position { x: door.x - 1, ..door });
    }
    Ok(callback(name)?
        .effects
        .encounter
        .as_ref()
        .ok_or("encounter")?
        .players[0]
        .from)
}

pub(super) fn catalogue(name: &str) -> TestResult<QuestStateCatalogue> {
    let mut b = bindings()?;
    // Isolate each real caller at its authored predecessor, with no fabricated receipts.
    let predecessor = match stage(name)? {
        "s2" => "oteryn:quest-progress/authored/asura_palace_quest/s1",
        "s3" => "oteryn:quest-progress/engenc/asura/s2/opened",
        "s4" => "oteryn:quest-progress/engenc/asura/s3/opened",
        "orchid" => "oteryn:quest-progress/engenc/asura/hydra/count",
        _ => return Err("Asura stage".into()),
    };
    b.quests[0]
        .tracks
        .iter_mut()
        .find(|t| t.key == predecessor)
        .ok_or("predecessor")?
        .initial = if stage(name)? == "orchid" { 3 } else { 1 };
    if stage(name)? == "orchid" {
        b.quests[0].tracks.iter_mut().find(|t| t.key == "oteryn:quest-progress/engenc/asura/s4/opened")
            .ok_or("energy chamber predecessor")?.initial = 1;
        b.quests[0].tracks.iter_mut().find(|t| t.key == "oteryn:quest-progress/engenc/asura/s3/count")
            .ok_or("fire defender kills")?.initial = 2;
        b.quests[0]
            .tracks
            .iter_mut()
            .find(|t| t.key == "oteryn:quest-progress/engenc/asura/s3/opened")
            .ok_or("fire chamber predecessor")?
            .initial = 1;
    }
    let progress = if name.ends_with("-fire-side-orchid") {
        Some("s3")
    } else if name.contains("-reentry-") {
        Some(stage(name)?)
    } else {
        None
    };
    if let Some(stage) = progress {
        for (track, value) in [("entered", 1), ("count", 2)] {
            let key = format!("oteryn:quest-progress/engenc/asura/{stage}/{track}");
            b.quests[0]
                .tracks
                .iter_mut()
                .find(|track| track.key == key)
                .ok_or("saved chamber progress")?
                .initial = value;
        }
    }
    let base = if stage(name)? == "orchid" {
        let published = oteryn_gameplay_quests::quest::loader::load_embedded_quest_state("content-1").map_err(debug)?;
        let tarun = published.catalogue().track("oteryn:quest-progress/quest/u10_80/the_lost_brother_quest")
            .ok_or("published Tarun report")?.clone();
        let orchid = published.catalogue().track(ORCHID_CREDIT)
            .ok_or("published Orchid credit")?.clone();
        QuestStateCatalogue::new("content-1", vec![tarun, orchid], vec![]).map_err(debug)?
    } else {
        QuestStateCatalogue::empty("content-1").ok_or("catalogue")?
    };
    Ok(b.attach(&base)?)
}

fn library_portal() -> TestResult<super::l6_world_pickups_fixtures::ExpectedTeleport> {
    let packet: serde_json::Value = serde_json::from_str(include_str!(
        "../../../../../../../content/world/transitions/teleports-00000-00499.json"
    ))?;
    let portal = packet["records"]
        .as_array()
        .ok_or("native teleport records")?
        .iter()
        .map(|row| &row["declaration"])
        .find(|row| row["identity"]["key"] == "oteryn:transition.teleport.x32962_y32673_z2")
        .ok_or("library portal")?;
    let coordinates = |key: &str| -> TestResult<(u16, u16, u8)> {
        let point = &portal[key];
        Ok((
            u16::try_from(point["x"].as_u64().ok_or("portal x")?)?,
            u16::try_from(point["y"].as_u64().ok_or("portal y")?)?,
            u8::try_from(point["floor"].as_u64().ok_or("portal floor")?)?,
        ))
    };
    Ok(super::l6_world_pickups_fixtures::ExpectedTeleport {
        position: coordinates("from")?,
        ordinal: 1,
        destination: coordinates("to")?,
    })
}

pub(super) fn world(
    native: &NativeGameplayState,
    name: &str,
) -> TestResult<crate::map::boot::BundleWorld> {
    if name == FULL_JOURNEY {
        let mut cells = Vec::new();
        for callback in bindings()?.world_callbacks() {
            cells.extend(callback.selector.native.iter().map(|site| site.position));
            if let Some(encounter) = &callback.effects.encounter {
                cells.extend([encounter.room_min, encounter.room_max]);
                cells.extend(encounter.players.iter().flat_map(|player| [player.from, player.to]));
                cells.extend(encounter.monsters.iter().map(|monster| monster.position));
            }
        }
        return super::qc_pinned_world::crop(native, PALACE_START, &cells);
    }
    use super::l6_world_pickups_fixtures::{ExpectedTile, NativeCrop, native_scene_with_appearances};
    let cb = callback(name)?;
    let at = cb.selector.native.as_ref().ok_or("entry position")?.position;
    let staging = start(name)?;
    let (bytes, region, bounds, ids) = match stage(name)? {
        "s2" => (
            include_bytes!("../../../../../../../content/world/placements/region-z03-x128-y127.b3")
                .as_slice(),
            (3, 128, 127),
            (32958, 32674, 32961, 32677),
            vec![923, 21973],
        ),
        "s3" => (
            include_bytes!("../../../../../../../content/world/placements/region-z02-x128-y127.b3")
                .as_slice(),
            (2, 128, 127),
            (32952, 32676, 32962, 32683),
            vec![923],
        ),
        "s4" => (
            include_bytes!("../../../../../../../content/world/placements/region-z02-x128-y127.b3")
                .as_slice(),
            (2, 128, 127),
            (32942, 32675, 32950, 32683),
            vec![923],
        ),
        "orchid" => (
            include_bytes!("../../../../../../../content/world/placements/region-z02-x128-y127.b3")
                .as_slice(),
            (2, 128, 127),
            (32952, 32673, 32963, 32683),
            vec![927, 1674],
        ),
        _ => return Err("Asura stage".into()),
    };
    let mut crops = vec![NativeCrop {
        bytes,
        region,
        bounds,
        start: (staging.x, staging.y),
        expected: vec![ExpectedTile {
            position: (at.x, at.y),
            ids,
            counted_entry: None,
        }],
    }];
    if stage(name)? == "s2" {
        crops.push(NativeCrop {
            bytes: include_bytes!(
                "../../../../../../../content/world/placements/region-z04-x128-y127.b3"
            ),
            region: (4, 128, 127),
            bounds: (32957, 32673, 32965, 32680),
            start: (staging.x, staging.y),
            expected: vec![ExpectedTile {
                position: (32963, 32677),
                ids: vec![936, 5736],
                counted_entry: None,
            }],
        });
    }
    let mut teleports = Vec::new();
    if stage(name)? == "orchid" {
        crops.push(NativeCrop {
            bytes: include_bytes!(
                "../../../../../../../content/world/placements/region-z01-x128-y127.b3"
            ),
            region: (1, 128, 127),
            bounds: (32943, 32677, 32958, 32682),
            start: (32945, 32678),
            expected: vec![],
        });
        let portal = library_portal()?;
        let (x, y, z) = portal.destination;
        crops.push(NativeCrop {
            bytes: include_bytes!(
                "../../../../../../../content/world/placements/region-z09-x128-y127.b3"
            ),
            region: (z, x / 256, y / 256),
            bounds: (x, y, x + 1, y + 1),
            start: (x, y),
            expected: vec![],
        });
        teleports.push(portal);
    }
    let world = native_scene_with_appearances(native, crops, &teleports, &[])?;
    for defender in &cb.effects.encounter.as_ref().ok_or("encounter")?.monsters {
        assert!(
            world.enterable(crate::map::overlay::TilePos {
                x: defender.position.x,
                y: defender.position.y,
                floor: defender.position.floor,
            }),
            "{} defender tile must retain walkable native geometry",
            defender.creature
        );
    }
    Ok(world)
}

pub(super) async fn exercise(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    h: &Harness,
    name: &str,
) -> TestResult {
    let fence = owner
        .current_quest_fence(admitted.game_session_id)
        .await
        .map_err(|()| "quest fence")?
        .ok_or("quest fence")?;
    {
        let mut runtime = owner.runtime.lock().await;
        runtime
            .bind_attacker_lease(
                admitted.runtime_actor.ok_or("actor")?,
                admitted.game_session_id,
                crate::foundation::CharacterLease::new(
                    crate::foundation::CharacterId::decode(fence.character_id.as_bytes())
                        .map_err(debug)?,
                    fence.character_lease_generation,
                )
                .map_err(debug)?,
            )
            .map_err(debug)?;
    }
    owner
        .refresh_quest_session(admitted.game_session_id, true)
        .await;
    let native = owner
        .active_generation
        .and_then(|g| g.native_gameplay())
        .ok_or("native")?;
    owner
        .runtime
        .lock()
        .await
        .install_companion_policies(native.policies().clone())
        .map_err(debug)?;
    if name == FULL_JOURNEY {
        return full_journey(owner, admitted, h).await;
    }
    exercise_chamber(owner, admitted, h, name).await
}

async fn exercise_chamber(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    h: &Harness,
    name: &str,
) -> TestResult {
    let cb = callback(name)?;
    let encounter = cb.effects.encounter.as_ref().ok_or("encounter")?;
    let fence = owner
        .current_quest_fence(admitted.game_session_id)
        .await
        .map_err(|()| "quest fence")?
        .ok_or("quest fence")?;
    let selector = cb.selector.native.as_ref().ok_or("native selector")?;
    let key = oteryn_world_bundle::bundle::placement_key(
        selector.position.floor,
        selector.position.x,
        selector.position.y,
        selector.ordinal,
    )
    .ok_or("placement")?;
    let map = owner.bundle_map().ok_or("map")?;
    let mut placement = map.overlay.base().digest().to_vec();
    placement.extend_from_slice(&key.to_be_bytes());
    let payload = oteryn_protocol_oteryn::world_object::encode_use_intent(
        &oteryn_protocol_oteryn::world_object::WorldObjectTarget {
            placement,
            expected_revision: map.facts.object_revision(key),
        },
    )
    .map_err(debug)?;
    if name.contains("-reentry-") {
        use super::questpc8_authored_programmes_fixtures::{object_target, use_target};
        use super::questpc8_mystery_geometry_fixtures::arrive;
        let door_key = format!("oteryn:quest-callback/engenc/asura/{}/door", stage(name)?);
        let door = bindings()?
            .world_callbacks()
            .find(|callback| callback.key == door_key)
            .and_then(|callback| callback.selector.native.clone())
            .ok_or("chamber door")?;
        let position = crate::map::overlay::TilePos {
            x: door.position.x,
            y: door.position.y,
            floor: door.position.floor,
        };
        arrive(
            owner,
            admitted,
            crate::map::overlay::TilePos {
                x: position.x - 1,
                ..position
            },
        )
        .await?;
        let target = object_target(owner, position, door.ordinal)?;
        let command = admitted.continuity.next_command_id;
        assert_eq!(
            use_target(owner, admitted, command, &target).await?,
            oteryn_protocol_oteryn::world_object::UseDisposition::Committed,
            "saved clearance authorizes the earlier crossing",
        );
        let staging = encounter.players[0].from;
        arrive(
            owner,
            admitted,
            crate::map::overlay::TilePos {
                x: staging.x,
                y: staging.y,
                floor: staging.floor,
            },
        )
        .await?;
        // Crossing the door spends the ordinary world-action window. Re-entry
        // is a fresh USE even when fixture relocation takes no simulation time.
        owner.clock_origin = owner
            .clock_origin
            .checked_sub(crate::gameplay_transport::map_door::WORLD_ACTION_COOLDOWN)
            .ok_or("chamber re-entry clock")?;
    }
    let command = admitted.continuity.next_command_id;
    let reply =
        super::quest_world_callbacks_fixtures::wire(owner, admitted, command, 2, payload.clone()).await;
    if reply.is_err() {
        let receipts: i64 = sqlx::query_scalar(
            "SELECT count(*) FROM game_character_quest_receipts WHERE transition_key=$1",
        )
        .bind(&cb.key)
        .fetch_one(&h.pool)
        .await?;
        eprintln!(
            "M30_ASURA_DISPATCH_UNRESOLVED receipts={receipts} creatures={}",
            owner
                .runtime
                .lock()
                .await
                .visible_entities()
                .creatures
                .len()
        );
    }
    let reply = reply?;
    assert_eq!(
        oteryn_protocol_oteryn::world_object::decode_use_result(&reply).map_err(debug)?,
        oteryn_protocol_oteryn::world_object::UseDisposition::Committed,
        "{name}"
    );
    if name.ends_with("-fire-side-orchid") {
        let door_receipts: i64 = sqlx::query_scalar(
            "SELECT count(*) FROM game_character_quest_receipts WHERE transition_key=$1",
        )
        .bind("oteryn:quest-callback/engenc/asura/s3/door")
        .fetch_one(&h.pool)
        .await?;
        assert_eq!(door_receipts, 1);
        assert!(owner.runtime.lock().await.visible_entities().creatures.is_empty());
        return Ok(());
    }
    let roster = {
        let runtime = owner.runtime.lock().await;
        assert_eq!(
            runtime
                .read_actor_position(admitted.runtime_actor.ok_or("actor")?)
                .map_err(debug)?
                .position(),
            super::quest_world_callbacks_fixtures::local(encounter.players[0].to)
        );
        let creatures = runtime.visible_entities().creatures;
        assert_eq!(creatures.len(), encounter.monsters.len());
        for creature in &creatures {
            let snapshot = runtime.companion_snapshot(creature.actor).map_err(debug)?;
            assert_eq!(
                snapshot.state.policy.definition_key,
                encounter.monsters[0].creature
            );
        }
        creatures.iter().map(|c| c.actor).collect::<Vec<_>>()
    };
    let reply = super::quest_world_callbacks_fixtures::wire(owner, admitted, command, 2, payload).await?;
    assert_eq!(
        oteryn_protocol_oteryn::world_object::decode_use_result(&reply).map_err(debug)?,
        oteryn_protocol_oteryn::world_object::UseDisposition::Committed
    );
    assert_eq!(
        owner
            .runtime
            .lock()
            .await
            .visible_entities()
            .creatures
            .iter()
            .map(|c| c.actor)
            .collect::<Vec<_>>(),
        roster
    );
    let count: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM game_character_quest_receipts WHERE transition_key=$1",
    )
    .bind(&cb.key)
    .fetch_one(&h.pool)
    .await?;
    assert_eq!(count, 1);
    if stage(name)? == "orchid" {
        return exercise_orchid(owner, admitted, h, &roster, &cb).await;
    }
    let door_key = format!("oteryn:quest-callback/engenc/asura/{}/door", stage(name)?);
    let door = bindings()?
        .world_callbacks()
        .find(|callback| callback.key == door_key)
        .cloned()
        .ok_or("chamber door")?;
    let selector = door.selector.native.as_ref().ok_or("native door")?;
    let mut next_command = walk(
        owner,
        admitted,
        name,
        &[(selector.position.x - 1, selector.position.y)],
        command + 1,
    )
    .await?;
    if name.contains("-reentry-") {
        use oteryn_protocol_oteryn::world_spatial::{
            StepDirection, StepDisposition, decode_step_result, encode_step_intent,
        };
        let reply = super::quest_world_callbacks_fixtures::wire(
            owner, admitted, next_command, 1, encode_step_intent(StepDirection::East),
        )
        .await?;
        assert_eq!(
            decode_step_result(&reply).map_err(debug)?,
            StepDisposition::Blocked,
            "STEP must refuse a re-entered chamber while both defenders are alive",
        );
        return Ok(());
    }
    let key = oteryn_world_bundle::bundle::placement_key(
        selector.position.floor,
        selector.position.x,
        selector.position.y,
        selector.ordinal,
    )
    .ok_or("door placement")?;
    let map = owner.bundle_map().ok_or("map")?;
    let revision = map.facts.object_revision(key);
    let mut placement = map.overlay.base().digest().to_vec();
    placement.extend_from_slice(&key.to_be_bytes());
    let payload = oteryn_protocol_oteryn::world_object::encode_use_intent(
        &oteryn_protocol_oteryn::world_object::WorldObjectTarget {
            placement,
            expected_revision: revision,
        },
    )
    .map_err(debug)?;
    let reply =
        super::quest_world_callbacks_fixtures::wire(owner, admitted, next_command, 2, payload).await?;
    assert_eq!(
        oteryn_protocol_oteryn::world_object::decode_use_result(&reply).map_err(debug)?,
        oteryn_protocol_oteryn::world_object::UseDisposition::Rejected,
        "the admitted participant must defeat both defenders before opening the door"
    );
    assert_eq!(
        owner.bundle_map().ok_or("map")?.facts.object_revision(key),
        revision
    );
    let receipts: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM game_character_quest_receipts WHERE transition_key=$1",
    )
    .bind(&door_key)
    .fetch_one(&h.pool)
    .await?;
    assert_eq!(receipts, 0);
    assert_eq!(
        owner
            .runtime
            .lock()
            .await
            .visible_entities()
            .creatures
            .len(),
        2
    );
    eprintln!("M30_ASURA_DISPATCH_EARLY_DOOR_REFUSED {}", stage(name)?);
    next_command += 1;
    let actor = admitted.runtime_actor.ok_or("actor")?;
    let session = admitted.game_session_id;
    admitted.continuity.selected_capabilities =
        crate::gameplay_transport::capabilities::SelectedCapabilities::select(
            crate::gameplay_transport::capabilities::PRODUCTION_OFFERED_CAPABILITIES,
            &[6, 17],
        )
        .ok_or("combat capabilities")?;

    // High-level player fixture bounds test runtime; native defender health,
    // armor, resistances, and all death/quest owners remain unchanged.
    {
        let runtime = owner.runtime.lock().await;
        owner
            .states
            .spell_states
            .lock()
            .await
            .get_mut(&runtime, actor, session)
            .ok_or("combat player")?
            .facts
            .level = 10_000;
    }
    for (index, defender) in encounter.monsters.iter().enumerate() {
        next_command = walk(
            owner,
            admitted,
            name,
            &[
                (defender.position.x - 1, defender.position.y),
                (defender.position.x + 1, defender.position.y),
                (defender.position.x, defender.position.y - 1),
                (defender.position.x, defender.position.y + 1),
            ],
            next_command,
        )
        .await?;
        let target = {
            let runtime = owner.runtime.lock().await;
            let row = runtime
                .visible_entities()
                .creatures
                .into_iter()
                .find(|row| {
                    roster.contains(&row.actor)
                        && runtime.read_actor_position(row.actor).is_ok_and(|at| {
                            at.position() == super::quest_world_callbacks_fixtures::local(defender.position)
                        })
                })
                .ok_or("admitted defender")?;
            oteryn_protocol_oteryn::world_spatial_entities::EntityRef {
                identity: row.actor.placement_identity(),
                generation: row.generation,
            }
        };
        let payload = oteryn_protocol_oteryn::attack::encode_attack_target_intent(Some(&target))
            .map_err(debug)?;
        let reply =
            super::quest_world_callbacks_fixtures::wire(owner, admitted, next_command, 11, payload).await?;
        assert_eq!(
            reply,
            oteryn_protocol_oteryn::attack::encode_attack_intent_result(
                oteryn_protocol_oteryn::attack::AttackIntentDisposition::Ok
            )
        );
        next_command += 1;
        let count_track = format!("oteryn:quest-progress/engenc/asura/{}/count", stage(name)?);
        let mut credited = false;
        for _ in 0..128 {
            owner.refresh_attack_weapon(actor, session).await;
            owner.drain_auto_attacks().await;
            owner.drain_kill_rewards(session).await;
            let count: i64 = sqlx::query_scalar(
                "SELECT coalesce((SELECT value FROM game_character_quest_tracks WHERE character_id=encode($1,'hex')::uuid AND track_key=$2),0)"
            ).bind(fence.character_id.as_bytes().as_slice()).bind(&count_track).fetch_one(&h.pool).await?;
            if count == i64::try_from(index + 1)? {
                credited = true;
                break;
            }
            owner.clock_origin -= std::time::Duration::from_secs(3);
        }
        assert!(
            credited,
            "ordinary combat must credit admitted defender {index}"
        );
        next_command = walk(
            owner,
            admitted,
            name,
            &[(selector.position.x - 1, selector.position.y)],
            next_command,
        )
        .await?;
        let map = owner.bundle_map().ok_or("map")?;
        let mut placement = map.overlay.base().digest().to_vec();
        placement.extend_from_slice(&key.to_be_bytes());
        let payload = oteryn_protocol_oteryn::world_object::encode_use_intent(
            &oteryn_protocol_oteryn::world_object::WorldObjectTarget {
                placement,
                expected_revision: map.facts.object_revision(key),
            },
        )
        .map_err(debug)?;
        let reply =
            super::quest_world_callbacks_fixtures::wire(owner, admitted, next_command, 2, payload).await?;
        next_command += 1;
        assert_eq!(
            oteryn_protocol_oteryn::world_object::decode_use_result(&reply).map_err(debug)?,
            if index == 0 {
                oteryn_protocol_oteryn::world_object::UseDisposition::Rejected
            } else {
                oteryn_protocol_oteryn::world_object::UseDisposition::Committed
            }
        );
    }
    let receipts: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM game_character_quest_receipts WHERE transition_key=$1",
    )
    .bind(&door_key)
    .fetch_one(&h.pool)
    .await?;
    assert_eq!(receipts, 1);
    assert_ne!(
        owner.bundle_map().ok_or("map")?.facts.object_revision(key),
        revision
    );
    eprintln!("M30_ASURA_DISPATCH_COMBAT_DOOR_EXECUTED {}", stage(name)?);

    eprintln!("M30_ASURA_DISPATCH_ADMISSION_EXECUTED {}", stage(name)?);
    Ok(())
}

async fn exercise_orchid(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    h: &Harness,
    roster: &[crate::foundation::ExactActorRef],
    callback: &Callback,
) -> TestResult {
    use super::m39_bone_journey_fixtures::{carried, stage};
    use super::questpc8_authored_programmes_fixtures::{object_target, use_target};
    use super::questpc8_mystery_geometry_fixtures::arrive;
    use crate::map::overlay::TilePos;
    use oteryn_protocol_oteryn::world_object::UseDisposition;

    let sapphire = TilePos {
        x: 32944,
        y: 32678,
        floor: -1,
    };
    let ruby = TilePos {
        x: 32957,
        y: 32681,
        floor: -1,
    };
    let west = TilePos {
        x: 32945,
        ..sapphire
    };
    let east = TilePos { x: 32956, ..ruby };
    let target = object_target(owner, sapphire, 1)?;
    arrive(owner, admitted, west).await?;
    let command = admitted.continuity.next_command_id;
    assert_eq!(
        use_target(owner, admitted, command, &target).await?,
        UseDisposition::Committed
    );
    assert_eq!(carried(h, 3029).await?, 3);

    // The owner cycle, which this case does not run, plays the Orchid's death script. The credit
    // of that script is therefore seeded; the level is what the library door still refuses.
    super::rottin_rewards_fixtures::seed_tracks(
        h, owner, admitted, &[
            ("oteryn:quest-progress/quest/u10_80/the_lost_brother_quest", 3),
            (ORCHID_CREDIT, 1),
        ],
    ).await?;
    assert_eq!(super::lost_brother_fixtures::palace_raider_grants(h).await?, 0);

    // Reconstruct the seller's immutable legacy receipt after a transfer.
    // The real Orchid kill below must settle on the character's current account.
    let mut history = h.pool.begin().await?;
    sqlx::query("SET LOCAL session_replication_role=replica").execute(&mut *history).await?;
    let seller: sqlx::types::Uuid = sqlx::query_scalar(
        "WITH made AS (
             INSERT INTO game_account_achievement_grant_requests
               (source_kind,source_event_id,achievement_key,achievement_revision,account_id,character_id,earned_at)
             SELECT 'oteryn:lost-palace-raider',uuid_send(character_id),'oteryn:achievement/lost_palace_raider',
                    '1',uuidv7(),character_id,1 FROM game_character_roots WHERE character_id=encode($1,'hex')::uuid
             RETURNING account_id,achievement_key,source_kind,source_event_id)
         INSERT INTO game_account_achievements(account_id,achievement_key,source_kind,source_event_id)
         SELECT * FROM made RETURNING account_id",
    ).bind(admitted.item_fence.ok_or("item fence")?.character_id.as_bytes().as_slice())
    .fetch_one(&mut *history).await?;
    history.commit().await?;

    let character = admitted.item_fence.ok_or("item fence")?.character_id;
    let quest_completed = || {
        sqlx::query_scalar::<_, bool>(
            "SELECT completed_character_revision IS NOT NULL FROM game_character_quest_states
             WHERE character_id=encode($1,'hex')::uuid AND quest_key=$2",
        )
        .bind(character.as_bytes().as_slice())
        .bind(&callback.quest)
        .fetch_one(&h.pool)
    };
    assert!(!quest_completed().await?);

    let encounter = callback
        .effects
        .encounter
        .as_ref()
        .ok_or("Orchid encounter")?;
    let landing = encounter.players[0].to;
    arrive(
        owner,
        admitted,
        TilePos {
            x: landing.x,
            y: landing.y,
            floor: landing.floor,
        },
    )
    .await?;
    super::grizzly_npc_fixtures::questpc8_campaign::lethal(
        owner,
        admitted,
        *roster.first().ok_or("Orchid actor")?,
        &encounter.monsters[0].creature,
        command + 1,
        1,
    )
    .await?;
    assert_eq!(
        stage(h, "oteryn:quest-progress/engenc/asura/orchid/count").await?,
        Some(1)
    );
    let feathers: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM game_item_corpse_container_entries entry
         JOIN game_item_instances feather USING(item_instance_id)
         JOIN game_item_instances corpse ON corpse.item_instance_id=entry.parent_item_instance_id
         JOIN game_item_mint_receipts body ON body.item_instance_id=corpse.item_instance_id
         WHERE feather.definition_production_key='oteryn:item.tibia.i38634' AND feather.lifecycle=1
           AND corpse.definition_production_key='oteryn:item.tibia.i21987'
           AND body.loot_purpose_key='CORPSE_MATERIALIZATION'",
    )
    .fetch_one(&h.pool)
    .await?;
    assert_eq!(feathers, 1, "the Orchid deposits the Flamingo Feather in its corpse");
    assert!(
        !quest_completed().await?,
        "defeat alone leaves the quest open"
    );

    assert_eq!(super::lost_brother_fixtures::palace_raider_grants(h).await?, 2);
    let owners: (i64, i64) = sqlx::query_as(
        "SELECT count(*) FILTER (WHERE account_id=$1), count(*) FILTER (WHERE account_id<>$1)
         FROM game_account_achievements WHERE achievement_key='oteryn:achievement/lost_palace_raider'",
    ).bind(seller).fetch_one(&h.pool).await?;
    assert_eq!(owners, (1, 1));

    let library_door = TilePos {
        x: 32962,
        y: 32674,
        floor: -2,
    };
    arrive(
        owner,
        admitted,
        TilePos {
            y: 32675,
            ..library_door
        },
    )
    .await?;
    let target = object_target(owner, library_door, 1)?;
    let command = admitted.continuity.next_command_id;
    assert_eq!(
        use_target(owner, admitted, command, &target).await?,
        UseDisposition::Rejected
    );
    super::questpc8_secret_library_fixtures::raise_level(owner, admitted, 250, 202).await?;
    // The door's script reads the live level, which the award above wrote only to PostgreSQL.
    super::quest_journey_runner_fixtures::durable_cast_state(owner, admitted).await?;
    let command = admitted.continuity.next_command_id;
    assert_eq!(
        use_target(owner, admitted, command, &target).await?,
        UseDisposition::Committed
    );
    let (x, y, floor) = library_portal()?.destination;
    let library_landing = Position { x, y, floor: -i8::try_from(floor)? };
    assert_eq!(
        owner
            .runtime
            .lock()
            .await
            .read_actor_position(admitted.runtime_actor.ok_or("actor")?)
            .map_err(debug)?
            .position(),
        super::quest_world_callbacks_fixtures::local(library_landing),
        "authorized USE crosses the library door and enters its portal",
    );
    use oteryn_protocol_oteryn::world_spatial::{
        StepDirection, StepDisposition, decode_step_result, encode_step_intent,
    };
    arrive(
        owner,
        admitted,
        TilePos {
            y: library_door.y + 1,
            ..library_door
        },
    )
    .await?;
    let command = admitted.continuity.next_command_id;
    let reply = super::quest_world_callbacks_fixtures::wire(
        owner,
        admitted,
        command,
        1,
        encode_step_intent(StepDirection::North),
    )
    .await?;
    assert_eq!(
        decode_step_result(&reply).map_err(debug)?,
        StepDisposition::Blocked
    );

    for (position, approach, item) in [(sapphire, west, 3029), (ruby, east, 3030)] {
        arrive(owner, admitted, approach).await?;
        let target = object_target(owner, position, 1)?;
        if item == 3030 {
            assert!(!quest_completed().await?, "the quest stays open before Ruby USE");
        }
        let command = admitted.continuity.next_command_id;
        assert_eq!(
            use_target(owner, admitted, command, &target).await?,
            if item == 3029 { UseDisposition::Rejected } else { UseDisposition::Committed }
        );
        assert_eq!(carried(h, item).await?, 3);
        let command = admitted.continuity.next_command_id;
        assert_eq!(
            use_target(owner, admitted, command, &target).await?,
            UseDisposition::Rejected
        );
        assert_eq!(carried(h, item).await?, 3);
    }
    assert!(quest_completed().await?);
    let receipts: (i64, i64, i64) = sqlx::query_as(
        "SELECT count(*) FILTER (WHERE transition_key=$2 AND cause_kind='creature_death'),
                count(*) FILTER (WHERE transition_key=$3 AND cause_kind='use'),
                count(*)
         FROM game_character_quest_receipts
         WHERE character_id=encode($1,'hex')::uuid AND transition_key IN ($2,$3)",
    )
    .bind(character.as_bytes().as_slice())
    .bind("oteryn:quest-transition/native-kills/engenc-asura-orchid")
    .bind("oteryn:quest-callback/engenc/asura/orchid/ruby")
    .fetch_one(&h.pool)
    .await?;
    assert_eq!(receipts, (1, 1, 2));
    eprintln!("M30_ASURA_DEFEAT_AND_FINAL_SETTLEMENT_EXECUTED");
    Ok(())
}

async fn walk(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    name: &str,
    goals: &[(u16, u16)],
    mut next_command: u64,
) -> TestResult<u64> {
    let native = owner
        .active_generation
        .and_then(|g| g.native_gameplay())
        .ok_or("native")?;
    let cb = callback(name)?;
    let encounter = cb.effects.encounter.as_ref().ok_or("encounter")?;
    // Walk through the retained native floor, avoiding the two live defenders.
    use oteryn_protocol_oteryn::world_spatial::StepDirection;
    use std::collections::{BTreeSet, VecDeque};
    let scene = world(native, name)?;
    let at = owner
        .runtime
        .lock()
        .await
        .read_actor_position(admitted.runtime_actor.ok_or("actor")?)
        .map_err(debug)?
        .position();
    let origin = Position {
        x: u16::try_from(at.x)?,
        y: u16::try_from(at.y)?,
        floor: i8::try_from(-at.floor)?,
    };
    let mut queue = VecDeque::from([((origin.x, origin.y), Vec::new())]);
    let mut seen = BTreeSet::new();
    let (route, goal) = loop {
        let (at, path) = queue.pop_front().ok_or("native route to chamber door")?;
        if goals.contains(&at) {
            break (path, at);
        }
        if !seen.insert(at) {
            continue;
        }
        for (dx, dy, direction) in [
            (1, 0, StepDirection::East),
            (-1, 0, StepDirection::West),
            (0, 1, StepDirection::South),
            (0, -1, StepDirection::North),
        ] {
            let Some(x) = at.0.checked_add_signed(dx) else {
                continue;
            };
            let Some(y) = at.1.checked_add_signed(dy) else {
                continue;
            };
            let next = (x, y);
            if next.0.abs_diff(origin.x) > 12
                || next.1.abs_diff(origin.y) > 12
                || encounter
                    .monsters
                    .iter()
                    .any(|m| (m.position.x, m.position.y) == next)
                || !scene.enterable(crate::map::overlay::TilePos {
                    x: next.0,
                    y: next.1,
                    floor: origin.floor,
                })
            {
                continue;
            }
            let mut path = path.clone();
            path.push(direction);
            queue.push_back((next, path));
        }
    };

    for direction in route {
        super::quest_world_callbacks_fixtures::wire(
            owner,
            admitted,
            next_command,
            1,
            oteryn_protocol_oteryn::world_spatial::encode_step_intent(direction),
        )
        .await?;
        next_command += 1;
    }
    assert_eq!(
        owner
            .runtime
            .lock()
            .await
            .read_actor_position(admitted.runtime_actor.ok_or("actor")?)
            .map_err(debug)?
            .position(),
        super::quest_world_callbacks_fixtures::local(Position {
            x: goal.0,
            y: goal.1,
            floor: origin.floor,
        })
    );
    Ok(next_command)
}

pub(super) const FULL_JOURNEY: &str = "engenc-asura-native-full";
const PALACE_START: Position = Position {
    x: 32952,
    y: 32685,
    floor: -7,
};

async fn full_journey(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    h: &Harness,
) -> TestResult {
    use super::m39_bone_journey_fixtures::{carried, stage as stored_stage};
    use super::quest_world_callbacks_fixtures::native_journal_description;
    use super::questpc8_authored_programmes_fixtures::{object_target, use_target};
    use super::questpc8_mystery_geometry_fixtures::arrive;
    use crate::gameplay_transport::connection::FreshAdmissionAuthority;
    use crate::map::overlay::TilePos;
    use oteryn_protocol_oteryn::world_object::UseDisposition;

    let at = |pos: Position| TilePos {
        x: pos.x,
        y: pos.y,
        floor: pos.floor,
    };
    let session = admitted.game_session_id;
    super::l6_paradox_native_fixtures::step(owner, admitted, 1, 0).await?;
    assert_eq!(
        stored_stage(h, "oteryn:quest-progress/authored/asura_palace_quest/s1").await?,
        Some(1),
    );

    for name in [
        "engenc-asura-native-s2",
        "engenc-asura-native-s3",
        "engenc-asura-native-s4",
    ] {
        arrive(owner, admitted, at(start(name)?)).await?;
        owner.clock_origin = owner
            .clock_origin
            .checked_sub(std::time::Duration::from_secs(2))
            .ok_or("Asura world action clock")?;
        exercise_chamber(owner, admitted, h, name).await?;
    }

    for (room, count) in [("hydra", 3), ("orchid", 1)] {
        let name = format!("engenc-asura-native-{room}");
        let entry = callback(&name)?;
        let encounter = entry.effects.encounter.as_ref().ok_or("Asura encounter")?;
        let site = entry.selector.native.as_ref().ok_or("Asura entry")?;
        let player = &encounter.players[0];
        if room == "hydra" {
            arrive(
                owner,
                admitted,
                TilePos {
                    x: player.from.x - 1,
                    ..at(player.from)
                },
            )
            .await?;
            super::l6_paradox_native_fixtures::step(owner, admitted, 1, 0).await?;
        } else {
            arrive(owner, admitted, at(player.from)).await?;
            owner.clock_origin = owner
                .clock_origin
                .checked_sub(std::time::Duration::from_secs(2))
                .ok_or("Asura door clock")?;
            let target = object_target(owner, at(site.position), site.ordinal)?;
            let command = admitted.continuity.next_command_id;
            assert_eq!(
                use_target(owner, admitted, command, &target).await?,
                UseDisposition::Committed
            );
        }
        let roster = {
            let runtime = owner.runtime.lock().await;
            assert_eq!(
                runtime
                    .read_actor_position(admitted.runtime_actor.ok_or("Asura actor")?)
                    .map_err(debug)?
                    .position(),
                super::quest_world_callbacks_fixtures::local(player.to),
            );
            runtime.visible_entities().creatures
        };
        assert_eq!(roster.len(), count);
        for (index, (defender, actor)) in encounter.monsters.iter().zip(roster).enumerate() {
            let command = admitted.continuity.next_command_id;
            super::grizzly_npc_fixtures::questpc8_campaign::lethal(
                owner,
                admitted,
                actor.actor,
                &defender.creature,
                command,
                u16::try_from(index + 1)?,
            )
            .await?;
        }
        assert_eq!(
            stored_stage(
                h,
                &format!("oteryn:quest-progress/engenc/asura/{room}/count")
            )
            .await?,
            Some(i64::try_from(count)?),
        );
    }

    let character = admitted.item_fence.ok_or("Asura authority")?.character_id;
    let completed = || {
        sqlx::query_scalar::<_, bool>(
            "SELECT completed_character_revision IS NOT NULL FROM game_character_quest_states
             WHERE character_id=encode($1,'hex')::uuid
             AND quest_key='oteryn:quest.authored.asura_palace_quest'",
        )
        .bind(character.as_bytes().as_slice())
        .fetch_one(&h.pool)
    };
    assert!(!completed().await?);

    for (cell, approach, item) in [
        (
            TilePos {
                x: 32944,
                y: 32678,
                floor: -1,
            },
            TilePos {
                x: 32945,
                y: 32678,
                floor: -1,
            },
            3029,
        ),
        (
            TilePos {
                x: 32957,
                y: 32681,
                floor: -1,
            },
            TilePos {
                x: 32956,
                y: 32681,
                floor: -1,
            },
            3030,
        ),
    ] {
        arrive(owner, admitted, approach).await?;
        owner.clock_origin = owner
            .clock_origin
            .checked_sub(std::time::Duration::from_secs(2))
            .ok_or("Asura treasure clock")?;
        let target = object_target(owner, cell, 1)?;
        let command = admitted.continuity.next_command_id;
        assert_eq!(
            use_target(owner, admitted, command, &target).await?,
            UseDisposition::Committed
        );
        assert_eq!(completed().await?, item == 3030);
        assert_eq!(carried(h, item).await?, 3);
        owner.clock_origin = owner
            .clock_origin
            .checked_sub(std::time::Duration::from_secs(2))
            .ok_or("Asura treasure replay clock")?;
        let replay = object_target(owner, cell, 1)?;
        let command = admitted.continuity.next_command_id;
        assert_eq!(
            use_target(owner, admitted, command, &replay).await?,
            UseDisposition::Rejected
        );
        assert_eq!(carried(h, item).await?, 3);
    }
    owner.refresh_quest_session(session, false).await;
    let mut capabilities = admitted
        .continuity
        .selected_capabilities
        .as_slice()
        .to_vec();
    capabilities.push(oteryn_protocol_oteryn::quest_log::CAPABILITY_QUEST_LOG_V1);
    capabilities.sort_unstable();
    capabilities.dedup();
    admitted.continuity.selected_capabilities =
        crate::gameplay_transport::capabilities::SelectedCapabilities::select(
            owner.offered_capabilities(),
            &capabilities,
        )
        .ok_or("Asura Quest Log capability")?;
    let journal = native_journal_description(
        owner,
        *admitted,
        "Asura Palace Quest",
        "Palace treasure",
        true,
    )
    .await?;
    assert!(journal.contains("1/1"), "{journal}");
    Ok(())
}
