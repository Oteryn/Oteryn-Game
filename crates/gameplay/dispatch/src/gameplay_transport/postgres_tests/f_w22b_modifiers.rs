use super::fixture::{Harness, debug, id};
use super::kill_reward_e2e_fixtures::scenario_thread;
use super::w22a_loot_fixtures::{self, CASE, Case};
use super::{Dependencies, TestResult, prepare_current_session};
use crate::foundation::runtime_actor_spell_types::{
    OwnerCombatBatch, OwnerCombatChange, OwnerCombatEffect, SpellOccurrenceBinding,
};
use crate::foundation::{
    CharacterId, CharacterLease, CommandId, CommandRef, GameSessionId, MovementLocalPosition,
    WorldId,
};
use crate::gameplay_transport::ComposedFreshAdmission;
use crate::gameplay_transport::connection::{AdmittedSession, FirstEntryOutcome};
use crate::gameplay_transport::kill_reward::{
    AppendOutcome, BEFORE_ORDINARY_KILL_LANE, DrainOutcome, KillSink, TakeOutcome,
    record_batch_kills,
};
use oteryn_gameplay_entities::content_adapters::NativeGameplayRuntimeExt;
use oteryn_gameplay_foundation::scheduled_events::{Schedule, test_clock};
use oteryn_protocol_oteryn as protocol;
use std::sync::Arc;
use tokio::sync::Notify;

#[derive(Clone, Copy)]
enum Scenario {
    Combined,
    Reservation,
    RewardBoss,
    DrawMatrix(u16),
    ReconnectReplay,
    ObsoleteLease,
}

#[test]
fn f_w22b_double_loot_and_duplex_open_three_durable_sets() -> TestResult {
    run_case(
        "f_w22b_double_loot_and_duplex_open_three_durable_sets",
        Scenario::Combined,
    )
}

#[test]
fn f_w22b_duplex_reservation_refusal_retains_the_kill_without_partial_mints() -> TestResult {
    run_case(
        "f_w22b_duplex_reservation_refusal_retains_the_kill_without_partial_mints",
        Scenario::Reservation,
    )
}

#[test]
fn f_w22b_reward_boss_ignores_ordinary_event_rate() -> TestResult {
    run_case(
        "f_w22b_reward_boss_ignores_ordinary_event_rate",
        Scenario::RewardBoss,
    )
}

#[test]
fn f_w22b_draw_order_respects_gut_boss_slot_stamina_event_and_duplex() -> TestResult {
    // Final fourteen hours are ineligible, including minute 840.
    // https://tibia.fandom.com/wiki/Stamina
    let name = "f_w22b_draw_order_respects_gut_boss_slot_stamina_event_and_duplex";
    for minutes in [840, 841] {
        run_case(name, Scenario::DrawMatrix(minutes))?;
    }
    Ok(())
}

#[test]
fn f_w22b_resumed_duplex_kill_replay_preserves_each_mint_and_charge() -> TestResult {
    run_case(
        "f_w22b_resumed_duplex_kill_replay_preserves_each_mint_and_charge",
        Scenario::ReconnectReplay,
    )
}

#[test]
fn f_w22b_obsolete_kill_lease_cannot_mint_extra_loot() -> TestResult {
    run_case(
        "f_w22b_obsolete_kill_lease_cannot_mint_extra_loot",
        Scenario::ObsoleteLease,
    )
}

fn run_case(name: &'static str, case: Scenario) -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    scenario_thread::run_async(async move |admin| {
        let h = Harness::create_with_admission_seed(admin, "w22b_modifiers", true, false).await?;
        let result = exercise(&h, case).await;
        let cleanup = h.cleanup().await;
        result?;
        cleanup?;
        eprintln!("POSTGRES_CASE_COMPLETED {name}");
        Ok(())
    })
}

async fn exercise(h: &Harness, case: Scenario) -> TestResult {
    let wire_attack = matches!(case, Scenario::Combined);
    let boss = matches!(case, Scenario::RewardBoss);
    let stamina = match case {
        Scenario::DrawMatrix(minutes) => Some(minutes),
        _ => None,
    };
    let reservation = matches!(case, Scenario::Reservation);
    let reconnect = matches!(case, Scenario::ReconnectReplay);
    let event = r#"{"events":[{"name":"w22b","startdate":"01/01/2000","enddate":"12/31/2099",
            "ingame":{"lootrate":200}}]}"#;
    let rate = match case {
        Scenario::RewardBoss => 0,
        Scenario::Reservation => 100,
        _ => 200,
    };
    let schedule = Schedule::parse(&event.replace(":200", &format!(":{rate}"))).map_err(debug)?;
    let _clock = test_clock::set(schedule, 946_684_800);

    use super::house_transfer_fixtures::{RecoverySource, prepare_owned_session};
    let recovery = if reconnect {
        let recovery = RecoverySource::start(h).await?;
        prepare_owned_session(h).await?;
        Some(recovery)
    } else {
        prepare_current_session(h).await?;
        None
    };
    let seal = h.recovery.seal_current().map_err(debug)?;
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let world = WorldId::decode(&id(42)).map_err(debug)?;
    use crate::content::native_gameplay::test_support::{
        activated_nested_reward_boss_fixture, activated_with_custom_loot_tables,
    };
    let (controller, pin) = if boss {
        activated_nested_reward_boss_fixture(world)
    } else {
        CASE.set(Some(Case::DuplexOn));
        let loot = w22a_loot_fixtures::table_override()?.ok_or("Duplex table")?;
        let loot = if stamina.is_some() {
            matrix_loot(&loot)?
        } else {
            loot
        };
        let source = wire_attack.then_some(
            include_bytes!(concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/../../../tools/content-schema/native-gameplay/canary-thalom-world.json"
            ))
            .as_slice(),
        );
        activated_with_custom_loot_tables(world, source, Some(&loot))
    };
    let active = controller.active().ok_or("active generation")?;
    let native = active.native_gameplay().ok_or("native gameplay")?;
    let room = pin.qualified_room();
    let (room, channel_pin) = if wire_attack {
        // Domain 17 requires a bundle-backed map. Reuse the movement arena used
        // by the rat-corpse fixture so the kill and ground handle share a frame.
        let map = crate::map::spell_tiles::tests::movement_arena::world();
        let room = room
            .bundle_view(
                map.movement_cells(room.movement_cells()).map_err(debug)?,
                map.frame_binding_digest(world),
                map.map_revision_digest(),
                crate::content::NativeEntryStart {
                    x: 2,
                    y: 11,
                    floor: 7,
                },
            )
            .ok_or("bundle-backed rat room")?;
        let channel_pin = oteryn_gameplay_content::content::channel_content_pin::ChannelContentPin::from_activation(
            world,
            pin.activation_sequence(),
            pin.identity().server_artifact_digest(),
            pin.identity().client_artifact_digest(),
            room.frame_binding().digest(),
            room.map_revision_digest(),
            (2, 11, 7),
        );
        (room, channel_pin)
    } else {
        (room.clone(), pin.into_channel_pin())
    };
    let frame_digest = room.frame_binding().digest();
    let mut deps = Dependencies::with_content(
        channel_pin,
        room.clone(),
        crate::spell::cast::v1_spell_book().map_err(debug)?,
    )?;
    if wire_attack {
        deps.combat_room = Some(room);
    }
    let mut owner = deps.owner(h, &authority);
    owner.active_generation = Some(active);
    if let Some(recovery) = &recovery {
        owner.evidence = &recovery.evidence;
    }
    deps.initialize(&owner).await;
    owner.movement_cells = deps.room.movement_cells().into();
    let session = deps.admitted.game_session_id;
    let current =
        crate::durability::fresh_admission::FreshAdmissionStore::from_root(h.root.clone())
            .current_session_at(session)
            .await?
            .0;
    let fence = crate::gameplay_transport::item_fence_of(current).ok_or("current item fence")?;
    let attacker = CharacterId::decode(fence.character_id.as_bytes()).map_err(debug)?;
    sqlx::query("INSERT INTO game_control_scope_grants VALUES(session_user,encode($1,'hex')::uuid,encode($2,'hex')::uuid,4)")
        .bind(world.as_bytes().as_slice())
        .bind(deps.admitted.channel_id.as_bytes().as_slice())
        .execute(&h.pool)
        .await?;
    sqlx::query("SELECT game_content_record_activation(encode($1,'hex')::uuid,encode($2,'hex')::uuid,1,NULL,$3,$4,$5)")
        .bind(world.as_bytes().as_slice())
        .bind(deps.admitted.channel_id.as_bytes().as_slice())
        .bind(active.identity().server_artifact_digest().as_slice())
        .bind(active.identity().client_artifact_digest().as_slice())
        .bind(frame_digest.as_slice())
        .execute(&h.pool)
        .await?;
    let policy = native
        .policies()
        .policies()
        .iter()
        .find(|policy| policy.definition_key == "oteryn:creature.rat")
        .ok_or("pinned rat")?;
    if wire_attack {
        sqlx::query("INSERT INTO game_character_equipment_state(character_id,revision) VALUES(encode($1,'hex')::uuid,1)")
            .bind(id(41).as_slice()).execute(&h.pool).await?;
    }
    let batch = {
        let mut runtime = owner.runtime.lock().await;
        native
            .install_companion_policies(&mut runtime)
            .map_err(debug)?;
        if wire_attack {
            runtime
                .initialize_pinned_test_position(
                    deps.actor,
                    MovementLocalPosition {
                        x: 2,
                        y: 11,
                        floor: 7,
                    },
                )
                .map_err(debug)?;
        } else {
            runtime
                .initialize_first_entry_position(deps.actor)
                .map_err(debug)?;
        }
        runtime
            .bind_attacker_lease(
                deps.actor,
                session,
                CharacterLease::new(attacker, fence.character_lease_generation).map_err(debug)?,
            )
            .map_err(debug)?;
        let pin = runtime.content_pin().clone();
        let target = runtime
            .realize_native_qualification_spawn(
                pin,
                &policy.definition_key,
                if wire_attack {
                    MovementLocalPosition {
                        x: 1,
                        y: 11,
                        floor: 7,
                    }
                } else {
                    MovementLocalPosition {
                        x: 3,
                        y: 0,
                        floor: 7,
                    }
                },
            )
            .map_err(debug)?
            .actor;
        let now = owner.owner_now();
        OwnerCombatBatch {
            caster: deps.actor,
            attacker,
            current_lease_generation: fence.character_lease_generation,
            command: CommandRef::new(session, CommandId::new(91).map_err(debug)?),
            occurrence: SpellOccurrenceBinding {
                id: "w22b-loot".into(),
                revisions: ["r1"; 5].map(str::to_owned),
            },
            binding: b"w22b-loot".to_vec(),
            anchor: None,
            now_us: Some(now),
            now_ms: now.get() / 1_000,
            effects: vec![OwnerCombatEffect {
                target,
                sub_ordinal: 0,
                change: OwnerCombatChange::Damage {
                    target_atom: runtime.creature_spell_target_atom(target).map_err(debug)?,
                    magnitude: policy.maximum_health,
                },
            }],
            deferred: None,
        }
    };
    let mut admitted = deps.admitted;
    admitted.item_fence = Some(fence);
    admitted.first_entry = FirstEntryOutcome::Positioned;
    if !boss {
        w22a_loot_fixtures::before_kill(&owner, h, deps.actor, session).await?;
    }
    if let Some(minutes) = stamina {
        CASE.set(Some(Case::Gut));
        w22a_loot_fixtures::before_kill(&owner, h, deps.actor, session).await?;
        let runtime = owner.runtime.lock().await;
        owner
            .states
            .spell_states
            .lock()
            .await
            .load_stamina(&runtime, deps.actor, session, minutes);
    }
    if wire_attack {
        let target = batch.effects.first().ok_or("rat attack target")?.target;
        attack_from_wire(&owner, &mut admitted, target).await?;
    } else {
        let mut runtime = owner.runtime.lock().await;
        let staged = runtime.stage_spell_batch(&batch).map_err(debug)?;
        let receipt = runtime.commit_spell_batch(staged).map_err(debug)?;
        assert!(receipt.applied);
        let states = owner.states.spell_states.lock().await;
        let attack = owner.states.attack.try_lock().map_err(debug)?;
        record_batch_kills(
            &mut runtime,
            KillSink {
                prey: Some(&states),
                activity: &[],
                queue: attack.kills(),
                rewards: native.reward_table(),
                charms: Some(&deps.charms),
            },
            &receipt,
            batch.now_ms,
        );
    }

    let matrix = if let Some(minutes) = stamina {
        let attack = owner.states.attack.lock().await;
        let TakeOutcome::Taken(taken) = attack
            .kills()
            .take(session, fence.character_lease_generation)
        else {
            return Err("matrix kill is queued".into());
        };
        let entry = taken.entry().ok_or("matrix kill")?;
        // Supply the frozen slot input at the settlement boundary. Rat content already
        // supplies a Bestiary race, which lets the same death qualify for Gut.
        entry
            .boss_slot_bonuses
            .set(vec![(id(41), 100)])
            .map_err(debug)?;
        if minutes == 840 {
            Some(Vec::new())
        } else {
            Some(expected_matrix(&owner, entry.facts.death)?)
        }
    } else {
        None
    };
    let retained = if reconnect || matches!(case, Scenario::ObsoleteLease) {
        let attack = owner.states.attack.lock().await;
        let TakeOutcome::Taken(taken) = attack
            .kills()
            .take(session, fence.character_lease_generation)
        else {
            return Err("captured lethal settlement".into());
        };
        let entry = taken.entry().ok_or("retained lethal settlement")?.clone();
        if reconnect {
            assert_eq!(
                attack.kills().append(entry.clone()),
                AppendOutcome::Duplicate
            );
        } else {
            taken.finish();
            let mut obsolete = entry.clone();
            obsolete.facts.principal.lease_generation -= 1;
            assert_eq!(attack.kills().append(obsolete), AppendOutcome::Queued);
        }
        Some(entry)
    } else {
        None
    };
    if reservation {
        assert_reservation_retry(&owner, h, session, fence.character_lease_generation).await?;
    }
    if !reconnect {
        let expected = if matches!(case, Scenario::ObsoleteLease) {
            // This pass discards the obsolete head. The ordered take then
            // defers on that removed head before the next pass sees an empty queue.
            DrainOutcome::Deferred
        } else {
            DrainOutcome::Drained
        };
        assert_eq!(owner.drain_kill_rewards(session).await, expected);
    }

    if let Some(entry) = retained {
        if reconnect {
            let lost = drop_loot_reply(&owner, admitted).await?;
            let before = mint_receipts(h).await?;
            assert_eq!(before.len(), 16, "one corpse and fifteen child mints");
            use crate::gameplay_transport::connection::ControlLossResult;
            assert_eq!(
                owner
                    .lose_control_for_cause(lost, std::time::Duration::ZERO, None)
                    .await,
                ControlLossResult::Recorded,
            );
            super::maintain_ready(owner.root).await?;
            let token = RecoverySource::token(7)?;
            let resumed = super::house_transfer_fixtures::resume_same_session(
                &owner,
                session,
                &token,
                10,
                &[10],
            )
            .await?;
            assert_eq!(resumed.game_session_id, session);
            assert_eq!(
                resumed.continuity.connection_generation,
                admitted.continuity.connection_generation + 1
            );
            assert_eq!(
                resumed
                    .item_fence
                    .ok_or("resumed item fence")?
                    .character_lease_generation,
                fence.character_lease_generation
            );
            // Replay the same lethal capture after the first transport disappeared
            // without reading a reply.
            assert_eq!(
                owner.states.attack.lock().await.kills().append(entry),
                AppendOutcome::Queued
            );
            assert_eq!(
                owner.drain_kill_rewards(session).await,
                DrainOutcome::Drained
            );
            assert_eq!(
                mint_receipts(h).await?,
                before,
                "same IDs and transactions across replay"
            );
            let burns: i64 = sqlx::query_scalar(
                "SELECT count(*) FROM game_item_use_records WHERE cause_kind=527",
            )
            .fetch_one(&h.pool)
            .await?;
            assert_eq!(burns, 1);
        } else {
            assert_eq!(
                owner.drain_kill_rewards(session).await,
                DrainOutcome::Drained
            );
            assert!(
                mint_receipts(h).await?.is_empty(),
                "obsolete lease writes no corpse or loot"
            );
            assert!(
                !owner
                    .states
                    .attack
                    .lock()
                    .await
                    .kills()
                    .has_session(session)
            );
            assert_eq!(
                owner.states.attack.lock().await.kills().append(entry),
                AppendOutcome::Queued
            );
            assert_eq!(
                owner.drain_kill_rewards(session).await,
                DrainOutcome::Drained
            );
        }
    }

    if let Some(expected) = matrix {
        let actual: Vec<(i64, String, i64)> = sqlx::query_as(
            "SELECT r.draw_ordinal, i.definition_production_key, i.quantity
             FROM game_item_corpse_container_entries e
             JOIN game_item_instances i USING(item_instance_id)
             JOIN game_item_mint_receipts r USING(item_instance_id)
             ORDER BY e.placement_ordinal LIMIT 49",
        )
        .fetch_all(&h.pool)
        .await?;
        assert_eq!(
            actual, expected,
            "durable draw ordinals, item eligibility, and quantities at stamina {stamina:?}"
        );
    } else if boss {
        // Crystal 201189f8 data/libs/functions/monstertype.lua:12-15 uses the separate
        // boss-loot rate. The ordinary zero-rate event leaves the Reward System eligible.
        // The pinned boss fixture contains a
        // single guaranteed bag with one guaranteed gold child.
        let items: Vec<(String, i64)> = sqlx::query_as(
            "SELECT definition_production_key, quantity FROM game_boss_reward_items ORDER BY item_ordinal LIMIT 3",
        ).fetch_all(&h.pool).await?;
        assert_eq!(
            items,
            vec![
                ("oteryn:item.tibia.i2863".into(), 1),
                ("oteryn:item.tibia.i3031".into(), 1)
            ]
        );
        assert!(corpse_items(h).await?.is_empty());
    } else {
        let items = corpse_items(h).await?;
        // Crystal 201189f8 data/libs/functions/monstertype.lua:4-10,123-124 rolls
        // the table again. Wealth Duplex adds one independent base roll.
        // https://tibia.fandom.com/wiki/Wealth_Duplex
        let sets = if reservation { 2 } else { 3 };
        assert_eq!(items, vec![("oteryn:item.tibia.i3031".into(), 1); sets * 5]);
        if matches!(case, Scenario::Combined) {
            while let Some(payload) = owner.analyser_next(admitted).await {
                eprintln!("W22B_CAPTURE_ANALYSER {payload:?}");
            }
            assert_corpse_wire(&owner, admitted, &items).await?;
        }
    }
    Ok(())
}

fn matrix_loot(bytes: &[u8]) -> TestResult<Vec<u8>> {
    use serde_json::{Value, json};
    let mut manifest: Value = serde_json::from_slice(bytes)?;
    let table = manifest["tables"]
        .as_array_mut()
        .ok_or("loot tables")?
        .iter_mut()
        .find(|row| row["identity"]["key"] == "oteryn:loot.creature.rat")
        .ok_or("rat table")?;
    let entry = |sprite, min, max, ppm| {
        json!({
            "item": {"family":"Item","key":format!("oteryn:item.tibia.i{sprite}"),"revision":"definition-r1"},
            "min_count":min, "max_count":max, "probability_ppm":ppm
        })
    };
    let mut entries = vec![entry(3031, 4, 9, 1_000_000), entry(3051, 1, 1, 1_000_000)];
    entries.extend(vec![entry(5878, 2, 5, 800_000); 12]);
    table["entries"] = Value::Array(entries);
    Ok(serde_json::to_vec(&manifest)?)
}

fn expected_matrix(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    death: crate::foundation::CreatureDeathOccurrenceKey,
) -> TestResult<Vec<(i64, String, i64)>> {
    let row = owner
        .reward_table()
        .row("oteryn:creature.rat")
        .map_err(debug)?;
    let reference = row.loot_table_ref.as_ref().ok_or("rat table reference")?;

    // Crystal 201189f8 data/libs/functions/monstertype.lua:89-109 applies Gut to
    // creature products before the quantity draw. Stage 3 is 12%.
    // https://tibia.fandom.com/wiki/Gut
    let base = [(3051, 1, 1, 1_000_000, 0), (3031, 4, 9, 1_000_000, 0)]
        .into_iter()
        .chain([(5878, 2, 5, 800_000, 1200); 12]);
    // Crystal 201189f8 data/scripts/eventcallbacks/monster/ondroploot_wealth_duplex.lua:62-66
    // rolls the original list with Gut disabled.
    let duplex = [(3031, 4, 9, 1_000_000, 0), (3051, 1, 1, 1_000_000, 0)]
        .into_iter()
        .chain([(5878, 2, 5, 800_000, 0); 12]);
    let mut expected = Vec::new();
    for (ordinal, item) in base.chain(duplex).enumerate() {
        let ordinal = u32::try_from(ordinal)?;
        let (chance, factor) = draw_pair(death, reference, ordinal, 0);
        let (sprite, minimum, maximum, ppm, gut) = item;
        let factored = ppm * factor;
        if chance * 100 < factored + (factored * gut).div_ceil(10_000) {
            let quantity = minimum + (chance / 10) % (maximum - minimum + 1);
            expected.push((
                i64::from(ordinal),
                format!("oteryn:item.tibia.i{sprite}"),
                i64::try_from(quantity)?,
            ));
        }
    }
    // Crystal 201189f8 data/libs/functions/monster.lua:219-221 limits slot bonuses
    // to equipment. Doubling the two passes of a 100% slot gives three bonus
    // passes of the eligible prefix. Only the ring qualifies in this fixture.
    for roll in 1..=3 {
        let (chance, factor) = draw_pair(death, reference, 0, roll);
        if chance * 100 < 1_000_000 * factor {
            expected.push((i64::from(roll) * 28, "oteryn:item.tibia.i3051".into(), 1));
        }
    }
    Ok(expected)
}

// Reproduce the documented Channel death RNG key so the oracle can apply the donor
// formulas directly. Each fixture item fits in one stack.
fn draw_pair(
    death: crate::foundation::CreatureDeathOccurrenceKey,
    reference: &crate::combat::LootDefinitionRef,
    ordinal: u32,
    roll: u8,
) -> (u64, u64) {
    use sha2::{Digest, Sha256};
    let mut seed = Sha256::new();
    seed.update(death.world_id().as_bytes());
    seed.update(
        death
            .channel_id()
            .map_or([0; 16], |channel| *channel.as_bytes()),
    );
    seed.update(death.scope_ownership_generation().get().to_be_bytes());
    seed.update(death.actor_local_id().to_be_bytes());
    seed.update(death.actor_local_generation().to_be_bytes());
    for part in [
        &reference.family,
        &reference.production_key,
        &reference.revision_ref,
    ] {
        seed.update((part.len() as u64).to_be_bytes());
        seed.update(part.as_bytes());
    }
    seed.update(ordinal.to_be_bytes());
    let draw = |kind: u8| {
        let result = seed.clone().chain_update([kind]).finalize();
        u64::from_be_bytes(std::array::from_fn(|index| result[index]))
    };
    (draw(2 * roll) % 1_000_000, 95 + draw(2 * roll + 1) % 11)
}

async fn drop_loot_reply(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    mut admitted: AdmittedSession,
) -> TestResult<AdmittedSession> {
    use crate::gameplay_transport::{
        capabilities::{BUNDLE_WORLD_OFFERED_CAPABILITIES, SelectedCapabilities},
        connection::{ConnectionEnd, IDLE_LIVENESS, serve_admitted},
        tcp_tls::FAIL_FRAME_WRITE,
    };
    use protocol::analyser::{AnalyserFact, STATE_DOMAIN_ACTOR_ANALYSER, decode_analyser_facts};

    fn loot_delta(frame: &[u8]) -> bool {
        protocol::decode_wire_envelope(frame)
            .ok()
            .filter(|envelope| envelope.message_type() == protocol::MessageType::StateDelta)
            .and_then(|envelope| protocol::decode_state_delta(envelope.payload()).ok())
            .filter(|delta| delta.domain_id == STATE_DOMAIN_ACTOR_ANALYSER)
            .and_then(|delta| decode_analyser_facts(delta.payload).ok())
            .is_some_and(|facts| {
                facts
                    .iter()
                    .any(|fact| matches!(fact, AnalyserFact::KillLoot { .. }))
            })
    }

    admitted.continuity.selected_capabilities =
        SelectedCapabilities::select(BUNDLE_WORLD_OFFERED_CAPABILITIES, &[10])
            .ok_or("analyser selection")?;
    owner.states.command_ingress.admit(admitted.game_session_id);
    let (mut server, mut client) = tokio::io::duplex(1 << 20);
    let connection =
        ComposedFreshAdmission::with_fixture_attack_turns(Box::pin(FAIL_FRAME_WRITE.scope(
            loot_delta,
            serve_admitted(&mut server, admitted, owner, IDLE_LIVENESS),
        )));
    let settle = async {
        loop {
            let frame = super::item_look_fixtures::read_frame(&mut client).await?;
            if protocol::decode_wire_envelope(&frame)?.message_type()
                == protocol::MessageType::SnapshotCommit
            {
                break;
            }
        }
        assert_eq!(
            owner.drain_kill_rewards(admitted.game_session_id).await,
            DrainOutcome::Drained
        );
        Ok::<_, Box<dyn std::error::Error>>(())
    };
    let (end, settled) = tokio::time::timeout(std::time::Duration::from_secs(20), async {
        tokio::join!(connection, settle)
    })
    .await?;
    settled?;
    match end {
        ConnectionEnd::AdmittedThenDisconnected(lost) => {
            assert!(
                lost.continuity.analyser_revision > admitted.continuity.analyser_revision + 1,
                "the connection attempted to write the post-settlement loot delta"
            );
            Ok(lost)
        }
        end => Err(format!("expected the loot delta write to disconnect: {end:?}").into()),
    }
}

async fn mint_receipts(h: &Harness) -> TestResult<Vec<(String, String, i64)>> {
    Ok(sqlx::query_as(
        "SELECT item_instance_id::text, transaction_id::text, draw_ordinal
         FROM game_item_mint_receipts ORDER BY loot_purpose_key, draw_ordinal LIMIT 49",
    )
    .fetch_all(&h.pool)
    .await?)
}

async fn corpse_items(h: &Harness) -> TestResult<Vec<(String, i64)>> {
    Ok(sqlx::query_as(
        "SELECT i.definition_production_key, i.quantity
         FROM game_item_corpse_container_entries e JOIN game_item_instances i USING(item_instance_id)
         ORDER BY e.placement_ordinal LIMIT 49",
    )
    .fetch_all(&h.pool)
    .await?)
}

async fn assert_reservation_retry(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    h: &Harness,
    session: GameSessionId,
    generation: u64,
) -> TestResult {
    let death = {
        let attack = owner.states.attack.lock().await;
        let TakeOutcome::Taken(taken) = attack.kills().take(session, generation) else {
            return Err("expected a queued kill".into());
        };
        taken.entry().ok_or("kill entry")?.facts.death
    };
    let barrier = Arc::new((Notify::new(), Notify::new()));
    let drain = BEFORE_ORDINARY_KILL_LANE.scope(barrier.clone(), owner.drain_kill_rewards(session));
    let fill_capacity = async {
        barrier.0.notified().await;
        let attack = owner.states.attack.lock().await;
        let queue = attack.kills();
        let free = crate::combat::COMBAT01_INFLIGHT_LOOT_MINTS_PER_SCOPE_MAX - queue.counts().2;
        assert!(queue.reserve_extra_loot_mints(death, free));
        barrier.1.notify_one();
    };
    let (outcome, ()) = tokio::time::timeout(std::time::Duration::from_secs(15), async {
        tokio::join!(drain, fill_capacity)
    })
    .await?;
    assert_eq!(outcome, DrainOutcome::Deferred);
    {
        let attack = owner.states.attack.lock().await;
        let queue = attack.kills();
        assert!(
            queue.has_session(session),
            "the refusal retains the same kill"
        );
        assert_eq!(queue.counts().2, 0, "requeue releases the reservation");
    }
    let mints: i64 = sqlx::query_scalar("SELECT count(*) FROM game_item_mint_receipts")
        .fetch_one(&h.pool)
        .await?;
    assert_eq!(
        mints, 0,
        "the retry writes neither corpse nor base or extra loot"
    );
    Ok(())
}

async fn attack_from_wire(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    target: crate::foundation::ExactActorRef,
) -> TestResult {
    use crate::gameplay_transport::capabilities::{
        BUNDLE_WORLD_OFFERED_CAPABILITIES, SelectedCapabilities,
    };
    use protocol::attack::{COMMAND_TYPE_ATTACK_TARGET_INTENT, encode_attack_target_intent};
    admitted.continuity.selected_capabilities = SelectedCapabilities::select(
        BUNDLE_WORLD_OFFERED_CAPABILITIES,
        &[4, 6, 10, 12, 14, 15, 17, 18],
    )
    .ok_or("attack, map and containers")?;
    let entity = owner
        .runtime
        .lock()
        .await
        .visible_entities()
        .creatures
        .into_iter()
        .find(|row| row.actor == target)
        .map(|row| protocol::world_spatial_entities::EntityRef {
            identity: row.actor.placement_identity(),
            generation: row.generation,
        })
        .ok_or("visible rat")?;
    ComposedFreshAdmission::with_fixture_attack_turns(super::annihilator_combat::command(
        owner,
        admitted,
        COMMAND_TYPE_ATTACK_TARGET_INTENT,
        encode_attack_target_intent(Some(&entity)).map_err(debug)?,
    ))
    .await?;

    assert_eq!(owner.analyser_snapshot(*admitted).await, Some(false));
    let actor = admitted.runtime_actor.ok_or("attacker")?;
    let session = admitted.game_session_id;
    let start = owner.owner_now().get();
    for turn in 1..=64 {
        let now = oteryn_simulation_determinism::SemanticTimeMicros::from_micros(
            start + turn * 3_000_000,
        );
        owner.refresh_attack_weapon_at(actor, session, now).await;
        owner.drain_auto_attacks_at(now).await;
        if owner
            .states
            .attack
            .lock()
            .await
            .kills()
            .has_session(session)
        {
            return Ok(());
        }
    }
    Err("the client attack did not produce a lethal reward".into())
}

async fn assert_corpse_wire(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    mut admitted: AdmittedSession,
    durable: &[(String, i64)],
) -> TestResult {
    use super::item_look_fixtures::read_frame;
    use crate::gameplay_transport::{
        capabilities::{BUNDLE_WORLD_OFFERED_CAPABILITIES, SelectedCapabilities},
        connection::{IDLE_LIVENESS, serve_admitted},
        tcp_tls::write_frame,
    };
    use protocol::item_view::{STATE_DOMAIN_OPEN_CONTAINER, decode_open_container};
    use protocol::world_object::{
        COMMAND_TYPE_USE_INTENT, UseDisposition, UseIntent, UseTarget, decode_use_result,
        encode_item_use_intent,
    };
    use protocol::world_spatial::STATE_DOMAIN_WORLD_SPATIAL_VISIBILITY;
    use protocol::world_spatial_entities::{
        EntityDetail, decode_world_spatial_entities_snapshot_with_item_handles,
    };

    admitted.continuity.selected_capabilities = SelectedCapabilities::select(
        BUNDLE_WORLD_OFFERED_CAPABILITIES,
        &[4, 6, 10, 12, 14, 15, 17, 18],
    )
    .ok_or("map and containers")?;
    let (mut server, mut client) = tokio::io::duplex(1 << 20);
    let connection = serve_admitted(&mut server, admitted, owner, IDLE_LIVENESS);
    let client = async {
        let index = owner
            .active_generation
            .and_then(|generation| generation.native_gameplay())
            .and_then(|native| native.item_index())
            .ok_or("admitted item index")?;
        let row = owner
            .reward_table()
            .row("oteryn:creature.rat")
            .map_err(debug)?;
        let corpse = row.corpse_item.as_ref().ok_or("rat corpse def")?;
        let definition = index
            .definition_ref(&corpse.family, &corpse.production_key, &corpse.revision_ref)
            .ok_or("corpse definition reference")?;
        let mut handle = None;
        loop {
            let frame = read_frame(&mut client).await?;
            let envelope = protocol::decode_wire_envelope(&frame)?;
            match envelope.message_type() {
                protocol::MessageType::SnapshotChunk => {
                    for domain in protocol::decode_snapshot_chunk(envelope.payload())?.1 {
                        if domain.domain_id == STATE_DOMAIN_WORLD_SPATIAL_VISIBILITY {
                            let spatial = decode_world_spatial_entities_snapshot_with_item_handles(
                                domain.payload,
                            )
                            .map_err(debug)?;
                            handle =
                                spatial
                                    .entities
                                    .iter()
                                    .find_map(|entity| match entity.detail {
                                        EntityDetail::Object {
                                            item_definition_ref,
                                            item_handle,
                                            ..
                                        } if item_definition_ref == definition.get() => item_handle,
                                        _ => None,
                                    });
                        }
                    }
                }
                protocol::MessageType::SnapshotCommit => break,
                _ => {}
            }
        }
        let handle = handle.ok_or("corpse advertised as a live handle")?;
        let payload = encode_item_use_intent(&UseIntent {
            target: UseTarget::Item(handle),
            use_with: None,
            use_with_map_item: None,
            use_with_position: None,
        })
        .map_err(debug)?;
        let command = admitted.continuity.next_command_id;
        let frame = protocol::encode_client_command(
            admitted.continuity.connection_generation,
            &protocol::ClientCommandValue {
                command_id: command,
                command_type: COMMAND_TYPE_USE_INTENT,
                payload: &payload,
            },
        )?;
        write_frame(&mut client, &frame).await?;
        let mut disposition = None;
        let mut checked_view = false;
        while disposition.is_none() || !checked_view {
            let frame = read_frame(&mut client).await?;
            let envelope = protocol::decode_wire_envelope(&frame)?;
            match envelope.message_type() {
                protocol::MessageType::CommandResult => {
                    let result = protocol::decode_command_result(envelope.payload())?;
                    assert_eq!(result.command_id, command);
                    assert_eq!(result.status, protocol::CommandStatus::Accepted);
                    disposition = Some(decode_use_result(result.payload).map_err(debug)?);
                }
                protocol::MessageType::StateDelta => {
                    let delta = protocol::decode_state_delta(envelope.payload())?;
                    if delta.domain_id == STATE_DOMAIN_OPEN_CONTAINER {
                        eprintln!("W22B_CAPTURE_CONTAINER {:?}", delta.payload);
                        let corpse = decode_open_container(delta.payload).map_err(debug)?;
                        assert_eq!(corpse.container_handle, Some(handle));
                        let projected: Vec<_> = corpse
                            .entries
                            .iter()
                            .map(|entry| {
                                let (key, _) = index
                                    .definition_at(entry.item_definition_ref)
                                    .ok_or("item definition")?;
                                Ok((key.to_owned(), i64::from(entry.count.get())))
                            })
                            .collect::<TestResult<_>>()?;
                        assert_eq!(projected, durable);
                        checked_view = true;
                    }
                }
                _ => {}
            }
        }
        assert_eq!(disposition, Some(UseDisposition::Committed));
        Ok(())
    };
    tokio::time::timeout(std::time::Duration::from_secs(15), async {
        tokio::select! {
            result = client => result,
            end = connection => Err(format!("connection ended before corpse open: {end:?}").into()),
        }
    })
    .await?
}
