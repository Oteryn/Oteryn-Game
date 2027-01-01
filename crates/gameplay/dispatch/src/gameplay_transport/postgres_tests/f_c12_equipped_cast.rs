use super::{
    Dependencies, TestResult,
    death_ml_loss_composed_fixtures::{current_fence, production_input_with_source},
    e2e_eqp_wire::{
        Replay, disconnected, publish_loss, read_inventory_snapshot, read_result,
        select_capabilities, send_command, signed_successor,
    },
    fixture::{Harness, debug, id},
    house_transfer_fixtures::RecoverySource,
    item_look_fixtures::seed_main_backpack,
    kill_reward_e2e_fixtures::scenario_thread,
    parameter_spell_fixtures::{exchange, exchange_from},
    prepare_current_session,
};
use crate::bestiary_postgres_harness::{configured_admin, runtime};
use crate::{
    durability::{
        character_build::{
            BuildCause, BuildChangeRequest, BuildOccurrence, DurableBuildState, convert_vocation,
        },
        character_progression::{ExperienceAwardRequest, ExperienceRewardOccurrence},
    },
    foundation::{ChannelContentPin, FoundationProtocolError, WorldId},
    gameplay_transport::{
        ComposedFreshAdmission,
        actor_spell::tests::{FACTS, wound},
        connection::{
            AdmittedSession, FirstEntryOutcome, FreshAdmissionAuthority, IDLE_LIVENESS, UseCommand,
            serve_admitted,
        },
        item_move::{EquipmentMove, EquipmentMoveResult},
        item_view::ItemKey,
        last_position::AdmissionPosition,
    },
};
use oteryn_protocol_oteryn::{CommandStatus, actor_spell as wire, hotkey_equip, item_view};
use std::{num::NonZeroU32, sync::atomic::Ordering, time::Duration};
use tokio::io::AsyncWriteExt;

#[path = "client_e2e/c12.rs"]
mod c12;

const SWORD: &str = "oteryn:item.tibia.i3264";
const HELMET: &str = "oteryn:item.tibia.i3365";
const RESTRICTED: &str = "oteryn:item.tibia.i43876";
const REDUCTION_MS: u64 = 300;
const CAST_TIME: u64 = 1_000_000;

#[test]
fn lost_augmented_cast_reply_replays_after_unequip_without_repeating_healing_or_training()
-> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    scenario_thread::run("equipped-cast", || scenario(false, false))?;
    println!(
        "POSTGRES_CASE_COMPLETED lost_augmented_cast_reply_replays_after_unequip_without_repeating_healing_or_training"
    );
    Ok(())
}

#[test]
fn stacked_critical_and_leech_augment_only_a_legal_spell_target() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    scenario_thread::run("equipped-cast", || scenario(true, false))?;
    println!(
        "POSTGRES_CASE_COMPLETED stacked_critical_and_leech_augment_only_a_legal_spell_target"
    );
    Ok(())
}

fn scenario(combat: bool, client: bool) -> TestResult {
    let admin = configured_admin().ok_or("PostgreSQL admin route")?;
    let rt = runtime()?;
    let h = rt.block_on(Harness::create_with_admission_seed(
        admin,
        "c12_equipped_cast",
        false,
        false,
    ))?;
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        rt.block_on(async {
            tokio::time::timeout(Duration::from_secs(120), exercise(&h, combat, client)).await?
        })
    }));
    rt.block_on(h.cleanup())?;
    result.unwrap_or_else(|panic| std::panic::resume_unwind(panic))
}

async fn exercise(h: &Harness, combat: bool, client: bool) -> TestResult {
    use sha2::{Digest, Sha256};

    prepare_current_session(h).await?;
    let recovery = RecoverySource::start(h).await?;
    let seal = h.recovery.seal_current().map_err(debug)?;
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let world = WorldId::decode(&id(42)).map_err(debug)?;
    let mut input = production_input_with_source(
        "content-1",
        Some(include_bytes!(
            "../../../../../../tools/content-schema/native-gameplay/canary-thalom-world.json"
        )),
    )?;
    let profiles = input.item_profiles.as_mut().ok_or("item profiles")?;
    let mut document: serde_json::Value = serde_json::from_slice(&profiles.bytes)?;
    let records = document["records"].as_array_mut().ok_or("item records")?;
    // Crystal 201189f8 src/creatures/combat/spells.cpp:687-702 applies each
    // matching item's base contribution and adds critical and leech percentages.
    let strike = serde_json::json!([
        {"spell":"energy strike","kind":"base_damage","value":2500},
        {"spell":"energy strike","kind":"critical_hit_chance","value":5000},
        {"spell":"energy strike","kind":"critical_extra_damage","value":2500},
        {"spell":"energy strike","kind":"life_leech","value":3750},
        {"spell":"energy strike","kind":"mana_leech","value":2500}
    ]);
    // Crystal 201189f8 src/creatures/combat/spells.cpp:746-753,776-786
    // accumulates reductions for the named spell, then floors its timer at half.
    for (key, mut augments) in [
        (
            SWORD,
            serde_json::json!([
                {"spell":"light healing","kind":"base_healing","value":100000},
                {"spell":"light healing","kind":"cooldown","value":REDUCTION_MS},
                {"spell":"intense healing","kind":"cooldown","value":100000}
            ]),
        ),
        (
            HELMET,
            serde_json::json!([
                {"spell":"light healing","kind":"cooldown","value":REDUCTION_MS}
            ]),
        ),
        (
            RESTRICTED,
            serde_json::json!([
                {"spell":"light healing","kind":"cooldown","value":100000}
            ]),
        ),
    ] {
        let item = records
            .iter_mut()
            .find(|record| record["production_definition"]["production_key"] == key)
            .ok_or("test item")?;
        if combat && key != RESTRICTED {
            augments
                .as_array_mut()
                .ok_or("augments")?
                .extend(strike.as_array().ok_or("strike augments")?.iter().cloned());
        }
        item["attributes"]["spell_augments"] = augments;
    }
    profiles.bytes = serde_json::to_vec(&document)?;
    profiles.sha256 = Sha256::digest(&profiles.bytes)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    let (controller, pin) =
        crate::content::native_gameplay::test_support::try_activate_input(world, &input)
            .map_err(debug)?;
    let active = controller.active().ok_or("active generation")?;
    let native = active.native_gameplay().ok_or("native gameplay")?;
    let index = native.item_index().ok_or("item index")?;
    let definition = |key| {
        index
            .definition_ref("Item", key, "definition-r1")
            .ok_or("item definition")
    };
    let sword = definition(SWORD)?;
    let helmet = definition(HELMET)?;
    let restricted = definition(RESTRICTED)?;
    let room = pin.qualified_room().clone();
    let cp = ChannelContentPin::from_activation(
        world,
        1,
        pin.identity().server_artifact_digest(),
        pin.identity().client_artifact_digest(),
        room.frame_binding().digest(),
        room.map_revision_digest(),
        (2, 11, -7),
    );
    let mut deps =
        Dependencies::with_content_and_capacity(cp, room.clone(), native.spell_book().clone(), 8)?;
    let caster_facts = crate::spell::cast::CharacterCastFacts {
        level: if combat { 20 } else { FACTS.level },
        ..FACTS
    };
    deps.combat_room = Some(room);
    let mut owner = deps.owner(h, &authority);
    owner.active_generation = Some(active);
    owner.evidence = &recovery.evidence;
    owner
        .states
        .test_owner_time
        .store(CAST_TIME + 1, Ordering::Relaxed);
    let mut admitted = deps.admitted;
    let session = admitted.game_session_id;
    owner.admit_progression_session(&mut admitted).await;
    let fence = current_fence(&owner, session).await?;
    let formula = native.training_formula().ok_or("training formula")?;
    let druid = convert_vocation(formula, &DurableBuildState::default(), "druid").map_err(debug)?;
    h.root
        .commit_character_build(
            &authority,
            &h.node,
            fence,
            BuildChangeRequest {
                occurrence: BuildOccurrence::from_bytes(id(90)).map_err(debug)?,
                cause: BuildCause::VocationChoice,
                before: DurableBuildState::default(),
                after: druid.clone(),
                pruned_stance: None,
            },
            formula,
        )
        .await
        .map_err(debug)?;
    let progression = owner
        .progression_binding(session)
        .ok_or("progression binding")?;
    let experience = progression
        .policy
        .thresholds
        .iter()
        .find(|threshold| threshold.level == caster_facts.level)
        .ok_or("caster level")?
        .minimum_experience;
    h.root
        .commit_character_experience(
            &authority,
            &h.node,
            current_fence(&owner, session).await?,
            ExperienceAwardRequest {
                occurrence: ExperienceRewardOccurrence::from_bytes(id(91)).map_err(debug)?,
                amount: experience,
                context: progression.context.clone(),
                policy_revision: progression.policy_revision.clone(),
                reward_revision: progression.reward_revision.clone(),
                policy: progression.policy.clone(),
            },
        )
        .await
        .map_err(debug)?;
    let fence = current_fence(&owner, session).await?;
    h.root
        .initialize_familiar_group(&authority, &h.node, fence)
        .await
        .map_err(debug)?;
    let current =
        crate::durability::fresh_admission::FreshAdmissionStore::from_root(h.root.clone())
            .current_session_at(session)
            .await?
            .0;
    {
        let mut runtime = deps.runtime.lock().await;
        runtime
            .initialize_first_entry_position(deps.actor)
            .map_err(debug)?;
        runtime
            .bind_attacker_lease(deps.actor, session, current.current_character_lease())
            .map_err(debug)?;
        let mut states = owner.states.spell_states.lock().await;
        assert!(
            states
                .initialize(
                    &runtime,
                    deps.actor,
                    session,
                    caster_facts,
                    (0, 0),
                    owner.owner_now()
                )
                .is_some()
        );
        assert!(states.load_owned_build(&runtime, deps.actor, session, &druid));
        states
            .get_mut(&runtime, deps.actor, session)
            .ok_or("caster")?
            .enable_owned_training(&druid, formula)
            .map_err(debug)?;
        wound(&mut states, deps.actor, session, FACTS.max_health - 50);
    }
    assert!(owner.track_restored(session, deps.actor, &AdmissionPosition::FirstLogin, fence));
    admitted.item_fence = Some(fence.item_fence());
    admitted.first_entry = FirstEntryOutcome::Positioned;
    admitted.continuity.selected_capabilities = select_capabilities()?;
    sqlx::query("INSERT INTO game_character_equipment_state(character_id,revision) VALUES(encode($1,'hex')::uuid,1)")
        .bind(id(41).as_slice()).execute(&h.pool).await?;
    sqlx::query("INSERT INTO game_control_scope_grants VALUES(session_user,encode($1,'hex')::uuid,encode($2,'hex')::uuid,4)")
        .bind(id(42).as_slice()).bind(id(43).as_slice()).execute(&h.pool).await?;
    sqlx::query("SELECT game_content_record_activation(encode($1,'hex')::uuid,encode($2,'hex')::uuid,1,NULL,$3,$4,$5)")
        .bind(id(42).as_slice()).bind(id(43).as_slice())
        .bind(pin.identity().server_artifact_digest().as_slice())
        .bind(pin.identity().client_artifact_digest().as_slice())
        .bind(pin.frame_binding().digest().as_slice()).execute(&h.pool).await?;
    seed_main_backpack(h, &[(SWORD, 1), (HELMET, 1), (RESTRICTED, 1)]).await?;

    if combat {
        let peer =
            super::m25_ahau_push_fixtures::prepare_peer_and_party(h, &owner, &mut admitted).await?;
        admitted.continuity.selected_capabilities = select_capabilities()?;
        sqlx::query("INSERT INTO game_control_field_policy_grants VALUES(session_user,encode($1,'hex')::uuid,'policy-1')")
            .bind(id(42).as_slice()).execute(&h.pool).await?;
        sqlx::query("INSERT INTO game_spell_field_world_policies(world_id,world_policy_revision,world_type,protection_level,in_fight_ms,source_pin,control_role,decision_identity) VALUES(encode($1,'hex')::uuid,'policy-1',2,8,60000,'99902524e052f37574194466c2949c576e4ab269',session_user,'c12-ally-protection')")
            .bind(id(42).as_slice()).execute(&h.pool).await?;
        admitted = move_item(&owner, admitted, sword, Move::Equip).await?;
        owner
            .states
            .test_owner_time
            .store(CAST_TIME + 1_000_001, Ordering::Relaxed);
        admitted = move_item(&owner, admitted, helmet, Move::Equip).await?;
        exercise_combat(&owner, admitted, peer, sword, helmet).await?;
        return Ok(());
    }
    admitted = move_item(&owner, admitted, restricted, Move::Refused).await?;
    admitted = move_item(&owner, admitted, sword, Move::Equip).await?;
    let spell_index = (1..=u32::try_from(deps.spells.source_len())?)
        .filter_map(NonZeroU32::new)
        .find(|index| {
            deps.spells
                .indexed(*index)
                .is_some_and(|spell| spell.name == "Light Healing")
        })
        .ok_or("Light Healing index")?;
    let spell = deps.spells.indexed(spell_index).ok_or("Light Healing")?;
    if client {
        use crate::gameplay_transport::capabilities::SelectedCapabilities;
        use oteryn_protocol_oteryn::presentation::CAPABILITY_PRESENTATION_V1;

        let offered = crate::gameplay_transport::native_cue_offer::offered(
            owner.offered_capabilities(),
            true,
        );
        admitted.continuity.selected_capabilities =
            SelectedCapabilities::select(&offered, &[4, 6, 7, CAPABILITY_PRESENTATION_V1])
                .ok_or("spell and presentation capabilities")?;
        c12::exercise(
            &owner,
            admitted,
            spell_index,
            spell.cooldown_micros / 1000 - REDUCTION_MS,
        )
        .await?;
        assert_eq!(
            owner.save_spell_training(deps.actor, session, true).await,
            crate::gameplay_transport::actor_spell::TrainingSave::Saved
        );
        let durable = h
            .root
            .read_character_build_state(
                &authority,
                crate::domain::CharacterId::from_bytes(id(41)).map_err(debug)?,
            )
            .await
            .map_err(debug)?;
        assert_eq!(durable.magic(), (0, 20));
        return Ok(());
    }
    let command = [(
        wire::COMMAND_TYPE_WORLD_ACTOR_SPELL_CAST_INTENT,
        wire::encode_spell_cast_intent(&wire::SpellCastIntent {
            spell: spell_index,
            target: wire::SpellTarget::None,
            aim_at_target: false,
        }),
    )];
    let ordinal = admitted.continuity.next_command_id;
    let last_applied = admitted.continuity.server_sequence;
    let before = owner
        .observe_vitals(deps.actor, session)
        .await
        .ok_or("initial vitals")?
        .1;
    admitted = cast_without_reading_result(&owner, admitted, &command[0], before.mana - 20).await?;
    let result = [(
        CommandStatus::Accepted,
        wire::encode_spell_cast_result(wire::SpellCastDisposition::Cast),
    )];
    let enhanced = owner
        .observe_vitals(deps.actor, session)
        .await
        .ok_or("enhanced vitals")?
        .1;
    assert_eq!(
        (enhanced.health, enhanced.mana),
        (before.max_health, before.mana - 20)
    );
    assert_cooldown(
        &owner,
        admitted,
        spell,
        CAST_TIME,
        CAST_TIME + spell.cooldown_micros - REDUCTION_MS * 1000,
    )
    .await?;

    // An inventory command on the socket would replace the retained cast result.
    // Change custody through the equipment owner before asking the successor to replay.
    let occupied: Vec<i16> = sqlx::query_scalar(
        "SELECT slot FROM game_character_equipment_slots WHERE item_instance_id=encode($1,'hex')::uuid",
    )
    .bind(id(71).as_slice())
    .fetch_all(&h.pool)
    .await?;
    let [slot] = occupied.as_slice() else {
        return Err("expected exactly one equipped augment sword".into());
    };
    let slot = item_view::wire_slot(u8::try_from(*slot)?).ok_or("sword slot")?;
    assert_eq!(
        owner
            .move_equipment(
                deps.actor,
                UseCommand {
                    game_session_id: session,
                    command_id: ordinal + 100,
                    item_fence: admitted.item_fence,
                },
                EquipmentMove::Unequip {
                    item: ItemKey::Instance(id(71)),
                    from: slot
                },
            )
            .await,
        EquipmentMoveResult::Committed
    );
    publish_loss(&owner, admitted).await?;
    let token = RecoverySource::token(72)?;
    let mut client_view = admitted;
    client_view.continuity.server_sequence = last_applied;
    let (resumed, inventory, recovered) = signed_successor(
        &h.pool,
        &owner,
        client_view,
        (72, &token),
        &Replay {
            ordinal,
            kind: command[0].0,
            payload: &command[0].1,
            target: None,
        },
    )
    .await?;
    assert_eq!(recovered, result[0].1);
    assert!(inventory.equipment.is_empty());
    assert_eq!(
        inventory
            .entries
            .iter()
            .filter(|entry| entry.item_definition_ref == sword)
            .count(),
        1,
        "successor sees the augment sword in the backpack before replay"
    );
    let predecessor_generation = admitted.continuity.connection_generation;
    admitted = resumed;
    assert_eq!(
        owner
            .observe_vitals(deps.actor, session)
            .await
            .ok_or("resumed vitals")?
            .1,
        enhanced
    );

    let (refused, _) = exchange(&owner, &mut admitted, &command, false, false).await?;
    assert_eq!(
        refused,
        [(
            CommandStatus::Accepted,
            wire::encode_spell_cast_result(wire::SpellCastDisposition::CoolingDown)
        )]
    );
    assert_eq!(
        owner
            .observe_vitals(deps.actor, session)
            .await
            .ok_or("refused vitals")?
            .1,
        enhanced
    );
    let stacked_time = CAST_TIME + spell.cooldown_micros + 1_000_000;
    owner
        .states
        .test_owner_time
        .store(stacked_time + 1, Ordering::Relaxed);
    assert_eq!(
        owner
            .move_equipment(
                deps.actor,
                UseCommand {
                    game_session_id: session,
                    command_id: ordinal + 101,
                    item_fence: admitted.item_fence,
                },
                EquipmentMove::Equip {
                    item: ItemKey::Instance(id(71)),
                    to: slot,
                },
            )
            .await,
        EquipmentMoveResult::Committed
    );
    admitted = move_item(&owner, admitted, helmet, Move::Equip).await?;
    assert_cast_refused(
        &owner,
        admitted,
        (predecessor_generation, admitted.continuity.next_command_id),
        &command[0],
        FoundationProtocolError::StaleConnectionGeneration,
    )
    .await?;
    let (stacked, _) = exchange(&owner, &mut admitted, &command, false, false).await?;
    assert_eq!(stacked, result);
    assert_cooldown(
        &owner,
        admitted,
        spell,
        stacked_time,
        stacked_time + spell.cooldown_micros / 2,
    )
    .await?;
    let stacked_vitals = owner
        .observe_vitals(deps.actor, session)
        .await
        .ok_or("stacked vitals")?
        .1;
    assert_eq!(
        (stacked_vitals.health, stacked_vitals.mana),
        (before.max_health, before.mana - 40)
    );

    admitted = move_item(&owner, admitted, sword, Move::Unequip).await?;
    admitted = move_item(&owner, admitted, helmet, Move::Unequip).await?;
    // A newer terminal result replaces the recovered cast in Foundation's replay window.
    assert_cast_refused(
        &owner,
        admitted,
        (admitted.continuity.connection_generation, ordinal),
        &command[0],
        FoundationProtocolError::CommandOutcomeExpired,
    )
    .await?;
    assert_eq!(
        owner
            .observe_vitals(deps.actor, session)
            .await
            .ok_or("replayed vitals")?
            .1,
        stacked_vitals
    );

    // Restore the original wound so the two cast magnitudes can be compared.
    {
        let mut states = owner.states.spell_states.lock().await;
        wound(&mut states, deps.actor, session, before.health);
    }
    let now = stacked_time + spell.cooldown_micros + 1_000_000;
    owner
        .states
        .test_owner_time
        .store(now + 1, Ordering::Relaxed);
    // At level 8 and magic level 0, authored Light Healing adds 8..=11 to the
    // level contribution of 1 (instant-light_healing/dependencies.json).
    let base_heal = u32::try_from(expected_spell_roll(
        &owner,
        admitted,
        admitted.continuity.next_command_id,
        (9, 12),
    )?)?;
    let (base, _) = exchange(&owner, &mut admitted, &command, false, false).await?;
    assert_eq!(base, result);
    let after = owner
        .observe_vitals(deps.actor, session)
        .await
        .ok_or("base vitals")?
        .1;
    assert_eq!(
        (after.health, after.mana),
        (before.health + base_heal, before.mana - 60)
    );
    assert_cooldown(&owner, admitted, spell, now, now + spell.cooldown_micros).await?;
    assert_eq!(
        owner.save_spell_training(deps.actor, session, true).await,
        crate::gameplay_transport::actor_spell::TrainingSave::Saved
    );
    let durable = h
        .root
        .read_character_build_state(
            &authority,
            crate::domain::CharacterId::from_bytes(id(41)).map_err(debug)?,
        )
        .await
        .map_err(debug)?;
    assert_eq!(durable.magic(), (0, 60));
    assert_eq!(owner.write_due_last_positions(true).await, 0);
    let stored = h
        .root
        .read_character_last_position(&authority, &h.node, current_fence(&owner, session).await?)
        .await
        .map_err(debug)?
        .ok_or("saved position")?;
    let vitals = stored.record.vitals.ok_or("saved vitals")?;
    assert_eq!((vitals.health(), vitals.mana()), (after.health, after.mana));
    Ok(())
}

async fn assert_cooldown(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
    spell: &crate::spell::SpellDefinition,
    cast_time: u64,
    deadline: u64,
) -> TestResult {
    let runtime = owner.runtime.lock().await;
    let states = owner.states.spell_states.lock().await;
    let state = states
        .get(
            &runtime,
            admitted.runtime_actor.ok_or("actor")?,
            admitted.game_session_id,
        )
        .ok_or("spell state")?;
    assert_eq!(
        state
            .cooldowns
            .spell_ready_at(&spell.key)
            .map(|time| time.get()),
        Some(deadline)
    );
    for group in &spell.groups {
        assert_eq!(
            state
                .cooldowns
                .group_ready_at(&group.key)
                .map(|time| time.get()),
            Some(cast_time + group.cooldown_micros)
        );
    }
    Ok(())
}

async fn cast_without_reading_result(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
    (kind, payload): &(u32, Vec<u8>),
    paid_mana: u32,
) -> TestResult<AdmittedSession> {
    let (mut server, mut client) = tokio::io::duplex(1 << 20);
    let generation = admitted.continuity.connection_generation;
    let ordinal = admitted.continuity.next_command_id;
    let actor = admitted.runtime_actor.ok_or("caster")?;
    let serving = async {
        let end = serve_admitted(&mut server, admitted, owner, IDLE_LIVENESS).await;
        drop(server);
        disconnected(end, "lost cast result")
    };
    let driving = async {
        read_inventory_snapshot(&mut client, generation).await?;
        send_command(&mut client, generation, ordinal, *kind, payload).await?;
        tokio::time::timeout(Duration::from_secs(15), async {
            loop {
                let (_, vitals) = owner
                    .observe_vitals(actor, admitted.game_session_id)
                    .await
                    .ok_or("caster vitals")?;
                if vitals.mana == paid_mana {
                    return Ok::<_, Box<dyn std::error::Error>>(());
                }
                tokio::task::yield_now().await;
            }
        })
        .await??;
        client.shutdown().await?;
        Ok::<_, Box<dyn std::error::Error>>(())
    };
    let (admitted, ()) = tokio::try_join!(serving, driving)?;
    assert_eq!(admitted.continuity.next_command_id, ordinal + 1);
    Ok(admitted)
}

async fn assert_cast_refused(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
    (generation, ordinal): (u64, u64),
    (kind, payload): &(u32, Vec<u8>),
    expected: FoundationProtocolError,
) -> TestResult {
    let (mut server, mut client) = tokio::io::duplex(1 << 20);
    let serving = async {
        let end = serve_admitted(&mut server, admitted, owner, IDLE_LIVENESS).await;
        drop(server);
        end
    };
    let driving = async {
        read_inventory_snapshot(&mut client, admitted.continuity.connection_generation).await?;
        send_command(&mut client, generation, ordinal, *kind, payload).await?;
        client.shutdown().await?;
        Ok::<_, Box<dyn std::error::Error>>(())
    };
    let (end, sent) = tokio::join!(serving, driving);
    sent?;
    assert!(
        matches!(
            end,
            crate::gameplay_transport::connection::ConnectionEnd::AdmittedThenClosed(
                closed, error,
            ) if error == expected && closed.continuity.next_command_id == admitted.continuity.next_command_id
        ),
        "{end:?}"
    );
    Ok(())
}

enum Move {
    Equip,
    Unequip,
    Refused,
}

async fn move_item(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
    definition: NonZeroU32,
    operation: Move,
) -> TestResult<AdmittedSession> {
    let (mut server, mut client) = tokio::io::duplex(1 << 20);
    let generation = admitted.continuity.connection_generation;
    let ordinal = admitted.continuity.next_command_id;
    let serving = async {
        let end = serve_admitted(&mut server, admitted, owner, IDLE_LIVENESS).await;
        drop(server);
        disconnected(end, "equipment move")
    };
    let driving = async {
        let inventory = read_inventory_snapshot(&mut client, generation).await?;
        let equipped = inventory
            .equipment
            .iter()
            .find(|equipped| equipped.item.item_definition_ref == definition);
        let (kind, payload) = if !matches!(operation, Move::Unequip) {
            assert!(equipped.is_none());
            (
                hotkey_equip::COMMAND_TYPE_HOTKEY_EQUIP,
                hotkey_equip::Request { definition }.encode().to_vec(),
            )
        } else {
            let equipped = equipped.ok_or("expected equipped augment item")?;
            (
                item_view::COMMAND_TYPE_ITEM_MOVE_INTENT,
                item_view::encode_item_move_intent_for(
                    &item_view::ItemMoveIntent {
                        source: equipped.item.handle,
                        destination: item_view::ItemMoveDestination::MainBackpack,
                    },
                    item_view::ItemMoveSelection {
                        equip_drop: true,
                        ..Default::default()
                    },
                )
                .map_err(debug)?,
            )
        };
        send_command(&mut client, generation, ordinal, kind, &payload).await?;
        let reply = read_result(&mut client, generation, ordinal, CommandStatus::Accepted).await?;
        assert_eq!(
            item_view::decode_item_move_result_with_equip_drop(&reply, true).map_err(debug)?,
            match operation {
                Move::Equip | Move::Unequip => item_view::ItemMoveOutcome::Moved,
                Move::Refused => item_view::ItemMoveOutcome::RequirementNotMet,
            }
        );
        client.shutdown().await?;
        Ok::<_, Box<dyn std::error::Error>>(())
    };
    let (admitted, ()) = tokio::try_join!(serving, driving)?;
    Ok(admitted)
}

async fn exercise_combat(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    mut admitted: AdmittedSession,
    peer: AdmittedSession,
    sword: NonZeroU32,
    helmet: NonZeroU32,
) -> TestResult {
    use crate::foundation::MovementLocalPosition;
    use oteryn_protocol_oteryn::{
        attack::AttackIntentDisposition, world_spatial_entities::EntityRef,
    };
    let actor = admitted.runtime_actor.ok_or("caster")?;
    let ally = peer.runtime_actor.ok_or("ally")?;
    let session = admitted.game_session_id;
    let active = owner.active_generation.ok_or("active generation")?;
    let native = active.native_gameplay().ok_or("native gameplay")?;
    let spell = (1..=u32::try_from(owner.spells.source_len())?)
        .filter_map(NonZeroU32::new)
        .find(|index| {
            owner
                .spells
                .indexed(*index)
                .is_some_and(|s| s.name == "Energy Strike")
        })
        .ok_or("Energy Strike")?;
    let cast = |target| {
        [(
            wire::COMMAND_TYPE_WORLD_ACTOR_SPELL_CAST_INTENT,
            wire::encode_spell_cast_intent(&wire::SpellCastIntent {
                spell,
                target,
                aim_at_target: false,
            }),
        )]
    };
    let (target, tile, before_hp, mitigation, energy_resistance) = {
        let mut runtime = owner.runtime.lock().await;
        let ally_ref = runtime
            .visible_entities()
            .players
            .into_iter()
            .find(|player| player.actor == ally)
            .ok_or("visible ally")?;
        let mut attack = owner.states.attack.lock().await;
        use oteryn_protocol_oteryn::{
            attack::FightModes,
            pvp_expert::{ExpertFightModes, ExpertMode},
        };
        assert!(attack.set_expert_modes(
            &runtime,
            actor,
            session,
            ExpertFightModes {
                modes: FightModes {
                    secure: false,
                    ..FightModes::DEFAULT
                },
                expert: ExpertMode::RedFist,
            }
        ));
        assert_eq!(
            attack.set_target(
                &runtime,
                owner.rooms().gate_native_combat_cast(),
                actor,
                session,
                owner.owner_now(),
                Some(EntityRef {
                    identity: ally.placement_identity(),
                    generation: ally_ref.generation
                }),
                admitted.continuity.next_command_id,
            ),
            AttackIntentDisposition::Ok
        );
        drop(attack);
        let mut states = owner.states.spell_states.lock().await;
        states
            .get_mut(&runtime, actor, session)
            .ok_or("caster spell state")?
            .restore_saved_vitals(10, 50);
        drop(states);
        runtime
            .install_companion_policies(native.policies().clone())
            .map_err(debug)?;
        let caster = runtime
            .read_actor_position(actor)
            .map_err(debug)?
            .position();
        let tile = MovementLocalPosition {
            x: caster.x + 1,
            ..caster
        };
        let demon = "oteryn:creature.demon";
        let policy = runtime.companion_policy(demon).map_err(debug)?;
        let max_hp = policy.maximum_health;
        let mitigation = policy.mitigation.ok_or("demon mitigation")?;
        let resistance = policy
            .resistances
            .iter()
            .find(|entry| entry.damage_type == "energy")
            .ok_or("demon energy resistance")?
            .percent;
        runtime
            .realize_activation_spawns(vec![(
                vec![(tile.x, tile.y, tile.floor)],
                60_000,
                5_000,
                demon.into(),
                u64::try_from(max_hp)?,
            )])
            .map_err(debug)?;
        let target = runtime
            .visible_entities()
            .creatures
            .first()
            .ok_or("visible demon")?
            .actor;
        let facts = runtime
            .creature_combat_facts(target, owner.owner_now().get() / 1000)
            .map_err(debug)?;
        (target, tile, facts.health, mitigation, resistance)
    };
    let before = owner
        .observe_vitals(actor, session)
        .await
        .ok_or("starting caster vitals")?
        .1;
    let before_ally = owner
        .observe_vitals(ally, peer.game_session_id)
        .await
        .ok_or("starting ally vitals")?
        .1;
    let (refused, _) = exchange(
        owner,
        &mut admitted,
        &cast(wire::SpellTarget::AttackTarget),
        false,
        false,
    )
    .await?;
    assert_eq!(
        refused,
        [(
            CommandStatus::Accepted,
            wire::encode_spell_cast_result(wire::SpellCastDisposition::TargetIllegal)
        )]
    );
    assert_eq!(
        owner
            .observe_vitals(ally, peer.game_session_id)
            .await
            .ok_or("refused ally vitals")?
            .1,
        before_ally
    );
    assert_eq!(
        owner
            .observe_vitals(actor, session)
            .await
            .ok_or("refused caster vitals")?
            .1,
        before
    );

    let ordinal = admitted.continuity.next_command_id;
    let strike = cast(wire::SpellTarget::Position(wire::SpellTargetPosition {
        x: tile.x,
        y: tile.y,
        floor: tile.floor.abs(),
    }));
    let (reply, _) = exchange(owner, &mut admitted, &strike, false, false).await?;
    assert_eq!(
        reply,
        [(
            CommandStatus::Accepted,
            wire::encode_spell_cast_result(wire::SpellCastDisposition::Cast)
        )]
    );

    // Energy Strike's authored level-20, magic-0 damage bounds are 12..=17.
    // Crystal 201189f8 combat.cpp:2695-2702 adds critical chance/extra before the block.
    let base = expected_spell_roll(owner, admitted, ordinal, (12, 17))?;
    let first = base + base / 4;
    let stacked = first + first / 4;
    // Tibia news 8421 adds 10% intrinsic critical damage to both 25% item bonuses.
    // https://www.tibia.com/news/?subtopic=newsarchive&id=8421
    let critical = stacked * 8 / 5;
    let reduced = (critical as f64
        * (1.0 - mitigation.numerator as f64 / mitigation.denominator as f64 / 100.0))
        .trunc();
    let damage = (reduced
        * (1.0 - energy_resistance.numerator as f64 / energy_resistance.denominator as f64 / 100.0))
        .round() as i64;
    let target_hp = async || -> TestResult<i64> {
        Ok(owner
            .runtime
            .lock()
            .await
            .creature_combat_facts(target, owner.owner_now().get() / 1000)
            .map_err(debug)?
            .health)
    };
    assert_eq!(target_hp().await?, before_hp - damage);
    let paid = owner
        .observe_vitals(actor, session)
        .await
        .ok_or("paid caster vitals")?
        .1;
    // Each target's contribution rounds up separately for both leech skills.
    let dealt = u32::try_from(damage)?;
    assert_eq!(
        (i64::from(paid.health), i64::from(paid.mana)),
        (
            i64::from(before.health) + i64::from((3 * dealt).div_ceil(4)),
            i64::from(before.mana) - 20 + i64::from(dealt.div_ceil(2))
        )
    );

    let (replayed, _) = exchange_from(owner, &mut admitted, &strike, false, false, ordinal).await?;
    assert_eq!(
        replayed,
        [(CommandStatus::DuplicateReplay, reply[0].1.clone())]
    );
    admitted = move_item(owner, admitted, sword, Move::Unequip).await?;
    admitted = move_item(owner, admitted, helmet, Move::Unequip).await?;
    assert_cast_refused(
        owner,
        admitted,
        (admitted.continuity.connection_generation, ordinal),
        &strike[0],
        FoundationProtocolError::CommandOutcomeExpired,
    )
    .await?;
    assert_eq!(target_hp().await?, before_hp - damage);
    assert_eq!(
        owner
            .observe_vitals(actor, session)
            .await
            .ok_or("replayed caster vitals")?
            .1,
        paid
    );
    Ok(())
}

fn expected_spell_roll(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
    command: u64,
    (minimum, maximum): (i64, i64),
) -> TestResult<i64> {
    use crate::gameplay_transport::actor_spell::native_combat_cast::cast_occurrence_bytes;
    use oteryn_simulation_determinism::{
        DecisionOccurrenceId, GameplayDecisionRoot, deterministic_decision_u64,
    };
    let content = owner
        .active_generation
        .and_then(|active| active.native_gameplay())
        .ok_or("native gameplay")?;
    let actor = admitted.runtime_actor.ok_or("caster")?;
    let occurrence = DecisionOccurrenceId::from_bytes(cast_occurrence_bytes(
        actor,
        admitted.game_session_id,
        command,
    ));
    let stream = GameplayDecisionRoot::from_bytes(content.source_digest());
    let ticket =
        deterministic_decision_u64(&stream, occurrence, "spell.cast.draw", 0).map_err(debug)?;
    Ok(crate::spell::uniform_draw(ticket, minimum, maximum))
}
