use super::fixture::{Harness, debug};

use super::{AdmittedSession, ComposedFreshAdmission, TestResult};

use oteryn_gameplay_quests::quest::world_callbacks::{EncounterPhase, Position};

use super::questpc7_ferumbras_fixtures::{admit_room_boss, guardian, step, use_at, value, walk};

use oteryn_gameplay_quests::quest::grave_danger::{OUTFIT, QUESTLINE};

const QUEST: &str = "oteryn:quest.grave_danger_quest";

// Measured on the complete 871c1dec catalogue.
const EDRON_SAVE_HASH: &str = "5054575cd55c76480522bdc31bab711873fc7dd859b3832d4bcacbeeede0259e";

const TRACK: &str = "oteryn:quest-progress/questpc7/grave/programme";

const VISITS: &str = "oteryn:quest-progress/questpc7/grave/visits";

const PASSAGES: &str = "oteryn:quest-progress/questpc7/grave/passages";

/// Keep one materializable source drop per reward boss in the positive PG
/// fixture. The separate withheld-reward case uses the unmodified catalogue.
pub(super) fn generation_with_qualified_grave_rewards(
    world: crate::foundation::WorldId,
) -> TestResult<(
    crate::content::ContentActivationController,
    crate::content::NativeEntryContentPin,
)> {
    use sha2::{Digest, Sha256};

    let mut input =
        super::death_ml_loss_composed_fixtures::production_input_with_source("content-1", None)?;
    let loot = input.loot_tables.as_mut().ok_or("pinned loot section")?;
    let mut section: serde_json::Value = serde_json::from_slice(&loot.bytes)?;
    let objectives = oteryn_gameplay_quests::quest::death_objectives::load().map_err(debug)?;
    let tables: Vec<_> = section["creature_loot"]
        .as_array()
        .ok_or("creature loot")?
        .iter()
        .filter(|row| {
            objectives.iter().any(|objective| {
                objective.quest == QUEST
                    && objective.creature
                        != oteryn_gameplay_quests::quest::death_objectives::GRAVE_NICTROS
                    && row["creature"]["key"] == objective.creature
            })
        })
        .map(|row| row["loot"].clone())
        .collect();
    for table in section["tables"].as_array_mut().ok_or("loot tables")? {
        if tables.contains(&table["identity"]) {
            let entries = table["entries"].as_array_mut().ok_or("loot entries")?;
            // Every Grave Danger chest table has this admitted source drop.
            entries.retain(|entry| entry["item"]["key"] == "oteryn:item.tibia.i3035");
            assert_eq!(entries.len(), 1);
        }
    }
    loot.bytes = serde_json::to_vec(&section)?;
    loot.sha256 = Sha256::digest(&loot.bytes)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    crate::content::native_gameplay::test_support::try_activate_input(world, &input).map_err(debug)
}

fn callbacks() -> TestResult<Vec<oteryn_gameplay_quests::quest::world_callbacks::Callback>> {
    Ok(oteryn_gameplay_quests::quest::world_callbacks::load()
        .map_err(debug)?
        .into_iter()
        .filter(|c| {
            c.key.starts_with("oteryn:quest-callback/questpc7-grave-")
                || c.key.ends_with("/boss-fight-count-vlarkorth")
        })
        .collect())
}

fn callback<'a>(
    rows: &'a [oteryn_gameplay_quests::quest::world_callbacks::Callback],
    name: &str,
) -> TestResult<&'a oteryn_gameplay_quests::quest::world_callbacks::Callback> {
    rows.iter()
        .find(|c| c.key == format!("oteryn:quest-callback/questpc7-grave-{name}"))
        .ok_or_else(|| format!("missing {name}").into())
}

pub(super) fn objects() -> TestResult<Vec<(Position, u16)>> {
    let mut cells = std::collections::BTreeMap::new();
    let mut world = callbacks()?;
    world.extend(oteryn_gameplay_quests::quest::world_callbacks::load()
        .map_err(debug)?.into_iter().filter(|c| c.key.contains("/grave-danger/visit/")
            || c.key.ends_with("/boss-fight-sir-baeloc-and-sir-nictros")));
    for c in &world {
        if let Some(encounter) = &c.effects.encounter {
            // The sealed lever rooms are walked from the arrival tile to the exit passage.
            if matches!(
                encounter.phase,
                Some(EncounterPhase::GraveDanger(_) | EncounterPhase::BossRoom(_))
            ) {
                for x in encounter.room_min.x..=encounter.room_max.x {
                    for y in encounter.room_min.y..=encounter.room_max.y {
                        cells.entry((x, y, encounter.room_min.floor)).or_insert(100);
                    }
                }
            }
            for member in &encounter.players {
                for p in [member.from, member.to] {
                    cells.entry((p.x, p.y, p.floor)).or_insert(100);
                }
            }
            for monster in &encounter.monsters {
                let p = monster.position;
                for x in p.x - 4..=p.x + 4 {
                    for y in p.y - 4..=p.y + 4 {
                        cells.entry((x, y, p.floor)).or_insert(100);
                    }
                }
            }
            use oteryn_gameplay_encounters::bosses::phase_controller::king_zelos::{EXIT, GATE};
            for p in [EXIT, GATE] {
                let (x, y, floor) = (u16::try_from(p.x)?, u16::try_from(p.y)?, -i8::try_from(p.floor)?);
                for y in y - 1..=y + 1 {
                    cells.entry((x, y, floor)).or_insert(100);
                }
            }
        }
        for p in c.selector.position.into_iter().chain(c.teleport) {
            for x in p.x - 2..=p.x + 2 {
                for y in p.y - 2..=p.y + 2 {
                    cells.entry((x, y, p.floor)).or_insert(100);
                }
            }
        }
    }
    for c in world {
        if let Some(p) = c.selector.position {
            cells.insert(
                (p.x, p.y, p.floor),
                c.selector.appearance.ok_or("appearance")?,
            );
        }
    }
    for (x, y, floor) in [(33376, 32825, -8), (33392, 32660, -3)] {
        for dx in 0..=2 {
            cells.insert((x + dx - 1, y, floor), 100);
        }
    }
    for x in 33393..=33395 {
        cells.insert((x, 32674, -4), 100);
    }
    for o in oteryn_gameplay_quests::quest::death_objectives::load()
        .map_err(debug)?
        .iter()
        .filter(|o| o.quest == QUEST)
    {
        if let Some(guardian) = &o.guardian {
            let p = guardian.position;
            cells.entry((p.x, p.y, p.floor)).or_insert(100);
        }
    }
    Ok(cells
        .into_iter()
        .map(|((x, y, floor), appearance)| (Position { x, y, floor }, appearance))
        .collect())
}

async fn drive_ritual(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    a: &mut AdmittedSession,
    h: &Harness,
    rows: &[oteryn_gameplay_quests::quest::world_callbacks::Callback],
    variant: Option<&str>,
) -> TestResult<Option<crate::foundation::ExactActorRef>> {
    use crate::gameplay_transport::encounter_phases;
    use oteryn_gameplay_encounters::bosses::phase_controller::king_zelos::{ARRIVAL, ATTEMPT_US, EXIT, GATE};
    use oteryn_protocol_oteryn::world_object::UseDisposition;
    use oteryn_protocol_oteryn::world_spatial::StepDirection;

    let lever = callback(rows, "zelos-lever")?;
    let encounter = lever.effects.encounter.as_ref().ok_or("encounter")?;
    let actor = a.runtime_actor.ok_or("actor")?;
    let ready = lever.selector.position.ok_or("lever")?;
    let appearance = lever.selector.appearance.ok_or("appearance")?;
    assert_eq!(use_at(owner, a, ready, appearance).await?, UseDisposition::Committed);
    let deadlines: Vec<i64> = sqlx::query_scalar(
        "SELECT available_at - floor(extract(epoch FROM clock_timestamp())*1000)::bigint
         FROM game_character_boss_cooldowns WHERE boss_key = 'oteryn:boss.king_zelos'",
    ).fetch_all(&h.pool).await?;
    assert!(matches!(deadlines.as_slice(), [71_940_000..=72_000_000]));
    let started = owner.owner_now().get();
    let king = ritual_actor(owner, "king_zelos").await?;
    let mut outside = GATE;
    outside.y -= 1;
    move_ritual_player(owner, a, outside).await?;
    step(owner, a, StepDirection::South).await?;
    assert_eq!(owner.runtime.lock().await.read_actor_position(actor).map_err(debug)?.position(), outside);
    if variant == Some("ritual-timeout") {
        let mut runtime = owner.runtime.lock().await;
        let states = owner.states.spell_states.lock().await;
        encounter_phases::tick(&mut runtime, &states, started + ATTEMPT_US);
        assert_eq!(runtime.read_actor_position(actor).map_err(debug)?.position(), EXIT);
        assert!(!runtime.contains_live_creature(king));
        assert!(states.encounter_phases.active.lock().map_err(|_| "registry")?.is_empty());
        drop(states);
        drop(runtime);
        let pad = encounter.players.iter().find(|p| p.from.y == ready.y).ok_or("pad")?;
        move_ritual_player(owner, a, super::quest_world_callbacks_fixtures::local(pad.from)).await?;
        let deadline = "SELECT available_at FROM game_character_boss_cooldowns WHERE boss_key = 'oteryn:boss.king_zelos'";
        let original: i64 = sqlx::query_scalar(deadline).fetch_one(&h.pool).await?;
        for _ in 0..2 {
            let appearance = lever.lever.ok_or("lever appearances")?.into_iter()
                .find(|id| super::questpc7_hoist_story_fixtures::target(owner, ready, *id).is_ok())
                .ok_or("live lever")?;
            // The pulled lever only goes back to rest. A pull from rest asks for a new fight.
            let used = lever.lever.is_some_and(|[_, pulled]| pulled == appearance);
            assert_eq!(use_at(owner, a, ready, appearance).await? == UseDisposition::Committed, used);
            assert_at(owner, a, pad.from).await?;
            let after: Vec<i64> = sqlx::query_scalar(deadline).fetch_all(&h.pool).await?;
            assert_eq!(after, [original]);
        }
        return Ok(None);
    }

    let nargol = ritual_actor(owner, "nargol_the_impaler").await?;
    ritual_damage(owner, nargol, "nargol_the_impaler", i64::MAX, started).await?;
    {
        let mut runtime = owner.runtime.lock().await;
        let states = owner.states.spell_states.lock().await;
        encounter_phases::tick(&mut runtime, &states, started);
        encounter_phases::tick(&mut runtime, &states, started + 30_000_000);
    }
    let revived = ritual_actor(owner, "nargol_the_impaler").await?;
    assert_ne!(nargol, revived);
    ritual_damage(owner, revived, "nargol_the_impaler", i64::MAX, started + 30_000_000).await?;

    let magnor = ritual_actor(owner, "magnor_mournbringer").await?;
    ritual_damage(owner, magnor, "magnor_mournbringer", i64::MAX, started).await?;
    {
        let mut runtime = owner.runtime.lock().await;
        let states = owner.states.spell_states.lock().await;
        encounter_phases::tick(&mut runtime, &states, started + 30_000_000);
    }
    let shard = ritual_actor(owner, "shard_of_magnor").await?;
    let shard_health = owner.runtime.lock().await.live_creature_health(shard).ok_or("shard health")?;
    ritual_damage(owner, shard, "shard_of_magnor", 1, started + 30_000_000).await?;
    {
        let runtime = owner.runtime.lock().await;
        let shards = runtime.positioned_melee_census().map_err(debug)?.into_iter()
            .filter(|(a, _, _)| runtime.matches_live_creature_identity(*a, b"oteryn:creature.shard_of_magnor"))
            .collect::<Vec<_>>();
        assert_eq!(shards.len(), 4);
        assert!(shards.iter().all(|(a, _, _)| runtime.live_creature_health(*a) == Some(shard_health - 1)));
    }
    ritual_damage(owner, shard, "shard_of_magnor", i64::MAX, started + 30_000_001).await?;
    let mass = ritual_actor(owner, "regenerating_mass").await?;
    ritual_damage(owner, mass, "regenerating_mass", i64::MAX, started + 30_001_000).await?;

    let rewar = ritual_actor(owner, "rewar_the_bloody").await?;
    ritual_damage(owner, rewar, "rewar_the_bloody", i64::MAX, started + 30_001_000).await?;
    let red = ritual_actor(owner, "the_red_knight").await?;
    for round in 1..=64 {
        let now = started + 31_000_000 + round * 10_000_000;
        {
            let mut runtime = owner.runtime.lock().await;
            let states = owner.states.spell_states.lock().await;
            encounter_phases::tick(&mut runtime, &states, now);
            if !runtime.contains_live_creature(red) {
                break;
            }
        }
        let blood = ritual_actor(owner, "vampiric_blood").await?;
        ritual_damage(owner, blood, "vampiric_blood", i64::MAX, now).await?;
    }
    assert!(!owner.runtime.lock().await.contains_live_creature(red), "only blood death defeats the knight");
    step(owner, a, StepDirection::South).await?;
    assert_eq!(
        owner.runtime.lock().await.read_actor_position(actor).map_err(debug)?.position(),
        ARRIVAL,
        "the production north gate opens after the four exact knight phases"
    );
    if variant == Some("ritual") {
        hex::exercise(owner, a, king, started + 700_000_000).await?;
    }
    let king_position = encounter.monsters.iter().find(|m| m.creature.ends_with(".king_zelos")).ok_or("king")?.position;
    let mut near_king = super::quest_world_callbacks_fixtures::local(king_position);
    near_king.y += 3;
    move_ritual_player(owner, a, near_king).await?;
    Ok(Some(king))
}

/// Krule, Osam, Azaram and Scarlett spawn from their source lever; the journey
/// leaves the player on its first staging tile.
async fn pull_boss_lever(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    a: &mut AdmittedSession,
    rows: &[oteryn_gameplay_quests::quest::world_callbacks::Callback],
    boss: &str,
) -> TestResult<crate::foundation::ExactActorRef> {
    use oteryn_protocol_oteryn::world_object::UseDisposition;
    let short = boss.rsplit('_').next().ok_or("boss name")?;
    let name = match boss {
        "scarlett_etzel" => "scarlett-lever".to_owned(),
        _ => format!("{short}-lever"),
    };
    let lever = if boss == "count_vlarkorth" {
        rows.iter()
            .find(|c| c.key.ends_with("/boss-fight-count-vlarkorth"))
            .ok_or("Count lever")?
    } else {
        callback(rows, &name)?
    };
    let at = lever.selector.position.ok_or("lever")?;
    let appearance = lever.selector.appearance.ok_or("lever appearance")?;
    // A committed pull changes the lever graphic and revision. Replay the original hit.
    let replay = (boss == "count_vlarkorth")
        .then(|| super::questpc7_hoist_story_fixtures::target(owner, at, appearance))
        .transpose()?;
    assert_eq!(
        use_at(owner, a, at, appearance).await?,
        UseDisposition::Committed
    );
    let actor = ritual_actor(owner, boss).await?;
    if let Some(payload) = replay {
        let id = a.continuity.next_command_id;
        let reply = super::quest_world_callbacks_fixtures::wire(owner, a, id, 2, payload).await?;
        assert_ne!(
            oteryn_protocol_oteryn::world_object::decode_use_result(&reply).map_err(debug)?,
            UseDisposition::Committed
        );
        assert_eq!(ritual_actor(owner, boss).await?, actor);
    }
    if boss == "scarlett_etzel" {
        // The mirror puzzle that opens her is covered by grave_danger_tests.
        owner
            .runtime
            .lock()
            .await
            .set_encounter_damage_rule(
                actor,
                oteryn_gameplay_entities::carrier::encounter_damage::EncounterDamageRule::Reduction {
                    percent: 0,
                },
            )
            .map_err(debug)?;
    }
    Ok(actor)
}

async fn ritual_actor(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    creature: &str,
) -> TestResult<crate::foundation::ExactActorRef> {
    let runtime = owner.runtime.lock().await;
    let key = format!("oteryn:creature.{creature}");
    runtime.positioned_melee_census().map_err(debug)?.into_iter()
        .map(|(actor, _, _)| actor)
        .find(|actor| runtime.matches_live_creature_identity(*actor, key.as_bytes()))
        .ok_or_else(|| format!("missing ritual creature {creature}").into())
}

async fn ritual_damage(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    actor: crate::foundation::ExactActorRef,
    creature: &str,
    damage: i64,
    now: u64,
) -> TestResult {
    let mut runtime = owner.runtime.lock().await;
    let states = owner.states.spell_states.lock().await;
    let occurrence = format!("zelos-fixture-{now}-{creature}-{damage}");
    let binding = format!("{occurrence}\0native");
    let key = format!("oteryn:creature.{creature}");
    let health = i64::try_from(runtime.live_creature_health(actor).ok_or("creature health")?)?;
    let hit = runtime.borrow_exact_actor_commit_at_us(now).commit_damage(
        actor,
        crate::foundation::OwnerDamageCommand {
            target: key.as_bytes(),
            occurrence: occurrence.as_bytes(),
            binding: binding.as_bytes(),
            damage: damage.min(health),
        },
    ).map_err(debug)?;
    if hit.health_after == 0 {
        let mut deaths = runtime.borrow_combat_death();
        let receipt = deaths.committed_lethal_receipt(actor).map_err(debug)?;
        deaths.project_committed_lethal(receipt).map_err(debug)?;
        states.encounter_phases.note_projected_death(&mut runtime, actor, now);
    }
    Ok(())
}

async fn move_ritual_player(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    a: &AdmittedSession,
    to: crate::foundation::MovementLocalPosition,
) -> TestResult {
    let mut runtime = owner.runtime.lock().await;
    let actor = a.runtime_actor.ok_or("actor")?;
    let expected = runtime.read_actor_position(actor).map_err(debug)?;
    let map = owner.bundle_map().ok_or("map")?;
    let closed = crate::map::floor::BundleDoors(&map.facts);
    let proof = crate::map::floor::prepare_quest_callback_teleport(
        &runtime, owner.movement_cells(), actor, a.game_session_id, expected, to, false,
        &closed,
    ).map_err(debug)?;
    runtime.commit_quest_relocation(vec![proof], || true).map_err(debug)?;
    Ok(())
}

async fn assert_at(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    a: &AdmittedSession,
    p: Position,
) -> TestResult {
    assert_eq!(
        owner
            .runtime
            .lock()
            .await
            .read_actor_position(a.runtime_actor.ok_or("actor")?)
            .map_err(debug)?
            .position(),
        super::quest_world_callbacks_fixtures::local(p),
        "native earned destination"
    );
    Ok(())
}

async fn no_rewards(h: &Harness) -> TestResult {
    let counts:(i64,i64)=sqlx::query_as("SELECT (SELECT count(*) FROM game_account_appearance_unlocks WHERE unlock_key LIKE 'oteryn:outfit.hand_of_the_inquisition/quest-grant/%'),(SELECT count(*) FROM game_account_achievements WHERE achievement_key='oteryn:achievement/inquisition_s_hand')").fetch_one(&h.pool).await?;
    assert_eq!(counts, (0, 0));
    Ok(())
}

pub(super) async fn exercise(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    a: &mut AdmittedSession,
    h: &Harness,
    report_case: Option<&str>,
    past_scarlett_objective: bool,
) -> TestResult {
    use crate::gameplay_transport::connection::FreshAdmissionAuthority;
    use oteryn_gameplay_entities::content_adapters::NativeGameplayRuntimeExt;
    use oteryn_protocol_oteryn::world_object::{UseDisposition, decode_use_result};
    use oteryn_protocol_oteryn::world_spatial::StepDirection;
    let version: String = sqlx::query_scalar("SHOW server_version")
        .fetch_one(&h.pool)
        .await?;
    eprintln!("QUESTPC7_GRAVE POSTGRES_STARTED version={version}");
    let rows = callbacks()?;
    // The King Zelos ritual owns its lever, four corners and sixteen tunnels.
    let ritual = rows
        .iter()
        .filter(|row| {
            ["zelos-lever", "zelos-corner-", "zelos-tunnel-"]
                .iter()
                .any(|part| row.key.contains(part))
        })
        .count();
    // Entry, twelve surveys, five knight passages, five source boss levers, the Zelos
    // passage, Cobra, the Scarlett wall and passage, the reward, and thirteen ways
    // back on the city graves and the Zelos door (seven returns, six onward).
    assert_eq!((rows.len() - ritual, ritual), (41, 21));
    let native = owner
        .active_generation
        .and_then(|g| g.native_gameplay())
        .ok_or("native")?;
    native
        .install_companion_policies(&mut *owner.runtime.lock().await)
        .map_err(debug)?;
    let actor = a.runtime_actor.ok_or("actor")?;
    let f = owner
        .current_quest_fence(a.game_session_id)
        .await
        .map_err(|()| "fence")?
        .ok_or("fence")?;
    owner
        .runtime
        .lock()
        .await
        .bind_attacker_lease(
            actor,
            a.game_session_id,
            crate::foundation::CharacterLease::new(
                crate::foundation::CharacterId::decode(f.character_id.as_bytes()).map_err(debug)?,
                f.character_lease_generation,
            )
            .map_err(debug)?,
        )
        .map_err(debug)?;
    let mut selected = a.continuity.selected_capabilities.as_slice().to_vec();
    selected.extend([3, 4, 6, 11, 15, 18, 25]);
    selected.sort_unstable();
    selected.dedup();
    let offered = crate::gameplay_transport::appearance_change::offer::offered(
        owner.offered_capabilities(),
        owner.appearance_available(),
    );
    a.continuity.selected_capabilities =
        crate::gameplay_transport::capabilities::SelectedCapabilities::select(&offered, &selected)
            .ok_or("capabilities")?;
    if report_case == Some("water") {
        return water::exercise(owner, a, h, &rows).await;
    }
    if report_case == Some("count") {
        let encounter = rows
            .iter()
            .find(|c| c.key.ends_with("/boss-fight-count-vlarkorth"))
            .and_then(|c| c.effects.encounter.as_ref())
            .ok_or("Count encounter")?;
        let pad = &encounter.players[0];
        move_ritual_player(
            owner,
            a,
            super::quest_world_callbacks_fixtures::local(pad.from),
        )
        .await?;
        assert!(
            guardian(owner, encounter.monsters[0].position)
                .await?
                .is_none()
        );
        let before: i64 = sqlx::query_scalar(
            "SELECT floor(extract(epoch FROM clock_timestamp())*1000)::bigint",
        )
        .fetch_one(&h.pool)
        .await?;
        pull_boss_lever(owner, a, &rows, "count_vlarkorth").await?;
        let deadlines: Vec<(i64, i64)> = sqlx::query_as(
            "SELECT available_at, floor(extract(epoch FROM clock_timestamp())*1000)::bigint
             FROM game_character_boss_cooldowns JOIN game_source_boss_admissions
             USING (boss_key, admission) WHERE boss_key = 'oteryn:boss.count_vlarkorth'",
        )
        .fetch_all(&h.pool)
        .await?;
        assert_eq!(deadlines.len(), 1, "one paid entry despite replay");
        let (deadline, after) = deadlines[0];
        assert!((before..=after).contains(&(deadline - 72_000_000)));
        assert_at(owner, a, pad.to).await?;
        return no_rewards(h).await;
    }
    if report_case == Some("legacy") {
        const COMMISSION: &str = "oteryn:quest-progress/questpc7/inquisition/programme";
        // Imported save from the old route with Henricus's commission already recorded.
        super::qengine_outfit_stories_fixtures::seed_quest_prerequisites(
            h,
            owner,
            a,
            &[
                (PASSAGES.into(), 7),
                (OUTFIT.into(), 1),
                (COMMISSION.into(), 0),
            ],
            233,
        )
        .await?;
        owner.refresh_quest_session(a.game_session_id, false).await;
        report(owner, a, "report").await?;
        assert_eq!(
            value(owner, a, QUESTLINE).await?,
            5,
            "legacy commission can report"
        );
        assert_eq!(value(owner, a, COMMISSION).await?, 0);
        let grants: i64 = sqlx::query_scalar("SELECT count(*) FROM game_account_appearance_unlocks WHERE unlock_key LIKE 'oteryn:outfit.hand_of_the_inquisition/quest-grant/%'").fetch_one(&h.pool).await?;
        assert_eq!(grants, 0, "the outfit marker prevents a duplicate grant");
        return Ok(());
    }
    assert_eq!(value(owner, a, TRACK).await?, -1, "no quest progress seeds");
    step(owner, a, StepDirection::East).await?;
    assert_eq!(value(owner, a, TRACK).await?, 1);
    assert_eq!(value(owner, a, VISITS).await?, 0);
    let fence = a.item_fence.ok_or("Grave Danger character fence")?;
    let entry_pin: String = sqlx::query_scalar(
        "SELECT encode(definition_hash, 'hex') FROM game_character_quest_states
         WHERE character_id = encode($1, 'hex')::uuid AND quest_key = $2",
    )
    .bind(fence.character_id.as_bytes().as_slice())
    .bind(QUEST)
    .fetch_one(&h.pool)
    .await?;
    assert_eq!(
        entry_pin, "c3b5e91266ce1a2d22064cdc642dd956982ca48a2f600a1f1e23efcc9d2e7a2e",
        "fresh entry must write the published Grave Danger save pin"
    );
    for i in 0..12 {
        let c = callback(&rows, &format!("survey-{i}"))?;
        let target = c.selector.position.ok_or("grave")?;
        let appearance = c.selector.appearance.ok_or("grave appearance")?;
        if i == 0 {
            let premium = owner.premium_coordinator;
            owner.premium_coordinator = None;
            assert_eq!(
                use_at(owner, a, target, appearance).await?,
                UseDisposition::Rejected
            );
            owner.premium_coordinator = premium;
            assert_eq!(
                value(owner, a, VISITS).await?,
                0,
                "current Premium at each grave"
            );
        }
        assert_eq!(
            use_at(owner, a, target, appearance).await?,
            UseDisposition::Committed
        );
        assert_eq!(value(owner, a, VISITS).await?, i64::from(i + 1));
        assert_at(owner, a, c.teleport.ok_or("earned journey")?).await?;
        if i == 0 {
            // Preserve the real Edron write and restore the pin that its deployed
            // definition would have recorded before Jack's start was introduced.
            let mut save = h.pool.begin().await?;
            sqlx::query("SET LOCAL session_replication_role=replica")
                .execute(&mut *save)
                .await?;
            let state = sqlx::query(
                "UPDATE game_character_quest_states SET definition_hash = decode($2, 'hex')
                 WHERE quest_key = $1 AND completed_character_revision IS NULL",
            )
            .bind(QUEST)
            .bind(EDRON_SAVE_HASH)
            .execute(&mut *save)
            .await?;
            assert_eq!(state.rows_affected(), 1);
            let receipts = sqlx::query(
                "UPDATE game_character_quest_receipts SET definition_hash = decode($2, 'hex')
                 WHERE quest_key = $1",
            )
            .bind(QUEST)
            .bind(EDRON_SAVE_HASH)
            .execute(&mut *save)
            .await?;
            assert_eq!(receipts.rows_affected(), 2);
            save.commit().await?;
            owner.refresh_quest_session(a.game_session_id, true).await;
        }
    }
    no_rewards(h).await?;
    let objectives = oteryn_gameplay_quests::quest::death_objectives::load().map_err(debug)?;
    let names = [
        "count_vlarkorth",
        "duke_krule",
        "earl_osam",
        "lord_azaram",
        "sir_baeloc",
        "sir_nictros",
        "king_zelos",
        "scarlett_etzel",
    ];
    for (i, name) in names.iter().enumerate() {
        if i == 7 {
            let c = callback(&rows, "cobra")?;
            walk(owner, a, c.selector.position.ok_or("cobra entrance")?).await?;
            assert_eq!(
                value(
                    owner,
                    a,
                    "oteryn:quest-progress/quest/u12_20/grave_danger/cobra_bastion/access"
                )
                .await?,
                1,
                "retained source step grants actual Cobra access"
            );
            assert_eq!(
                use_at(
                    owner,
                    a,
                    c.selector.position.ok_or("Cobra")?,
                    c.selector.appearance.ok_or("Cobra appearance")?
                )
                .await?,
                UseDisposition::Committed
            );
            assert_eq!(value(owner, a, TRACK).await?, 3);
            assert_at(owner, a, c.teleport.ok_or("Cobra destination")?).await?;
        }
        owner.refresh_quest_session(a.game_session_id, false).await;
        let objective = objectives
            .iter()
            .find(|o| o.key == format!("oteryn:quest-death/questpc7-grave-{name}"))
            .ok_or("native objective")?;
        let target = if *name == "king_zelos" {
            water::access(owner, a).await?;
            owner.refresh_quest_session(a.game_session_id, true).await;
            let target = drive_ritual(owner, a, h, &rows, report_case).await?;
            if let Some(target) = target {
                target
            } else {
                return Ok(());
            }
        } else if let Some(at) = objective
            .guardian
            .as_ref()
            .map(|guardian| guardian.position)
        {
            // The room of the two brothers owns their fight.
            if matches!(*name, "sir_baeloc" | "sir_nictros") {
                admit_room_boss(owner, &objective.creature, at).await?
            } else {
                guardian(owner, at).await?.ok_or("earned native boss")?
            }
        } else {
            pull_boss_lever(owner, a, &rows, name).await?
        };
        if past_scarlett_objective && *name == "scarlett_etzel" {
            let mut tx = h.pool.begin().await?;
            sqlx::query("SET LOCAL session_replication_role = replica").execute(&mut *tx).await?;
            sqlx::query("INSERT INTO game_character_quest_tracks(character_id,quest_key,track_key,value,committed_character_revision)
                SELECT character_id,$1,$2,1,character_revision FROM game_character_roots WHERE character_id=encode($3,'hex')::uuid
                ON CONFLICT(character_id,track_key) DO UPDATE SET value=EXCLUDED.value")
                .bind(QUEST).bind(format!("oteryn:quest-progress/questpc7/grave/boss_{i}"))
                .bind(super::fixture::id(41).as_slice()).execute(&mut *tx).await?;
            tx.commit().await?;
        }
        super::questpc7_native_deaths_fixtures::lethal_creature(
            owner,
            a,
            target,
            20000 + u64::try_from(i)?,
            &format!("oteryn:creature.{name}"),
        )
        .await?;
        assert_eq!(
            value(
                owner,
                a,
                &format!("oteryn:quest-progress/questpc7/grave/boss_{i}")
            )
            .await?,
            1
        );
        if i == 6 && report_case == Some("after-kill") {
            assert_eq!(value(owner, a, PASSAGES).await?, 5);
            // A surviving risen soldier stands four tiles south of the king, where
            // the report NPC would be placed.
            step(owner, a, StepDirection::North).await?;
            report(owner, a, "report").await?;
            assert_eq!(
                value(owner, a, QUESTLINE).await?,
                5,
                "credited kill qualifies before passage"
            );
            return Ok(());
        }
        let scarlett_grants: i64 = sqlx::query_scalar(
            "SELECT count(*) FROM game_account_achievements
             WHERE achievement_key='oteryn:achievement/a_study_in_scarlett'",
        )
        .fetch_one(&h.pool)
        .await?;
        assert_eq!(scarlett_grants, i64::from(*name == "scarlett_etzel"));
        let name = match i {
            0 => "knight-passage-0",
            1 => "knight-passage-1",
            2 => "knight-passage-2",
            3 => "knight-passage-3",
            4 | 5 => "knight-passage-4",
            6 => "zelos-passage",
            _ => "scarlett-passage",
        };
        let c = callback(&rows, name)?;
        let exit = c.selector.position.ok_or("passage")?;
        if i == 4 {
            walk(owner, a, exit).await?;
            assert_eq!(
                value(owner, a, PASSAGES).await?,
                4,
                "one Sir cannot substitute for the other"
            );
            step(owner, a, StepDirection::East).await?;
            continue;
        }
        walk(owner, a, exit).await?;
        let expected = if i < 4 {
            i64::try_from(i + 1)?
        } else if i == 5 {
            5
        } else if i == 6 {
            6
        } else {
            7
        };
        assert_eq!(value(owner, a, PASSAGES).await?, expected);
        assert_at(owner, a, c.teleport.ok_or("earned passage")?).await?;
    }
    assert_eq!(
        value(
            owner,
            a,
            "oteryn:quest-progress/crystalserver/quest/u12_20/grave_danger/bosses/king_zelos_door"
        )
        .await?,
        1
    );
    no_rewards(h).await?;
    assert_eq!(value(owner, a, QUESTLINE).await?, 4);
    assert_eq!(value(owner, a, OUTFIT).await?, -1);
    report(owner, a, "report!").await?;
    let base: i64 = sqlx::query_scalar("SELECT count(*) FROM game_account_appearance_unlocks WHERE unlock_key='oteryn:outfit.hand_of_the_inquisition/quest-grant/0'").fetch_one(&h.pool).await?;
    assert_eq!(
        base, 1,
        "the qualified Zelos report alone grants the base outfit"
    );
    assert_eq!(value(owner, a, QUESTLINE).await?, 5);
    assert_eq!(value(owner, a, OUTFIT).await?, 1);
    let reward = callback(&rows, "reward")?;
    let p = reward.selector.position.ok_or("reward")?;
    let appearance = reward.selector.appearance.ok_or("armour")?;
    let premium = owner.premium_coordinator;
    owner.premium_coordinator = None;
    assert_eq!(
        use_at(owner, a, p, appearance).await?,
        UseDisposition::Rejected
    );
    owner.premium_coordinator = premium;
    let before_achievement: i64 = sqlx::query_scalar("SELECT count(*) FROM game_account_achievements WHERE achievement_key='oteryn:achievement/inquisition_s_hand'").fetch_one(&h.pool).await?;
    assert_eq!(
        before_achievement, 1,
        "Jack's report awards Inquisition's Hand"
    );
    let command = a.continuity.next_command_id;
    let payload = super::questpc7_hoist_story_fixtures::target(owner, p, appearance)?;
    assert_eq!(
        use_at(owner, a, p, appearance).await?,
        UseDisposition::Committed
    );
    let replay = super::quest_world_callbacks_fixtures::wire(owner, a, command, 2, payload).await?;
    assert_eq!(
        decode_use_result(&replay).map_err(debug)?,
        UseDisposition::Committed
    );
    assert_eq!(value(owner, a, TRACK).await?, 4);
    let counts:(i64,i64)=sqlx::query_as("SELECT (SELECT count(*) FROM game_account_appearance_unlocks WHERE unlock_key='oteryn:outfit.hand_of_the_inquisition/quest-grant/0'),(SELECT count(*) FROM game_account_achievements WHERE achievement_key='oteryn:achievement/inquisition_s_hand')").fetch_one(&h.pool).await?;
    assert_eq!(counts, (1, 1));
    let completed:bool=sqlx::query_scalar("SELECT completed_character_revision IS NOT NULL FROM game_character_quest_states WHERE character_id=encode($1,'hex')::uuid AND quest_key=$2").bind(super::fixture::id(41).as_slice()).bind(QUEST).fetch_one(&h.pool).await?;
    assert!(completed);
    let before:String=sqlx::query_scalar("SELECT completed_character_revision::text FROM game_character_quest_states WHERE character_id=encode($1,'hex')::uuid AND quest_key=$2").bind(super::fixture::id(41).as_slice()).bind(QUEST).fetch_one(&h.pool).await?;
    assert_eq!(
        use_at(owner, a, p, appearance).await?,
        UseDisposition::NothingToUse,
        "completed phase removes the selected overlay and preserves native armour behaviour"
    );
    let after:String=sqlx::query_scalar("SELECT completed_character_revision::text FROM game_character_quest_states WHERE character_id=encode($1,'hex')::uuid AND quest_key=$2").bind(super::fixture::id(41).as_slice()).bind(QUEST).fetch_one(&h.pool).await?;
    assert_eq!(after, before, "inactive repeat cannot advance completion");
    let repeated:(i64,i64)=sqlx::query_as("SELECT (SELECT count(*) FROM game_account_appearance_unlocks WHERE unlock_key LIKE 'oteryn:outfit.hand_of_the_inquisition/quest-grant/%'),(SELECT count(*) FROM game_account_achievements WHERE achievement_key='oteryn:achievement/inquisition_s_hand')").fetch_one(&h.pool).await?;
    assert_eq!(
        repeated,
        (1, 1),
        "inactive repeat creates no additional grants or addons"
    );
    let observed = owner
        .appearance_observation(actor, a.game_session_id, vec![])
        .await
        .ok_or("appearance")?;
    assert!(
        observed
            .catalogue
            .outfits
            .iter()
            .any(|o| o.key == "oteryn:outfit.hand_of_the_inquisition")
    );
    let change = oteryn_protocol_oteryn::appearance::Change {
        context: observed.catalogue.context,
        expected_root_revision: observed.catalogue.root_revision,
        prior: observed.catalogue.selected,
        selection: oteryn_protocol_oteryn::appearance::Selection {
            outfit_key: "oteryn:outfit.hand_of_the_inquisition".into(),
            colours: [0; 4],
            addons: 0,
            mount_key: None,
        },
        content_revision: owner
            .appearance_context()
            .ok_or("cosmetics")?
            .1
            .content_revision()
            .into(),
    };
    let command = a.continuity.next_command_id;
    let reply = super::quest_world_callbacks_fixtures::wire(
        owner,
        a,
        command,
        25,
        change.encode().map_err(debug)?,
    )
    .await?;
    assert!(matches!(
        oteryn_protocol_oteryn::appearance::ChangeResult::decode(&reply).map_err(debug)?,
        oteryn_protocol_oteryn::appearance::ChangeResult::Committed(_)
    ));
    Ok(())
}

/// Each visit meets Jack beside the player; the one of an earlier visit leaves first.
async fn retire_jack(owner: &ComposedFreshAdmission<'_, '_, '_>) -> TestResult {
    owner
        .runtime
        .lock()
        .await
        .remove_dynamic_npc(oteryn_gameplay_quests::quest::grave_danger::NPC)
        .map_err(debug)?;
    Ok(())
}

async fn report(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    a: &mut AdmittedSession,
    words: &str,
) -> TestResult {
    retire_jack(owner).await?;
    let [jack] = super::classic_quests_fixtures::install(
        owner,
        a,
        [oteryn_gameplay_quests::quest::grave_danger::NPC],
    )
    .await?;
    let mut npc_sequence = a.continuity.next_command_id;
    let disposition =
        super::questpc7_outfit_items_fixtures::talk(owner, a, jack, &mut npc_sequence, words)
            .await?;
    assert_eq!(
        disposition,
        oteryn_protocol_oteryn::npc_service::NpcIntentDisposition::Ok,
        "{words}"
    );
    Ok(())
}

#[path = "grave/cobra.rs"]
mod cobra;

#[path = "grave/hex.rs"]
mod hex;

#[path = "grave/water.rs"]
mod water;
