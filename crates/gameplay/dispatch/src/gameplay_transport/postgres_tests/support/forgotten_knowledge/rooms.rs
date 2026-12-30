//! Boss levers and the native side-room teleports on the expedition map.
use super::super::questpc7_forgotten_story_fixtures as service;
use super::*;
use oteryn_protocol_oteryn::imbuement::ImbuementResult;
const fn pos(x: u16, y: u16, floor: i8) -> Position {
    Position { x, y, floor }
}
// Crystal 201189f8 World, green vortices between the main arena and its four annexes.
pub(super) const LINKS: [(Position, Position); 8] = [
    (pos(31978, 32852, -14), pos(31975, 32858, -15)),
    (pos(31977, 32861, -15), pos(31981, 32850, -14)),
    (pos(31978, 32842, -14), pos(31975, 32842, -15)),
    (pos(31977, 32845, -15), pos(31981, 32843, -14)),
    (pos(31994, 32842, -14), pos(31992, 32842, -15)),
    (pos(31993, 32845, -15), pos(31991, 32844, -14)),
    (pos(31994, 32852, -14), pos(31991, 32858, -15)),
    (pos(31993, 32861, -15), pos(31991, 32850, -14)),
];

const POWERS: [Position; 4] = [
    pos(31975, 32856, -15),
    pos(31975, 32839, -15),
    pos(31995, 32839, -15),
    pos(31995, 32856, -15),
];

pub(super) fn objects(objects: &mut Vec<(Position, u16)>) -> TestResult {
    let mut tiles = std::collections::BTreeMap::new();
    for name in [
        "lady-tenebris",
        "frozen-horror",
        "thorn-knight",
        "zyrtarch",
        "time-guardian",
        "last-lore-keeper",
    ] {
        let lever = world::callback(&format!("boss-fight-{name}"))?;
        let at = lever.selector.position.ok_or("lever")?;
        let e = lever.effects.encounter.as_ref().ok_or("encounter")?;
        let Some(EncounterPhase::BossRoom(room)) = &e.phase else {
            return Err("boss fight".into());
        };
        for [lo, hi] in
            std::iter::once([e.room_min, e.room_max]).chain(room.annexes.iter().copied())
        {
            for x in lo.x..=hi.x {
                for y in lo.y..=hi.y {
                    tiles.insert((x, y, lo.floor), 100);
                }
            }
        }
        for station in &e.players {
            let p = station.from;
            tiles.insert((p.x, p.y, p.floor), 100);
        }
        tiles.insert((at.x, at.y, at.floor), 8912);
    }
    for (p, _) in LINKS {
        tiles.insert((p.x, p.y, p.floor), 23482);
    }
    for (p, id) in SHRINES {
        tiles.insert((p.x, p.y, p.floor), id);
        tiles.insert((p.x, p.y + 1, p.floor), 100);
    }
    let portal = world::callback("forgotten-knowledge/portal-last-entry")?;
    let p = portal.selector.position.ok_or("last portal")?;
    tiles.insert((p.x, p.y, p.floor), 10840);
    tiles.insert((p.x, p.y + 1, p.floor), 100);
    let p = portal.teleport.ok_or("last destination")?;
    tiles.insert((p.x, p.y, p.floor), 100);
    objects.extend(tiles.into_iter().map(|((x, y, z), id)| (pos(x, y, z), id)));
    Ok(())
}

async fn enter(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    a: &mut AdmittedSession,
    name: &str,
) -> TestResult {
    let lever = world::callback(name)?;
    let encounter = lever.effects.encounter.as_ref().ok_or("encounter")?;
    let station = encounter.players.first().ok_or("station")?;
    position_fixture(owner, a, station.from).await?;
    owner.refresh_quest_session(a.game_session_id, false).await;
    assert!(
        owner
            .refresh_source_party_presence(a.runtime_actor.ok_or("player")?, a.game_session_id)
            .await
    );
    let p = lever.selector.position.ok_or("lever")?;
    assert_eq!(
        use_at(owner, a, p, 8912).await?,
        UseDisposition::Committed,
        "{name}"
    );
    at(owner, a, station.to).await
}

async fn cross(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    a: &mut AdmittedSession,
    index: usize,
    allowed: bool,
) -> TestResult {
    use oteryn_protocol_oteryn::world_spatial::{
        COMMAND_TYPE_WORLD_ACTOR_STEP_INTENT, StepDisposition, decode_step_result,
        encode_step_intent,
    };
    let (from, to) = LINKS[index];
    let start = Position {
        y: from.y + 1,
        ..from
    };
    position_fixture(owner, a, start).await?;
    tokio::time::sleep(std::time::Duration::from_millis(210)).await;
    let n = a.continuity.next_command_id;
    let reply = world::wire(
        owner,
        a,
        n,
        COMMAND_TYPE_WORLD_ACTOR_STEP_INTENT,
        encode_step_intent(StepDirection::North),
    )
    .await?;
    assert_eq!(
        decode_step_result(&reply).map_err(debug)? == StepDisposition::Moved,
        allowed,
        "vortex {index}"
    );
    at(owner, a, if allowed { to } else { start }).await
}

pub(super) async fn powers(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    a: &mut AdmittedSession,
) -> TestResult {
    enter(owner, a, "boss-fight-last-lore-keeper").await?;
    for p in POWERS {
        assert!(
            guardian(owner, p).await?.is_some(),
            "missing power at {p:?}"
        );
    }
    cross(owner, a, 0, true).await?;
    cross(owner, a, 1, true).await?;
    cross(owner, a, 0, true).await?;
    let target = guardian(owner, POWERS[0]).await?.ok_or("power")?;
    source_damage(
        owner,
        a,
        target,
        "oteryn:creature.bound_astral_power",
        6001,
        true,
    )
    .await?;
    {
        let mut runtime = owner.runtime.lock().await;
        let states = owner.states.spell_states.lock().await;
        encounter_phases::tick(&mut runtime, &states, owner.owner_now().get());
    }
    cross(owner, a, 1, true).await?;
    cross(owner, a, 2, false).await?;
    cross(owner, a, 4, false).await?;
    // The other chambers still have their Powers. Resolve the team's remaining hits.
    for sequence in 6002..=6004 {
        kill(owner, a, "bound_astral_power", sequence).await?;
    }
    hurt(owner, a, "the_astral_source", 6040, 1).await?;
    // Let the first vulnerable interval end with the glyph wounded. Use the
    // ordinary owner clock so subsequent hits keep their causal timestamps.
    let clock = super::super::srx3_native_source_cast_fixtures::NativeOwnerClock::new(owner);
    let start = owner.owner_now().get();
    clock.set(start + 2_000_000);
    tick(owner, 0).await;
    hurt(owner, a, "an_astral_glyph", 6050, 0).await?;
    for second in 3..=119 {
        clock.set(start + second * 1_000_000);
        tick(owner, 0).await;
    }
    assert!(find(owner, "bound_astral_power").await?.is_none());
    actor(owner, "a_shielded_astral_glyph").await?;
    for second in 120..=153 {
        clock.set(start + second * 1_000_000);
        tick(owner, 0).await;
    }
    for p in POWERS {
        assert!(guardian(owner, p).await?.is_some(), "second wave at {p:?}");
    }
    for sequence in 6060..=6063 {
        kill(owner, a, "bound_astral_power", sequence).await?;
    }
    clock.set(start + 155_000_000);
    tick(owner, 0).await;
    kill(owner, a, "an_astral_glyph", 6101).await?;
    kill(owner, a, "the_last_lore_keeper", 6102).await?;
    Ok(())
}

const SHRINES: [(Position, u16); 5] = [
    (pos(32912, 31590, -14), 25102),
    (pos(32615, 32880, -14), 25101),
    (pos(33358, 31173, -10), 25102),
    (pos(32885, 32725, -14), 25201),
    (pos(31977, 32846, -14), 25101),
];
const PREFIX: &str = "oteryn:quest-progress/quest/u11_02/forgotten_knowledge/";

async fn shrine(
    o: &ComposedFreshAdmission<'_, '_, '_>,
    a: &mut AdmittedSession,
    i: usize,
    boss: &str,
) -> TestResult {
    let (p, item) = SHRINES[i];
    assert_eq!(
        value(o, a, &format!("{PREFIX}{boss}_killed")).await?,
        1,
        "{boss}"
    );
    let track = format!("{PREFIX}{boss}_learned");
    assert_ne!(value(o, a, &track).await?, 1);
    position_fixture(o, a, Position { y: p.y + 1, ..p }).await?;
    o.refresh_quest_session(a.game_session_id, false).await;
    assert_eq!(
        use_at(o, a, p, item).await?,
        UseDisposition::Committed,
        "{boss}"
    );
    assert_eq!(value(o, a, &track).await?, 1);
    assert_ne!(use_at(o, a, p, item).await?, UseDisposition::Committed);
    assert_eq!(value(o, a, &track).await?, 1);
    Ok(())
}

async fn tick(o: &ComposedFreshAdmission<'_, '_, '_>, ms: u64) {
    let mut r = o.runtime.lock().await;
    let s = o.states.spell_states.lock().await;
    encounter_phases::tick(&mut r, &s, o.owner_now().get() + ms * 1000);
}
async fn find(
    o: &ComposedFreshAdmission<'_, '_, '_>,
    name: &str,
) -> TestResult<Option<ExactActorRef>> {
    let r = o.runtime.lock().await;
    let key = format!("oteryn:creature.{name}");
    Ok(r.positioned_melee_census()
        .map_err(debug)?
        .into_iter()
        .find_map(|(actor, _, session)| {
            (session.is_none()
                && r.companion_snapshot(actor)
                    .is_ok_and(|s| s.health > 0 && s.state.policy.definition_key == key))
            .then_some(actor)
        }))
}

async fn actor(o: &ComposedFreshAdmission<'_, '_, '_>, name: &str) -> TestResult<ExactActorRef> {
    find(o, name)
        .await?
        .ok_or_else(|| format!("missing live {name}").into())
}

async fn kill(
    o: &ComposedFreshAdmission<'_, '_, '_>,
    a: &AdmittedSession,
    name: &str,
    sequence: u64,
) -> TestResult {
    let target = actor(o, name).await?;
    o.refresh_quest_session(a.game_session_id, false).await;
    assert!(
        o.refresh_source_party_presence(a.runtime_actor.ok_or("player")?, a.game_session_id)
            .await
    );
    source_damage(
        o,
        a,
        target,
        &format!("oteryn:creature.{name}"),
        sequence,
        true,
    )
    .await?;
    tick(o, 0).await;
    Ok(())
}

async fn hurt(
    o: &ComposedFreshAdmission<'_, '_, '_>,
    a: &AdmittedSession,
    name: &str,
    seq: u64,
    remaining: i64,
) -> TestResult {
    let target = actor(o, name).await?;
    let mut r = o.runtime.lock().await;
    let health = r.companion_snapshot(target).map_err(debug)?.health;
    let damage = if remaining == 0 {
        1
    } else {
        health - remaining
    };
    assert!(damage > 0 && damage < health);
    r.borrow_exact_actor_commit_at_us(o.owner_now().get())
        .commit_swing_damage_for_bound_attacker(
            target,
            a.runtime_actor.ok_or("player")?,
            CommandRef::new(a.game_session_id, CommandId::new(seq).map_err(debug)?),
            1,
            OwnerDamageCommand {
                target: format!("oteryn:creature.{name}").as_bytes(),
                occurrence: a.game_session_id.as_bytes(),
                binding: b"forgotten-native-encounter",
                damage,
            },
        )
        .map_err(debug)?;
    drop(r);
    tick(o, 0).await;
    Ok(())
}

async fn ice(o: &ComposedFreshAdmission<'_, '_, '_>, a: &mut AdmittedSession) -> TestResult {
    enter(o, a, "boss-fight-frozen-horror").await?;
    let egg = actor(o, "dragon_egg").await?;
    let snapshot = o
        .runtime
        .lock()
        .await
        .companion_snapshot(egg)
        .map_err(debug)?;
    if snapshot.health == snapshot.maximum_health {
        hurt(o, a, "dragon_egg", 5300, 0).await?;
    }
    let maximum = u64::try_from(snapshot.maximum_health)?;
    let digest = o
        .active_generation
        .ok_or("generation")?
        .identity()
        .server_artifact_digest();
    o.runtime
        .lock()
        .await
        .commit_source_creature_heal_batch(
            digest,
            &[(egg, "oteryn:creature.dragon_egg".into(), maximum, maximum)],
        )
        .map_err(debug)?;
    tick(o, 0).await;
    kill(o, a, "melting_frozen_horror", 5301).await?;
    assert_eq!(value(o, a, &format!("{PREFIX}horror_killed")).await?, 1);
    Ok(())
}

async fn dragon(o: &ComposedFreshAdmission<'_, '_, '_>, a: &mut AdmittedSession) -> TestResult {
    enter(o, a, "boss-fight-zyrtarch").await?;
    let mut seq = 5500;
    for appearance in 23726..=23728 {
        for _ in 0..100 {
            if find(o, "corrupted_soul").await?.is_some() {
                break;
            }
            seq += 1;
            hurt(o, a, "soulcatcher", seq, 0).await?;
        }
        seq += 1;
        kill(o, a, "corrupted_soul", seq).await?;
        o.quests().run_creature_scripts().await;
        assert!(
            oteryn_gameplay_dispatch_quests::gameplay_transport::quest_callbacks::scripts::shows(
                o.bundle_map().ok_or("map")?,
                pos(33358, 31187, -10),
                appearance
            ),
            "vortex {appearance}"
        );
    }
    // The red vortex carries the player first, leaving the king's tile free.
    position_fixture(o, a, pos(33358, 31188, -10)).await?;
    step(o, a, StepDirection::North).await?;
    tick(o, 1100).await;
    at(o, a, pos(33357, 31183, -11)).await?;
    let king = actor(o, "dragonking_zyrtarch").await?;
    {
        let mut r = o.runtime.lock().await;
        let mut movement = r.borrow_movement_position();
        let before = movement.read(king).map_err(debug)?;
        movement
            .commit_creature_relocation(king, before, world::local(pos(33358, 31187, -10)))
            .map_err(debug)?;
    }
    tick(o, 0).await;
    let soul = actor(o, "soul_of_dragonking_zyrtarch").await?;
    assert_eq!(
        o.runtime
            .lock()
            .await
            .companion_snapshot(soul)
            .map_err(debug)?
            .position
            .floor,
        11
    );
    kill(o, a, "soul_of_dragonking_zyrtarch", 5810).await?;
    shrine(o, a, 2, "dragonking").await
}

pub(super) async fn expedition(
    o: &ComposedFreshAdmission<'_, '_, '_>,
    a: &mut AdmittedSession,
    h: &Harness,
) -> TestResult {
    enter(o, a, "boss-fight-lady-tenebris").await?;
    kill(o, a, "lady_tenebris", 5200).await?;
    shrine(o, a, 0, "lady_tenebris").await?;
    ice(o, a).await?;
    enter(o, a, "boss-fight-thorn-knight").await?;
    for (i, name) in [
        "mounted_thorn_knight",
        "the_shielded_thorn_knight",
        "the_enraged_thorn_knight",
    ]
    .into_iter()
    .enumerate()
    {
        kill(o, a, name, 5400 + u64::try_from(i)?).await?;
    }
    shrine(o, a, 1, "thorn_knight").await?;
    dragon(o, a).await?;
    enter(o, a, "boss-fight-time-guardian").await?;
    kill(o, a, "the_time_guardian", 5900).await?;
    shrine(o, a, 3, "time_guardian").await?;
    let portal = world::callback("forgotten-knowledge/portal-last-entry")?;
    let p = portal.selector.position.ok_or("final portal")?;
    position_fixture(o, a, Position { y: p.y + 1, ..p }).await?;
    step(o, a, StepDirection::North).await?;
    at(o, a, portal.teleport.ok_or("destination")?).await?;
    assert_eq!(value(o, a, &format!("{PREFIX}access_last")).await?, 1);
    powers(o, a).await?;
    final_reward(o, a, h).await
}

// An earned kill on its own cannot pay for a Powerful recipe. The same
// character uses the final shrine, then pays exactly once through IMBUE.
async fn final_reward(
    o: &ComposedFreshAdmission<'_, '_, '_>,
    a: &mut AdmittedSession,
    h: &Harness,
) -> TestResult {
    let service_tile = pos(32328, 32093, -7);
    position_fixture(o, a, service_tile).await?;
    service::stock(o, a, "oteryn:item.tibia.i3264", 1, 28100).await?;
    service::stock(o, a, "oteryn:item.tibia.i3043", 25, 28101).await?;
    let recipe =
        oteryn_gameplay_items::imbuement::imbuement_recipe(1, 3).ok_or("Powerful Strike")?;
    for (i, (key, count)) in recipe.materials.iter().enumerate() {
        service::stock(o, a, key, u16::try_from(*count)?, 28102 + u64::try_from(i)?).await?;
    }
    let gold = service::money(h).await?;
    assert_eq!(value(o, a, &format!("{PREFIX}last_lore_killed")).await?, 1);
    assert!(service::completed(h).await?.is_none());
    assert_eq!(
        service::imbue(o, a).await?,
        ImbuementResult::RequirementNotMet
    );
    assert_eq!(service::money(h).await?, gold);
    for (key, count) in recipe.materials {
        assert_eq!(carried(h, key).await?, i64::from(*count));
    }
    shrine(o, a, 4, "last_lore").await?;
    let completed = service::completed(h).await?;
    assert!(completed.is_some());
    position_fixture(o, a, service_tile).await?;
    assert_eq!(service::imbue(o, a).await?, ImbuementResult::Ok);
    assert_eq!(service::money(h).await?, gold - 250000);
    for (key, _) in recipe.materials {
        assert_eq!(carried(h, key).await?, 0);
    }
    let applied: Vec<(i16, i16, i64)> =
        sqlx::query_as("SELECT slot,category,remaining_ms FROM game_item_imbuements")
            .fetch_all(&h.pool)
            .await?;
    assert_eq!(applied, vec![(0, 0, 72_000_000)]);
    assert_eq!(service::completed(h).await?, completed);
    Ok(())
}
