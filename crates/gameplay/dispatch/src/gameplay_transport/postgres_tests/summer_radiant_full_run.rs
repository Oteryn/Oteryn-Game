//! Radiant respawn, combat, durable kill settlement, and loot custody.
use super::fixture::{Harness, debug, id};
use super::kill_reward_e2e_fixtures::scenario_thread;
use super::{
    AdmittedSession, ComposedFreshAdmission, Dependencies, TestResult, prepare_current_session,
};
use crate::content::NativeEntryStart;
use crate::content::channel_content_pin::ChannelContentPin;
use crate::domain::charm::{BestiaryRaceKey, CharmKey, CharmStage};
use crate::durability::charm_state::{CharacterCharmState, CombatCharmState};
use crate::foundation::{
    CharacterId, CharacterLease, CommandStatus, GameSessionId, MovementLocalPosition, WorldId,
};
use crate::gameplay_transport::capabilities::SelectedCapabilities;
use crate::gameplay_transport::connection::{
    FirstEntryOutcome, FreshAdmissionAuthority, UseCommand,
};
use crate::gameplay_transport::kill_reward::{
    DrainOutcome, KillSink, TakeOutcome, record_creature_kill,
};
use crate::map::overlay::TilePos;
use oteryn_gameplay_entities::content_adapters::NativeGameplayRuntimeExt;
use oteryn_gameplay_items::loot_plan::{LootPlanDeathKey, LootTableDefinition, plan_creature_loot};
use oteryn_protocol_oteryn::attack::AttackIntentDisposition;
use oteryn_protocol_oteryn::item_view::CAPABILITY_ITEM_VIEW_MOVE_V1;
use oteryn_protocol_oteryn::quick_loot::{
    CAPABILITY_QUICK_LOOT_V1, COMMAND_TYPE_QUICK_LOOT, QuickLootAction, QuickLootRequest,
    decode_quick_loot_result, encode_quick_loot_request,
};
use oteryn_protocol_oteryn::world_spatial_entities::{
    CAPABILITY_WORLD_SPATIAL_ENTITIES, EntityRef,
};
use std::collections::BTreeMap;
use std::time::Duration;

const INQUISITOR: &str = "inquisitor";
const INQUISITOR_PRODUCT: &str = "oteryn:item.tibia.i54359";
const SHARED_PRODUCT: &str = "oteryn:item.tibia.i54362";
const INQUISITOR_CONTAINER: &str = "oteryn:item.tibia.i35848";
const INQUISITOR_OTHER: &str = "oteryn:item.tibia.i54599";
const GUT_STAGE_THREE_HUNDREDTHS: u32 = 1_200;

#[derive(Clone, Copy, PartialEq, Eq)]
enum GutCase {
    Unassigned,
    Assigned,
}

#[test]
fn summer_population_radiant_spawn_kill_claim_each() -> TestResult {
    run_radiant_cases(&[
        ("acolyte", None),
        (INQUISITOR, None),
        ("paragon", None),
        ("templar", None),
        ("warden", None),
        ("zealot", None),
    ])
}

#[test]
fn summer_population_radiant_inquisitor_gut_widens_native_product_loot() -> TestResult {
    run_radiant_cases(&[
        (INQUISITOR, Some(GutCase::Unassigned)),
        (INQUISITOR, Some(GutCase::Assigned)),
    ])
}

fn run_radiant_cases(cases: &'static [(&'static str, Option<GutCase>)]) -> TestResult {
    let Ok(_admin) = std::env::var("OTERYN_TEST_POSTGRES_ADMIN_URL") else {
        return Ok(());
    };
    scenario_thread::run_async(async move |admin| {
        use oteryn_gameplay_foundation::scheduled_events::{Schedule, test_clock};
        let _normal_rates = test_clock::set(Schedule::default(), 0);
        let world = WorldId::decode(&id(42)).map_err(debug)?;
        let (controller, pin) =
            crate::content::native_gameplay::test_support::activated_loop_monster(world, false);
        let active = controller.active().ok_or("active generation")?;
        let native = active.native_gameplay().ok_or("native gameplay")?;
        let declarations = [
            include_str!("../../../../../../content/world/spawns/spawns-00000-01999.json"),
            include_str!("../../../../../../content/world/spawns/spawns-02000-03999.json"),
        ]
        .into_iter()
        .map(serde_json::from_str::<serde_json::Value>)
        .collect::<Result<Vec<_>, _>>()?;
        let lowered = oteryn_gameplay_quests::quest::loader::load_embedded_quest_state("content-1")
            .map_err(debug)?;
        let quest_catalogue = std::sync::Arc::new(
            oteryn_gameplay_quests::quest::task_board::extend(lowered.catalogue())
                .map_err(debug)?,
        );
        for &(name, gut) in cases {
            let key = format!("oteryn:creature.radiant_{name}");
            // The first authored Templar point has a provisional decoration.
            // Use the next authored point so the two-cell combat crop resolves.
            let point = declarations
                .iter()
                .filter_map(|shard| shard["records"].as_array())
                .flatten()
                .filter_map(|source| source["declaration"]["points"].as_array())
                .flatten()
                .filter(|point| point["creature"] == key)
                .nth(usize::from(name == "templar"))
                .ok_or_else(|| format!("{key} has no pinned spawn point"))?;
            let respawn_ms = point["respawn_ms"]
                .as_u64()
                .ok_or("pinned respawn period")?;
            let cell = &point["cell"];
            let target_tile = TilePos {
                x: u16::try_from(cell["x"].as_u64().ok_or("spawn x")?)?,
                y: u16::try_from(cell["y"].as_u64().ok_or("spawn y")?)?,
                floor: -i8::try_from(cell["floor"].as_u64().ok_or("spawn floor")?)?,
            };
            let entry_tile = TilePos {
                x: target_tile.x.checked_sub(1).ok_or("spawn approach x")?,
                ..target_tile
            };
            let bundle =
                super::source_world_crop::world(entry_tile, target_tile, entry_tile, native)?;
            assert!(
                bundle.enterable(entry_tile),
                "{key}: approach must be walkable"
            );
            assert!(
                bundle.enterable(target_tile),
                "{key}: spawn must be walkable"
            );
            let local =
                |cell: TilePos| (i32::from(cell.x), i32::from(cell.y), -i16::from(cell.floor));
            let player_start = local(entry_tile);
            let spawn_cell = local(target_tile);
            let frame = bundle.frame_binding_digest(world);
            let qualified = pin.qualified_room();
            let combat_room = qualified
                .bundle_view(
                    bundle
                        .movement_cells(qualified.movement_cells())
                        .map_err(debug)?,
                    frame,
                    bundle.map_revision_digest(),
                    NativeEntryStart {
                        x: player_start.0,
                        y: player_start.1,
                        floor: player_start.2,
                    },
                )
                .ok_or("qualified Radiant combat map")?;
            let h = Harness::create_with_admission_seed(
                admin.clone(),
                "summer_radiant_full_run",
                false,
                false,
            )
            .await?;
            eprintln!("w16summer-marker: summer_population_radiant_spawn_kill_claim_each db ready");
            let started = std::time::Instant::now();
            prepare_current_session(&h).await?;
            super::item_look_fixtures::seed_main_backpack(&h, &[]).await?;
            let seal = h.recovery.seal_current().map_err(debug)?;
            let authority = h
                .root
                .open_character_authority(&seal)
                .await
                .map_err(debug)?;
            let mut deps = Dependencies::with_content_and_capacity(
                ChannelContentPin::from_activation(
                    world,
                    pin.activation_sequence(),
                    active.identity().server_artifact_digest(),
                    active.identity().client_artifact_digest(),
                    frame,
                    bundle.map_revision_digest(),
                    player_start,
                ),
                qualified.clone(),
                crate::spell::cast::v1_spell_book().map_err(debug)?,
                3, // One player, one creature, and activation headroom.
            )?;
            deps.combat_room = Some(combat_room.clone());
            let actor = deps.actor;
            let session = deps.admitted.game_session_id;
            let mut owner = deps.owner(&h, &authority);
            owner.active_generation = Some(active);
            owner.quest_catalogue = Some(std::sync::Arc::clone(&quest_catalogue));
            owner.movement_cells = combat_room.movement_cells().into();
            sqlx::query("INSERT INTO game_character_equipment_state(character_id,revision) VALUES(encode($1,'hex')::uuid,1)")
                .bind(id(41).as_slice()).execute(&h.pool).await?;
            sqlx::query("INSERT INTO game_control_scope_grants VALUES (session_user, encode($1,'hex')::uuid, encode($2,'hex')::uuid, 4)")
                .bind(id(42).as_slice()).bind(id(43).as_slice()).execute(&h.pool).await?;
            sqlx::query("SELECT game_content_record_activation(encode($1,'hex')::uuid, encode($2,'hex')::uuid, $3::text::numeric(20,0), NULL, $4, $5, $6)")
                .bind(id(42).as_slice()).bind(id(43).as_slice())
                .bind(pin.activation_sequence().to_string())
                .bind(active.identity().server_artifact_digest().as_slice())
                .bind(active.identity().client_artifact_digest().as_slice())
                .bind(frame.as_slice()).execute(&h.pool).await?;
            let reward = native.reward_table().row(&key).map_err(debug)?;
            let loot_ref = reward.loot_table_ref.as_ref().ok_or("pinned loot table")?;
            let gut_table = gut
                .map(|_| inquisitor_gut_table(&reward.loot_table))
                .transpose()?;
            let expected_table = match gut {
                Some(GutCase::Assigned) => gut_table.as_ref().ok_or("Gut expectation")?,
                _ => &reward.loot_table,
            };
            // Both Gut cases use the same loot draw. The control rolls a native container
            // and stage-three Gut adds the Inquisitor's creature product on that draw.
            // The respawn reuses the first free actor slot.
            let draw_key = |generation| {
                LootPlanDeathKey::new(id(42), id(43), 1, actor.actor_local_id() + 1, generation)
            };
            let generation = (2..=20_000)
                .find(|generation| {
                    let death = draw_key(*generation);
                    let Ok(base) = plan_creature_loot(death, loot_ref, &reward.loot_table) else {
                        return false;
                    };
                    let Some(gut_table) = &gut_table else {
                        return !base.entries.is_empty();
                    };
                    plan_creature_loot(death, loot_ref, gut_table).is_ok_and(|boosted| {
                        base.entries
                            .iter()
                            .any(|entry| entry.item.production_key == INQUISITOR_CONTAINER)
                            && !base
                                .entries
                                .iter()
                                .any(|entry| entry.item.production_key == INQUISITOR_PRODUCT)
                            && boosted
                                .entries
                                .iter()
                                .any(|entry| entry.item.production_key == INQUISITOR_PRODUCT)
                            && boosted.entries.len() == base.entries.len() + 1
                    })
                })
                .ok_or("positive pinned loot occurrence")?;
            let (point, initial) = {
                let mut runtime = deps.runtime.lock().await;
                native
                    .install_companion_policies(&mut runtime)
                    .map_err(debug)?;
                let hp = u64::try_from(
                    runtime
                        .companion_policy(&key)
                        .map_err(debug)?
                        .maximum_health,
                )?;
                let unused_session = GameSessionId::decode(&id(245)).map_err(debug)?;
                for _ in 2..generation {
                    let unused = runtime
                        .reserve_fresh_session(unused_session)
                        .map_err(debug)?;
                    runtime
                        .rollback_definitely_uncommitted(unused)
                        .map_err(debug)?;
                }
                runtime
                    .realize_activation_spawns(vec![(
                        vec![spawn_cell],
                        respawn_ms,
                        crate::map::boot::BUNDLE_OCCUPANCY_RETRY_MS,
                        key.clone(),
                        hp,
                    )])
                    .map_err(debug)?;
                let (point, _, live) = runtime.spawn_point_creatures()[0];
                let initial = live.ok_or("initial activation spawn")?;
                // Start with a vacant point so the first credited death is
                // the one belonging to the actor spawned by the owner cycle.
                assert!(runtime.kill_creature_for_test(initial));
                (point, initial)
            };
            owner.drain_monster_melee().await;
            for _ in 0..2 {
                let due = deps
                    .runtime
                    .lock()
                    .await
                    .pending_respawn(point)
                    .map(|timer| timer.due_micros);
                let Some(due) = due else { break };
                let advance = due.saturating_sub(owner.owner_now().get());
                owner.clock_origin -= Duration::from_micros(advance);
                owner.drain_monster_melee().await;
            }
            let target = {
                let mut runtime = deps.runtime.lock().await;
                let live = runtime.spawn_point_creatures()[0]
                    .2
                    .ok_or_else(|| format!("{key} did not respawn through the monster cycle"))?;
                assert_ne!(live, initial, "{key} must get a new actor generation");
                assert_eq!(live.actor_local_generation(), generation);
                assert_eq!(
                    runtime.creature_spawn_cell(live),
                    Some(MovementLocalPosition {
                        x: spawn_cell.0,
                        y: spawn_cell.1,
                        floor: spawn_cell.2,
                    })
                );
                runtime
                    .bind_attacker_lease(
                        actor,
                        session,
                        CharacterLease::new(CharacterId::decode(&id(41)).map_err(debug)?, 2)
                            .map_err(debug)?,
                    )
                    .map_err(debug)?;
                runtime
                    .initialize_first_entry_position(actor)
                    .map_err(debug)?;
                let mut states = owner.states.spell_states.try_lock().map_err(debug)?;
                states
                    .initialize(
                        &runtime,
                        actor,
                        session,
                        crate::spell::cast::CharacterCastFacts {
                            vocation: crate::spell::Vocation::Monk,
                            level: 1_000_000,
                            ..crate::gameplay_transport::actor_spell::tests::FACTS
                        },
                        (3, 7_000_000),
                        owner.owner_now(),
                    )
                    .ok_or("player combat state")?;
                let row = runtime
                    .visible_entities()
                    .creatures
                    .into_iter()
                    .find(|row| row.actor == live)
                    .ok_or("visible Radiant")?;
                EntityRef {
                    identity: live.placement_identity(),
                    generation: row.generation,
                }
            };
            let mut admitted = deps.admitted;
            owner.admit_progression_session(&mut admitted).await;
            assert!(
                owner.progression_binding(session).is_some(),
                "{key} progression admission"
            );
            owner.refresh_quest_session(session, true).await;
            if gut == Some(GutCase::Assigned) {
                let key = CharmKey::new("oteryn:charm.gut").map_err(debug)?;
                let race = reward.race.as_ref().ok_or("pinned Radiant race")?;
                let state = CharacterCharmState {
                    unlocks: [(key.clone(), CharmStage::new(3).map_err(debug)?)].into(),
                    assignments: [(key, BestiaryRaceKey::new(race.key()).map_err(debug)?)].into(),
                };
                let runtime = deps.runtime.lock().await;
                assert!(owner.states.spell_states.lock().await.install_charm_state(
                    &runtime,
                    actor,
                    session,
                    CombatCharmState::new(
                        crate::domain::CharacterId::from_bytes(id(41)).map_err(debug)?,
                        state,
                    ),
                ));
            }
            {
                let runtime = deps.runtime.lock().await;
                let mut attacks = owner.states.attack.try_lock().map_err(debug)?;
                assert_eq!(
                    attacks.set_target(
                        &runtime,
                        Some(&combat_room),
                        actor,
                        session,
                        owner.owner_now(),
                        Some(target),
                        1
                    ),
                    AttackIntentDisposition::Ok
                );
            }
            for _ in 0..64 {
                owner.refresh_attack_weapon(actor, session).await;
                owner.drain_auto_attacks().await;
                if owner
                    .states
                    .attack
                    .lock()
                    .await
                    .kills()
                    .has_session(session)
                {
                    break;
                }
                owner.clock_origin -= Duration::from_secs(3);
            }
            let (facts, target, observed_at) = {
                let attack = owner.states.attack.lock().await;
                let TakeOutcome::Taken(taken) = attack.kills().take(session, 2) else {
                    return Err(format!("{key} did not die to the attack owner").into());
                };
                let entry = taken.entry().ok_or("captured kill")?;
                if gut.is_some() {
                    let captured = entry.row.as_ref().ok_or("captured Radiant reward")?;
                    assert_eq!(
                        &captured.loot_table, expected_table,
                        "the native kill freezes the exact creature-product modifier"
                    );
                }
                let replay = (entry.facts, entry.target, entry.activity_observed_at);
                taken.requeue();
                replay
            };
            let death = facts.death;
            let actual_death = LootPlanDeathKey::new(
                *death.world_id().as_bytes(),
                *death.channel_id().ok_or("Channel death")?.as_bytes(),
                death.scope_ownership_generation().get(),
                death.actor_local_id(),
                death.actor_local_generation(),
            );
            if gut.is_some() {
                assert_eq!(actual_death, draw_key(generation), "paired Gut loot draw");
            }
            let plan = plan_creature_loot(actual_death, loot_ref, expected_table)?;
            assert!(!plan.entries.is_empty(), "{key} exercises loot minting");
            let expected = plan
                .entries
                .iter()
                .map(|entry| {
                    (
                        i64::from(entry.draw_ordinal),
                        entry.purpose_key.clone(),
                        entry.item.family.clone(),
                        entry.item.production_key.clone(),
                        entry.item.revision_ref.clone(),
                        i64::from(entry.quantity),
                    )
                })
                .collect::<Vec<_>>();
            let race = reward.race.as_ref().ok_or("pinned Radiant race")?;
            let mut settled_corpse = None;
            for replay in [false, true] {
                if replay {
                    let mut runtime = deps.runtime.lock().await;
                    let attack = owner.states.attack.try_lock().map_err(debug)?;
                    let spell_states = gut
                        .map(|_| owner.states.spell_states.try_lock().map_err(debug))
                        .transpose()?;
                    record_creature_kill(
                        &mut runtime,
                        KillSink {
                            prey: spell_states.as_deref(),
                            activity: &[],
                            queue: attack.kills(),
                            rewards: native.reward_table(),
                            charms: gut.map(|_| owner.imported_charms),
                        },
                        target,
                        facts.principal,
                        facts.death_at_ms,
                        observed_at,
                    );
                    assert!(
                        attack.kills().has_session(session),
                        "replay reaches the reward owner"
                    );
                }
                for _ in 0..8 {
                    if owner.drain_kill_rewards(session).await == DrainOutcome::Drained {
                        break;
                    }
                    owner.root.maintain_ready_once().await.map_err(debug)?;
                }
                assert!(
                    !owner
                        .states
                        .attack
                        .lock()
                        .await
                        .kills()
                        .has_session(session),
                    "{key} settlement"
                );
                let corpse = {
                    let corpses = deps.runtime.lock().await.visible_corpses();
                    assert_eq!(corpses.len(), 1, "{key} corpse count");
                    assert_eq!(
                        corpses[0].position,
                        MovementLocalPosition {
                            x: spawn_cell.0,
                            y: spawn_cell.1,
                            floor: spawn_cell.2
                        },
                        "{key} corpse remains at the source encounter cell",
                    );
                    assert_eq!(
                        corpses[0].item.production_key,
                        reward
                            .corpse_item
                            .as_ref()
                            .ok_or("pinned corpse")?
                            .production_key
                    );
                    corpses[0].item.item_instance_id
                };
                assert_eq!(
                    *settled_corpse.get_or_insert(corpse),
                    corpse,
                    "{key} corpse replay"
                );
                let actual: Vec<(i64, String, String, String, String, i64)> = sqlx::query_as(
                    "SELECT r.draw_ordinal,r.loot_purpose_key,i.definition_family,i.definition_production_key,i.definition_revision_ref,i.quantity
                     FROM game_item_corpse_container_entries e JOIN game_item_instances i USING(item_instance_id)
                     JOIN game_item_mint_receipts r USING(item_instance_id)
                     WHERE e.parent_item_instance_id=encode($1,'hex')::uuid ORDER BY r.draw_ordinal LIMIT $2")
                    .bind(corpse.as_slice()).bind(i64::try_from(expected.len())? + 1)
                    .fetch_all(&h.pool).await?;
                assert_eq!(actual, expected, "{key} exact pinned corpse loot");
                let (xp_count, xp_awarded, kills): (i64, i64, i64) = sqlx::query_as(
                    "SELECT count(*), COALESCE(sum(experience_awarded),0)::bigint,
                            (SELECT kill_count FROM game_character_bestiary_progress WHERE character_id=encode($1,'hex')::uuid AND race_key=$2)
                     FROM game_character_xp_receipts WHERE character_id=encode($1,'hex')::uuid")
                    .bind(id(41).as_slice()).bind(race.key()).fetch_one(&h.pool).await?;
                assert_eq!((xp_count, kills), (1, 1), "{key} XP and race credit");
                // The durable level-one character receives the existing 100% low-level bonus.
                assert_eq!(xp_awarded, 2 * reward.xp_amount.get(), "{key} native XP");
            }
            let mut expected_carried = BTreeMap::new();
            for (_, _, family, item, revision, quantity) in &expected {
                *expected_carried
                    .entry((family.as_str(), item.as_str(), revision.as_str()))
                    .or_insert(0) += quantity;
            }
            let collected = loot_radiant_corpse(
                &owner,
                admitted,
                &h,
                settled_corpse.ok_or("settled Radiant corpse")?,
                expected.len(),
                &key,
            )
            .await?;
            let carried = collected
                .iter()
                .map(|(family, item, revision, quantity)| {
                    (
                        (family.as_str(), item.as_str(), revision.as_str()),
                        *quantity,
                    )
                })
                .collect::<BTreeMap<_, _>>();
            assert_eq!(
                carried, expected_carried,
                "{key} loot in the character backpack"
            );
            drop(owner);
            drop(authority);
            drop(seal);
            h.cleanup().await?;
            eprintln!(
                "w16summer: {key} settled and replayed in {:.2?}",
                started.elapsed()
            );
        }
        Ok(())
    })
}

fn inquisitor_gut_table(base: &LootTableDefinition) -> TestResult<LootTableDefinition> {
    let mut boosted = base.clone();
    assert_eq!(boosted.entries.len(), 4, "pinned Inquisitor loot entries");
    for entry in &mut boosted.entries {
        let product = match entry.item.production_key.as_str() {
            INQUISITOR_PRODUCT | SHARED_PRODUCT => true,
            INQUISITOR_CONTAINER | INQUISITOR_OTHER => false,
            item => return Err(format!("unexpected Inquisitor loot item: {item}").into()),
        };
        assert_eq!(
            entry.details.creature_product, product,
            "native loot classification for {}",
            entry.item.production_key
        );
        assert_eq!(entry.details.gut_bonus_hundredths, 0, "base table");
        if product {
            entry.details.gut_bonus_hundredths = GUT_STAGE_THREE_HUNDREDTHS;
        }
    }
    Ok(boosted)
}

async fn loot_radiant_corpse(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    mut admitted: AdmittedSession,
    h: &Harness,
    corpse: [u8; 16],
    planned_entries: usize,
    creature: &str,
) -> TestResult<Vec<(String, String, String, i64)>> {
    let (current, _) = super::FreshAdmissionStore::from_root(h.root.clone())
        .current_session_at(admitted.game_session_id)
        .await?;
    admitted.first_entry = FirstEntryOutcome::Positioned;
    admitted.item_fence =
        Some(crate::gameplay_transport::item_fence_of(current).ok_or("loot item fence")?);
    admitted.continuity.selected_capabilities = SelectedCapabilities::select(
        owner.offered_capabilities(),
        &[
            CAPABILITY_ITEM_VIEW_MOVE_V1,
            CAPABILITY_WORLD_SPATIAL_ENTITIES,
            CAPABILITY_QUICK_LOOT_V1,
        ],
    )
    .ok_or("Radiant loot capabilities")?;
    let command = UseCommand {
        game_session_id: admitted.game_session_id,
        command_id: admitted.continuity.next_command_id,
        item_fence: admitted.item_fence,
    };
    let request = QuickLootRequest {
        action: QuickLootAction::Click,
        corpse: Some(corpse),
        category: None,
        recipient: None,
        recipient_id: None,
        fallback_to_main: false,
        filter_mode: None,
        filter_definition_ref: None,
    };
    let command_bytes = encode_quick_loot_request(&request).map_err(debug)?;
    let replies = super::questl2_fixture::wire_sequence(
        owner,
        &mut admitted,
        vec![(command.command_id, COMMAND_TYPE_QUICK_LOOT, command_bytes)],
    )
    .await?;
    let [reply] = replies.as_slice() else {
        return Err("expected one Radiant quick loot result".into());
    };
    let result = decode_quick_loot_result(reply).map_err(debug)?;
    assert_eq!(result.items.len(), planned_entries);
    if result.items.iter().any(|item| !item.accepted) {
        let rejected: Vec<String> = sqlx::query_scalar(
            "SELECT i.definition_production_key
             FROM game_item_corpse_container_entries e JOIN game_item_instances i USING(item_instance_id)
             WHERE e.parent_item_instance_id=encode($1,'hex')::uuid ORDER BY e.placement_ordinal LIMIT $2",
        )
        .bind(corpse.as_slice())
        .bind(i64::try_from(planned_entries)?)
        .fetch_all(&h.pool)
        .await?;
        return Err(format!("{creature}: Quick Loot refused corpse entries {rejected:?}").into());
    }
    assert_eq!(
        owner.quick_loot(admitted, command, request).await,
        Some((CommandStatus::Accepted, result)),
        "retry of the same loot command replays the committed result"
    );
    let remaining: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM game_item_corpse_container_entries
         WHERE parent_item_instance_id=encode($1,'hex')::uuid)",
    )
    .bind(corpse.as_slice())
    .fetch_one(&h.pool)
    .await?;
    assert!(!remaining, "the accepted transfers emptied the corpse");

    Ok(sqlx::query_as(
        "SELECT i.definition_family,i.definition_production_key,i.definition_revision_ref,
                sum(i.quantity)::bigint
         FROM game_item_container_entries e JOIN game_item_instances i USING(item_instance_id)
         JOIN game_item_container_slots s ON s.character_id=e.character_id
             AND s.item_instance_id=e.parent_item_instance_id
         WHERE e.character_id=encode($1,'hex')::uuid AND i.lifecycle=1
         GROUP BY 1,2,3 LIMIT $2",
    )
    .bind(id(41).as_slice())
    .bind(i64::try_from(planned_entries)? + 1)
    .fetch_all(&h.pool)
    .await?)
}
