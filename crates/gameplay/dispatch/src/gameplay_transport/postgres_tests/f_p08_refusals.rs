use super::fixture::{Harness, debug, id, run};
use super::{Dependencies, TestResult, prepare_current_session};
use crate::content::channel_content_pin::ChannelContentPin;
use crate::durability::character_proficiency::ProficiencyDefinitions;
use crate::foundation::MovementLocalPosition;
use crate::gameplay_transport::connection::FreshAdmissionAuthority;
use crate::gameplay_transport::weapon_proficiency::ProductionProficiencyCatalogue;
use crate::map::boot::tests::{floor_items, floor_pins, teleport_bundle};
use oteryn_gameplay_domain::domain::weapon_proficiency::PROFICIENCY_FIRST_MODIFICATION_LEVEL;
use oteryn_protocol_oteryn::{self as protocol, CommandStatus};
use protocol::weapon_proficiency::{
    COMMAND_TYPE_PROFICIENCY_SELECT_PERK, ModificationOperation, ModificationReply,
    ModificationRequest, ModificationResult, SelectPerkReply, SelectPerkRequest, SelectPerkResult,
};
use protocol::weapon_proficiency_receipt as receipt;
use std::sync::Arc;
use tokio::io::{AsyncWriteExt, DuplexStream};

const SWORD: &str = "oteryn:item.tibia.i3264";
const ORB: &str = "oteryn:item.tibia.i53695";

#[test]
fn f_p08_refusals_leave_proficiency_and_catalysts_unchanged() -> TestResult {
    run_case(
        "f_p08_refusals_leave_proficiency_and_catalysts_unchanged",
        Case::Refusals,
    )
}

#[test]
fn f_p08_paid_wire_operations_update_the_durable_and_live_track() -> TestResult {
    run_case(
        "f_p08_paid_wire_operations_update_the_durable_and_live_track",
        Case::PaidOperations,
    )
}

#[test]
fn f_p08_unread_orb_reply_recovers_after_fresh_login_and_burns_once() -> TestResult {
    run_case(
        "f_p08_unread_orb_reply_recovers_after_fresh_login_and_burns_once",
        Case::LostOrbReply,
    )
}

#[test]
fn f_p08_rank_steps_debit_the_reference_dust_curve() -> TestResult {
    run_case(
        "f_p08_rank_steps_debit_the_reference_dust_curve",
        Case::RankCurve,
    )
}

#[derive(Clone, Copy)]
enum Case {
    RankCurve,
    Refusals,
    PaidOperations,
    LostOrbReply,
}

impl Case {
    const fn database_tag(self) -> &'static str {
        match self {
            Self::RankCurve => "p08_rank_curve",
            Self::Refusals => "p08_refusals",
            Self::PaidOperations => "p08_paid_wire",
            Self::LostOrbReply => "p08_lost_orb",
        }
    }
}

#[test]
fn f_p08_bestiary_perk_applies_before_alpha_strike_rounding() -> TestResult {
    use crate::durability::character_proficiency_modification::{
        ProficiencyShapingSource, proficiency_shaping_key,
    };
    use crate::gameplay_transport::weapon_proficiency::{
        ProductionProficiencyShaping, WeaponProficiencyDispatch,
    };
    use oteryn_gameplay_domain::domain::weapon_proficiency::ProficiencyModifiedPerk;

    let catalogue = ProductionProficiencyCatalogue::embedded().ok_or("catalogue")?;
    let weapon = catalogue.resolve_weapon(SWORD).ok_or("sword")?;
    let key = proficiency_shaping_key(&weapon.definition_key).ok_or("shaping key")?;
    let shaping =
        ProductionProficiencyShaping::embedded(Arc::clone(&catalogue)).ok_or("shaping")?;
    let pool = shaping
        .active(&key)
        .and_then(|revision| revision.pool)
        .ok_or("pool")?;
    let index = |identity| -> TestResult<u8> {
        Ok(u8::try_from(
            pool.iter()
                .position(|entry| entry.perk_identity == identity)
                .ok_or("perk")?,
        )?)
    };
    let row = |level, entry_index| ProficiencyModifiedPerk {
        level,
        entry_index,
        shaping_key: key.clone(),
        shaping_revision: "shaping-r2".into(),
        rank: 10,
        pending_offer: None,
    };
    let mut track = catalogue.empty_track(SWORD).ok_or("live sword track")?;
    track.progress = weapon.shape.track_shape().final_progress();
    track.selections[0] = Some(0);
    track.selections[1] = Some(0);
    track.modifications = [
        Some(row(0, index("alpha_strike_damage")?)),
        Some(row(1, index("bestiary_class_damage:10:Human")?)),
    ];
    catalogue
        .refresh_effects(SWORD, &mut track)
        .ok_or("stacked effects")?;
    let mut state = WeaponProficiencyDispatch::default();
    state.install_track(SWORD, track);
    let effects = state.active_attack_effects(SWORD).ok_or("attack effects")?;
    // Crystal 201189f8 src/game/game.cpp:7285 and
    // src/creatures/players/proficiencies/proficiencies.cpp:244-329.
    // 108 + floor(108 * 2.5%) = 110; 110 + floor(110 * 10%) = 121.
    assert_eq!(
        effects.apply_target_percent(108, 96, 100, Some(10), false),
        121
    );
    assert_eq!(
        effects.apply_target_percent(108, 95, 100, Some(10), false),
        110
    );
    assert_eq!(
        effects.apply_target_percent(108, 96, 100, Some(11), false),
        118
    );
    Ok(())
}

fn run_case(name: &'static str, case: Case) -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    std::thread::Builder::new()
        .name(name.into())
        .stack_size(64 << 20)
        .spawn(move || scenario(name, case).map_err(|err| err.to_string()))?
        .join()
        .map_err(|_| "P08 scenario panicked")?
        .map_err(Into::into)
}

#[allow(
    clippy::too_many_lines,
    reason = "keep the admission fixture and wire sequence in one scope"
)]
fn scenario(name: &'static str, case: Case) -> TestResult {
    run(async |admin| {
        let harness =
            Harness::create_with_admission_seed(admin, case.database_tag(), false, false).await?;
        prepare_current_session(&harness).await?;
        let seal = harness.recovery.seal_current().map_err(debug)?;
        let authority = harness
            .root
            .open_character_authority(&seal)
            .await
            .map_err(debug)?;
        let world = crate::foundation::WorldId::decode(&id(42)).map_err(debug)?;
        let (controller, pin) =
            super::death_ml_loss_composed_fixtures::production_generation_with_pin(
                world,
                "content-1",
            )?;
        let generation = controller.active().ok_or("active")?;
        let sword = generation
            .native_gameplay()
            .ok_or("native")?
            .item_index()
            .ok_or("index")?
            .definition_ref("Item", SWORD, "definition-r1")
            .ok_or("item ref")?;
        let room = pin.qualified_room().clone();
        // The production room has no protection zone; the teleport fixture's tile at
        // (5, 1, 8) has the PZ flag (as in `daily_resting`).
        let (bytes, pins) = teleport_bundle();
        let channel = crate::foundation::ChannelId::decode(&id(43)).map_err(debug)?;
        let map = crate::map::boot::boot(&bytes, &floor_pins(pins), world, channel, floor_items)
            .map_err(debug)?;
        let cells = map.movement_cells(room.movement_cells()).map_err(debug)?;
        // Pair the qualified room and runtime with this teleport bundle's frame
        // and map identity, rather than the production room's map pin.
        let frame_digest = map.frame_binding_digest(world);
        let room = room
            .bundle_view(
                cells.clone(),
                frame_digest,
                map.map_revision_digest(),
                crate::content::NativeEntryStart {
                    x: 5,
                    y: 1,
                    floor: 8,
                },
            )
            .ok_or("proficiency bundle room")?;
        // Zone facts must be qualified against the same bundle as the runtime.
        let channel_pin = ChannelContentPin::from_activation(
            world,
            pin.activation_sequence(),
            pin.identity().server_artifact_digest(),
            pin.identity().client_artifact_digest(),
            frame_digest,
            room.map_revision_digest(),
            (5, 1, 8),
        );
        let deps = Dependencies::with_content(
            channel_pin,
            room,
            crate::spell::cast::v1_spell_book().map_err(debug)?,
        )?;
        deps.runtime
            .lock()
            .await
            .initialize_pinned_test_position(
                deps.actor,
                MovementLocalPosition {
                    x: 5,
                    y: 1,
                    floor: 8,
                },
            )
            .map_err(debug)?;
        let catalogue = ProductionProficiencyCatalogue::embedded().ok_or("catalogue")?;
        let track_shape = catalogue
            .resolve_weapon(SWORD)
            .ok_or("sword definition")?
            .shape
            .track_shape();
        let mut owner = deps.owner(&harness, &authority);
        owner.movement_cells = (&cells).into();
        owner.rooms = crate::gameplay_transport::SeamRooms::new(None, Some(&deps.room));
        owner.active_generation = Some(generation);
        owner.proficiency_catalogue = Some(Arc::clone(&catalogue));
        deps.initialize(&owner).await;
        let actor = deps.actor;
        let session = deps.admitted.game_session_id;
        let mut admitted = deps.admitted;
        owner.admit_progression_session(&mut admitted).await;

        sqlx::query("INSERT INTO game_control_scope_grants VALUES(session_user,encode($1,'hex')::uuid,encode($2,'hex')::uuid,4)").bind(id(42).as_slice()).bind(id(43).as_slice()).execute(&harness.pool).await?;
        sqlx::query("SELECT game_content_record_activation(encode($1,'hex')::uuid,encode($2,'hex')::uuid,1,NULL,$3,$4,$5)").bind(id(42).as_slice()).bind(id(43).as_slice()).bind(generation.identity().server_artifact_digest().as_slice()).bind(generation.identity().client_artifact_digest().as_slice()).bind(frame_digest.as_slice()).execute(&harness.pool).await?;

        // Place the paid-operation scenario one ordinary rat kill below the threshold.
        // The other scenarios begin at an unlocked track to isolate their own behavior.
        let progress = (1..=track_shape.final_progress())
            .find(|progress| track_shape.level(*progress) >= PROFICIENCY_FIRST_MODIFICATION_LEVEL)
            .ok_or("first modification level")?;
        let fight = matches!(case, Case::PaidOperations);
        let initial_progress = if fight { progress - 30 } else { progress };
        {
            let mut states = owner.states.proficiencies.lock().map_err(|_| "states")?;
            let state = states.entry(session).or_default();
            state.install_track(SWORD, catalogue.empty_track(SWORD).ok_or("sword track")?);
            let kill = crate::gameplay_transport::weapon_proficiency::KillDispatch {
                death_occurrence: id(181),
                death_at_ms: 100,
                creature_is_summon: false,
                points: Some(initial_progress),
                contributor:
                    oteryn_gameplay_domain::domain::weapon_proficiency::ProficiencyKillContributor {
                        character_in_channel: true,
                        last_damage_at_ms: 100,
                        equipped_weapon_item_key: Some(SWORD),
                        weapon_has_promoted_proficiency: true,
                    },
            };
            assert_eq!(state.dispatch_kill(kill), Some(initial_progress));
            assert_eq!(state.dispatch_kill(kill), None);
            assert_eq!(
                state.track(SWORD).ok_or("trained track")?.progress,
                initial_progress
            );
        }
        assert_eq!(
            owner.save_weapon_proficiency(actor, session, true).await,
            crate::gameplay_transport::actor_spell::TrainingSave::Saved
        );
        let in_zone = {
            let mut runtime = deps.runtime.lock().await;
            crate::gameplay_transport::actor_spell::qualified_protection_zone(
                &mut runtime,
                owner.movement_cells(),
                actor,
            ) == Some(true)
        };
        sqlx::query("INSERT INTO game_character_equipment_state(character_id,revision) VALUES(encode($1,'hex')::uuid,1)").bind(id(41).as_slice()).execute(&harness.pool).await?;
        assert!(in_zone);
        let mut inventory = harness.pool.begin().await?;
        sqlx::query("SET LOCAL session_replication_role=replica")
            .execute(&mut *inventory)
            .await?;
        sqlx::query(
            "DELETE FROM game_item_container_entries WHERE character_id=encode($1,'hex')::uuid",
        )
        .bind(id(41).as_slice())
        .execute(&mut *inventory)
        .await?;
        sqlx::query(
            "DELETE FROM game_item_container_slots WHERE character_id=encode($1,'hex')::uuid",
        )
        .bind(id(41).as_slice())
        .execute(&mut *inventory)
        .await?;
        inventory.commit().await?;
        super::item_look_fixtures::seed_character_backpack(&harness, 41, 170, &[(ORB, 2)]).await?;
        let starting_dust = match case {
            Case::Refusals => 100,
            Case::RankCurve => 4600,
            _ => 1000,
        };
        seed_dust(&harness, starting_dust).await?;
        let fence = owner
            .current_quest_fence(session)
            .await
            .map_err(|_| "fence")?
            .ok_or("fence")?
            .item_fence();

        deps.runtime
            .lock()
            .await
            .bind_attacker_lease(
                actor,
                session,
                crate::foundation::CharacterLease::new(
                    crate::foundation::CharacterId::decode(fence.character_id.as_bytes())
                        .map_err(debug)?,
                    fence.character_lease_generation,
                )
                .map_err(debug)?,
            )
            .map_err(debug)?;
        if fight {
            let native = generation
                .native_gameplay()
                .ok_or("native combat content")?;
            earn_rat_proficiency(&owner, admitted, native, progress).await?;
        }
        let mut admitted = super::weapon_proficiency_state_fixtures::admission(admitted, fence)?;
        let lost_reply = matches!(case, Case::LostOrbReply);
        if lost_reply {
            let gameplay = owner
                .current_quest_fence(session)
                .await
                .map_err(debug)?
                .ok_or("current actor fence")?;
            assert!(owner.track_restored(
                session,
                actor,
                &crate::gameplay_transport::last_position::AdmissionPosition::FirstLogin,
                gameplay,
            ));
            use crate::gameplay_transport::capabilities::{
                BUNDLE_WORLD_OFFERED_CAPABILITIES, SelectedCapabilities,
            };
            admitted.continuity.selected_capabilities = SelectedCapabilities::select(
                BUNDLE_WORLD_OFFERED_CAPABILITIES,
                &[
                    4,
                    6,
                    12,
                    14,
                    195,
                    448,
                    receipt::CAPABILITY_WEAPON_PROFICIENCY_RECEIPT_V1,
                ],
            )
            .ok_or("receipt capability")?;
        }
        let persisted = || {
            sqlx::query_as::<_, (i64, Vec<Option<i16>>, Option<i16>)>(
                "SELECT p.progress, p.selections, m.rank FROM game_character_proficiency p
                 LEFT JOIN game_character_proficiency_modifications m USING (character_id, item_key)
                 WHERE p.item_key=$1",
            )
            .bind(SWORD)
            .fetch_one(&harness.pool)
        };
        let reset_cap = || -> TestResult {
            owner
                .states
                .proficiencies
                .lock()
                .map_err(debug)?
                .get_mut(&session)
                .ok_or("live track")?
                .modification_cap = Default::default();
            Ok(())
        };
        let generation = admitted.continuity.connection_generation;
        let revision = || async {
            sqlx::query_scalar::<_, String>(
                "SELECT committed_character_revision::text FROM game_character_proficiency WHERE item_key=$1",
            ).bind(SWORD).fetch_one(&harness.pool).await.map_err(debug)?.parse::<u64>().map_err(debug)
        };
        let snapshot =
            || {
                sqlx::query_as::<_, (String, i64, i64, i64, i64)>(
                "SELECT p.committed_character_revision::text, p.progress, d.balance, i.quantity,
                        (SELECT count(*) FROM game_character_proficiency_modification_lines)
                 FROM game_character_proficiency p
                 JOIN game_character_forge_dust d USING (character_id)
                 CROSS JOIN game_item_instances i
                 WHERE p.item_key=$1 AND i.definition_production_key=$2",
            ).bind(SWORD).bind(ORB).fetch_one(&harness.pool)
            };
        let mut lost_request = None;
        let mut lost_reply_bytes = None;
        assert!(
            super::proficiency_select_perk_fixtures::connection(&owner, admitted, async |client| {
                let (status, bytes) = send(
                    client,
                    generation,
                    1,
                    COMMAND_TYPE_PROFICIENCY_SELECT_PERK,
                    &SelectPerkRequest {
                        definition: sword,
                        level: 0,
                        perk: Some(0),
                    }
                    .encode(),
                )
                .await?;
                assert_eq!(status, CommandStatus::Accepted);
                assert_eq!(
                    SelectPerkReply::decode(&bytes)
                        .ok_or("select reply")?
                        .result,
                    SelectPerkResult::Accepted
                );
                let before = snapshot().await?;
                assert_eq!(
                    (before.1, before.2, before.3, before.4),
                    (i64::from(progress), starting_dust, 2, 0)
                );
                if matches!(case, Case::RankCurve) {
                    // TibiaMonk perk shaping, Refine table:
                    // https://www.tibiamonk.com/en/info/perk-shaping
                    let steps = [125, 200, 275, 350, 425, 500, 575, 650, 725, 800];
                    seed_alpha_draw(&harness, &owner, &catalogue, admitted).await?;
                    let mut expected_balance = starting_dust;
                    for (rank, cost) in std::iter::once(250).chain(steps).enumerate() {
                        if rank == 10 {
                            // The maximum wallet is 4600, below the complete 4875-dust bill.
                            super::item_forge_fixtures::support::gain_dust(&harness, admitted, 300)
                                .await?;
                            expected_balance += 300;
                        }
                        reset_cap()?;
                        let operation = if rank == 0 {
                            ModificationOperation::Modify { level: 0 }
                        } else {
                            ModificationOperation::RankUp
                        };
                        let request = ModificationRequest {
                            definition: sword,
                            slot: 1,
                            operation,
                            expected_revision: revision().await?,
                        };
                        let (status, bytes) = send(
                            client,
                            generation,
                            u64::try_from(rank)? + 2,
                            operation.command_type(),
                            &request.encode(),
                        )
                        .await?;
                        assert_eq!(status, CommandStatus::Accepted);
                        let reply = ModificationReply::decode(&bytes).ok_or("rank step reply")?;
                        assert_eq!(reply.result, ModificationResult::Accepted);
                        assert_eq!(reply.slot.map(|slot| slot.rank), Some(u8::try_from(rank)?));
                        expected_balance -= cost;
                        let row = snapshot().await?;
                        assert_eq!(
                            (row.2, row.3, row.4),
                            (expected_balance, 2, i64::try_from(rank)? + 1)
                        );
                        assert_eq!(persisted().await?.2, Some(i16::try_from(rank)?));
                        // Crystal 201189f8 src/creatures/players/proficiencies/proficiencies.hpp:78-85
                        // and proficiencies.cpp:244-329 give Alpha Strike 2% + 0.8% per rank.
                        let states = owner.states.proficiencies.lock().map_err(debug)?;
                        let state = states.get(&session).ok_or("live track")?;
                        assert_eq!(reply.slot.ok_or("alpha slot")?.entry_index, 0);
                        assert_eq!(
                            state.dispatch_attack(SWORD, 1000, 96, 100),
                            1020 + 8 * i64::try_from(rank)?
                        );
                        assert_eq!(state.dispatch_attack(SWORD, 1000, 95, 100), 1000);
                    }
                    return Ok(());
                }
                if !matches!(case, Case::Refusals) {
                    seed_alpha_draw(&harness, &owner, &catalogue, admitted).await?;
                    let mut command = 2;
                    let mut offer = None;
                    let mut expected_entry = None;
                    for (operation, rank, dust, orbs) in [
                        (ModificationOperation::Modify { level: 0 }, Some(0), 750, 2),
                        (ModificationOperation::RankUp, Some(1), 625, 2),
                        (ModificationOperation::ReshapeOffer, Some(1), 375, 2),
                        (
                            ModificationOperation::ReshapeChoose { choice: Some(1) },
                            Some(1),
                            375,
                            2,
                        ),
                        (ModificationOperation::OrbRank, Some(10), 375, 1),
                        (ModificationOperation::Clear, None, 375, 1),
                    ] {
                        reset_cap()?;
                        let request = ModificationRequest {
                            definition: sword,
                            slot: 1,
                            operation,
                            expected_revision: revision().await?,
                        };
                        if lost_reply && operation == ModificationOperation::OrbRank {
                            write_command(
                                client,
                                generation,
                                command,
                                operation.command_type(),
                                &request.encode(),
                            )
                            .await?;
                            tokio::time::timeout(std::time::Duration::from_secs(3), async {
                                loop {
                                    let row = snapshot().await?;
                                    if row.4 == i64::try_from(command)? - 1 {
                                        assert_eq!((row.2, row.3), (dust, orbs));
                                        break TestResult::Ok(());
                                    }
                                }
                            })
                            .await??;
                            let entry_index = expected_entry.ok_or("chosen entry")?;
                            lost_reply_bytes = Some(
                                ModificationReply {
                                    result: ModificationResult::Accepted,
                                    slot: Some(protocol::weapon_proficiency::ModifiedSlot {
                                        level: 0,
                                        entry_index,
                                        rank: 10,
                                        pending_offer: None,
                                    }),
                                }
                                .encode(),
                            );
                            lost_request = Some((command, request));
                            // Leave the committed reply unread and close this stream.
                            return Ok(());
                        }
                        let (status, bytes) = send(
                            client,
                            generation,
                            command,
                            operation.command_type(),
                            &request.encode(),
                        )
                        .await?;
                        assert_eq!(status, CommandStatus::Accepted);
                        let reply = ModificationReply::decode(&bytes).ok_or("modify reply")?;
                        assert_eq!(reply.result, ModificationResult::Accepted);
                        assert_eq!(reply.slot.map(|slot| slot.rank), rank);
                        if let Some(slot) = reply.slot {
                            match operation {
                                ModificationOperation::Modify { .. } => {
                                    expected_entry = Some(slot.entry_index)
                                }
                                ModificationOperation::ReshapeOffer => {
                                    offer = slot.pending_offer;
                                    assert!(offer.is_some());
                                }
                                ModificationOperation::ReshapeChoose { .. } => {
                                    expected_entry = Some(offer.ok_or("rolled offer")?[1]);
                                }
                                _ => {}
                            }
                            assert_eq!(Some(slot.entry_index), expected_entry);
                            assert_eq!(
                                slot.pending_offer.is_some(),
                                operation == ModificationOperation::ReshapeOffer
                            );
                        }
                        if operation == ModificationOperation::OrbRank {
                            assert_eq!(
                                send(
                                    client,
                                    generation,
                                    command,
                                    operation.command_type(),
                                    &request.encode()
                                )
                                .await?,
                                (CommandStatus::DuplicateReplay, bytes),
                            );
                        }
                        let row = snapshot().await?;
                        assert_eq!(
                            (row.1, row.2, row.3, row.4),
                            (i64::from(progress), dust, orbs, i64::try_from(command)? - 1)
                        );
                        let (stored_progress, selections, stored_rank) = persisted().await?;
                        assert_eq!(stored_progress, i64::from(progress));
                        assert_eq!(selections.first(), Some(&Some(0)));
                        assert_eq!(stored_rank, rank.map(i16::from));
                        let states = owner.states.proficiencies.lock().map_err(debug)?;
                        let state = states.get(&session).ok_or("live proficiency")?;
                        let track = state.track(SWORD).ok_or("live track")?;
                        if let ModificationOperation::Modify { .. }
                        | ModificationOperation::RankUp = operation
                        {
                            assert_eq!(
                                state.dispatch_attack(SWORD, 1000, 96, 100),
                                1020 + 8 * i64::from(rank.ok_or("alpha rank")?)
                            );
                        }
                        assert_eq!(track.progress, progress);
                        assert_eq!(track.modifications[0].as_ref().map(|row| row.rank), rank);
                        command += 1;
                    }
                    return Ok(());
                }
                let expected_revision = revision().await?;
                let modify = ModificationOperation::Modify { level: 0 };
                let choose = ModificationOperation::ReshapeChoose { choice: Some(2) };
                let encode = |operation| {
                    ModificationRequest {
                        definition: sword,
                        slot: 1,
                        operation,
                        expected_revision,
                    }
                    .encode()
                };
                let malformed = encode(ModificationOperation::RankUp);
                assert_eq!(
                    send(client, generation, 2, modify.command_type(), &malformed).await?,
                    (CommandStatus::Rejected, Vec::new()),
                );
                assert_eq!(snapshot().await?, before);
                let invalid_choice = ModificationOperation::ReshapeChoose { choice: Some(4) };
                assert_eq!(
                    send(
                        client,
                        generation,
                        3,
                        invalid_choice.command_type(),
                        &encode(invalid_choice)
                    )
                    .await?,
                    (CommandStatus::Rejected, Vec::new()),
                );
                assert_eq!(snapshot().await?, before);
                for (command, operation, refusal) in [
                    (4, modify, ModificationResult::InsufficientDust),
                    (5, choose, ModificationResult::NoOffer),
                    (6, modify, ModificationResult::RateLimited),
                ] {
                    if refusal == ModificationResult::RateLimited {
                        let mut states = owner.states.proficiencies.lock().map_err(debug)?;
                        let cap = &mut states
                            .get_mut(&session)
                            .ok_or("live track")?
                            .modification_cap;
                        *cap = Default::default();
                        // Reserve both places at a timestamp that cannot expire during the SQL round trip.
                        assert!(cap.charge(u64::MAX));
                        assert!(cap.charge(u64::MAX));
                    } else {
                        reset_cap()?;
                    }
                    let (status, bytes) = send(
                        client,
                        generation,
                        command,
                        operation.command_type(),
                        &encode(operation),
                    )
                    .await?;
                    assert_eq!(status, CommandStatus::Accepted);
                    let reply = ModificationReply::decode(&bytes).ok_or("refusal reply")?;
                    assert_eq!((reply.result, reply.slot), (refusal, None));
                    assert_eq!(snapshot().await?, before);
                }
                Ok(())
            })
            .await?
        );
        if let Some((command_id, request)) = lost_request {
            let before = snapshot().await?;
            let mut successor = admitted;
            let original_command = crate::gameplay_transport::connection::UseCommand {
                game_session_id: session,
                command_id,
                item_fence: Some(fence),
            };
            let stale_command = crate::gameplay_transport::connection::UseCommand {
                command_id: command_id + 1,
                ..original_command
            };
            // Give the stale execution its own process-local writer queue so
            // parking it cannot also block the current owner's logout checkpoint.
            let mut stale_owner = deps.owner(&harness, &authority);
            stale_owner.states = Arc::clone(&owner.states);
            stale_owner.active_generation = owner.active_generation;
            stale_owner.proficiency_catalogue = Some(Arc::clone(&catalogue));
            reset_cap()?;
            let writer = stale_owner
                .revision_sequencer
                .acquire(fence.character_id)
                .await;
            let stale = stale_owner.weapon_proficiency_modify(
                actor,
                stale_command,
                ModificationRequest {
                    operation: ModificationOperation::Clear,
                    expected_revision: revision().await?,
                    ..request
                },
            );
            let wait_for_reservation = async {
                loop {
                    let reserved = owner
                        .states
                        .proficiencies
                        .lock()
                        .map_err(debug)?
                        .get(&session)
                        .ok_or("old live track")?
                        .modification_cap
                        != Default::default();
                    if reserved {
                        return TestResult::Ok(());
                    }
                    tokio::task::yield_now().await;
                }
            };
            let mut stale = std::pin::pin!(stale);
            tokio::time::timeout(std::time::Duration::from_secs(3), async {
                tokio::select! {
                    biased;
                    result = stale.as_mut() => Err(format!("old mutation completed before the writer was released: {result:?}").into()),
                    result = wait_for_reservation => result,
                }
            }).await??;
            let reconnect = async {
                // The reserved mutation still reads the shaping secret before it
                // waits on the Character writer. Let that database pass return.
                let ready = harness.root.issue_ready_semantic_pass().await?;
                ready.run(|_, _| Box::pin(async { Ok(()) })).await?;
                let result = super::item_forge_fixtures::recovery::fresh_login(
                    &harness,
                    &owner,
                    &deps,
                    &mut successor,
                )
                .await;
                drop(writer);
                result
            };
            let (reconnected, stale_reply) =
                tokio::time::timeout(std::time::Duration::from_secs(10), async {
                    tokio::join!(reconnect, stale.as_mut())
                })
                .await?;
            reconnected?;
            assert!(
                stale_reply.is_none(),
                "the parked old mutation must lose its session fence"
            );
            assert_ne!(successor.game_session_id, session);
            let key = receipt::Request {
                actor_placement: actor.placement_identity(),
                original_session: session,
                original_command_id: std::num::NonZeroU64::new(command_id).ok_or("orb command")?,
                submission: receipt::Submission::Modify,
            };
            let expected_bytes = [vec![2], lost_reply_bytes.ok_or("orb reply")?].concat();
            assert!(
                super::proficiency_select_perk_fixtures::connection(
                    &owner,
                    successor,
                    async |client| {
                        let generation = successor.continuity.connection_generation;
                        for (expected_status, id) in [
                            (CommandStatus::Accepted, 1),
                            (CommandStatus::DuplicateReplay, 1),
                        ] {
                            assert_eq!(
                                send(
                                    client,
                                    generation,
                                    id,
                                    receipt::COMMAND_TYPE_WEAPON_PROFICIENCY_RECEIPT,
                                    &key.encode()
                                )
                                .await?,
                                (expected_status, expected_bytes.clone()),
                            );
                        }
                        Ok(())
                    }
                )
                .await?
            );
            assert!(
                owner
                    .weapon_proficiency_receipt_query(admitted, key)
                    .await
                    .is_none()
            );
            assert_eq!(snapshot().await?, before);
            assert_eq!(persisted().await?.2, Some(10));
            let (burns, rank_writes): (i64, i64) = sqlx::query_as(
                "SELECT (SELECT count(*) FROM game_item_use_records WHERE cause_kind=495),
                        (SELECT count(*) FROM game_character_proficiency_modification_lines
                         WHERE operation='ORB_RANK' AND orbs_spent=1 AND rank_after=10)",
            )
            .fetch_one(&harness.pool)
            .await?;
            assert_eq!((burns, rank_writes), (1, 1));
        }
        drop(owner);
        drop(authority);
        drop(seal);
        harness.cleanup().await?;
        eprintln!("POSTGRES_CASE_COMPLETED {name}");
        Ok(())
    })
}

async fn earn_rat_proficiency(
    owner: &crate::gameplay_transport::ComposedFreshAdmission<'_, '_, '_>,
    admitted: crate::gameplay_transport::connection::AdmittedSession,
    native: &crate::content::native_gameplay::NativeGameplayState,
    expected_progress: u32,
) -> TestResult {
    use crate::foundation::{CommandId, CommandRef, OwnerDamageCommand};
    use crate::gameplay_transport::kill_reward::{DrainOutcome, KillSink, record_creature_kill};
    use oteryn_gameplay_entities::content_adapters::NativeGameplayRuntimeExt;

    let actor = admitted.runtime_actor.ok_or("combat actor")?;
    let session = admitted.game_session_id;
    let queue = owner.states.attack.lock().await.kills().clone();
    queue.proficiency_equipment(actor, session, 1, Some(SWORD));
    let fence = owner
        .current_quest_fence(session)
        .await
        .map_err(debug)?
        .ok_or("combat fence")?;
    {
        let mut runtime = owner.runtime.lock().await;
        native
            .install_companion_policies(&mut runtime)
            .map_err(debug)?;
        let pin = runtime.content_pin().clone();
        let rat = "oteryn:creature.rat";
        let target = runtime
            .realize_native_qualification_spawn(
                pin,
                rat,
                MovementLocalPosition {
                    x: 4,
                    y: 1,
                    floor: 8,
                },
            )
            .map_err(debug)?;
        let observed_at = owner.owner_now();
        let hit_at = observed_at.get() / 1000;
        runtime
            .borrow_exact_actor_commit_at(hit_at)
            .commit_damage_for_bound_attacker(
                target.actor,
                actor,
                CommandRef::new(session, CommandId::new(900).map_err(debug)?),
                0,
                OwnerDamageCommand {
                    target: rat.as_bytes(),
                    occurrence: b"p08-rat-hit",
                    binding: b"p08-rat-hit",
                    damage: target.health,
                },
            )
            .map_err(debug)?;
        record_creature_kill(
            &mut runtime,
            KillSink {
                prey: None,
                activity: &[],
                queue: &queue,
                rewards: native.reward_table(),
                charms: None,
            },
            target.actor,
            crate::combat::CapturedRewardPrincipal {
                character: crate::foundation::CharacterId::decode(fence.character_id.as_bytes())
                    .map_err(debug)?,
                lease_generation: fence.character_lease_generation,
                session,
                actor,
            },
            hit_at,
            Some(observed_at),
        );
    }
    assert!(queue.has_session(session));
    assert_eq!(
        owner.drain_kill_rewards(session).await,
        DrainOutcome::Drained
    );
    assert_eq!(
        owner
            .states
            .proficiencies
            .lock()
            .map_err(debug)?
            .get(&session)
            .and_then(|state| state.track(SWORD))
            .map(|track| track.progress),
        Some(expected_progress)
    );
    assert_eq!(
        owner.save_weapon_proficiency(actor, session, true).await,
        crate::gameplay_transport::actor_spell::TrainingSave::NotApplicable
    );
    Ok(())
}

/// Choose a fixture seed for which command 2 draws the first (Alpha Strike) pool entry.
async fn seed_alpha_draw(
    h: &Harness,
    owner: &crate::gameplay_transport::ComposedFreshAdmission<'_, '_, '_>,
    catalogue: &Arc<ProductionProficiencyCatalogue>,
    admitted: crate::gameplay_transport::connection::AdmittedSession,
) -> TestResult {
    use crate::durability::character_proficiency_modification::ProficiencyShapingSource;
    use crate::gameplay_transport::{
        weapon_proficiency::ProductionProficiencyShaping,
        weapon_proficiency_select::submission_occurrence,
    };
    use oteryn_gameplay_domain::domain::weapon_proficiency::proficiency_shaping_seed;
    use sha2::{Digest, Sha256};

    let actor = admitted.runtime_actor.ok_or("draw actor")?;
    let session = admitted.game_session_id;
    let progression = owner
        .progression_binding(session)
        .ok_or("draw progression")?;
    let weapon = catalogue.resolve_weapon(SWORD).ok_or("draw weapon")?;
    let shaping = ProductionProficiencyShaping::embedded(Arc::clone(catalogue)).ok_or("shaping")?;
    let key = weapon
        .definition_key
        .replace("oteryn:proficiency.", "oteryn:proficiency-shaping.");
    let active = shaping.active(&key).ok_or("active shaping")?;
    let pool = active.pool.ok_or("draw pool")?;
    let selected = shaping.perk_identity(&weapon.definition_key, &weapon.definition_revision, 0, 0);
    assert_eq!(
        pool.first().ok_or("first entry")?.perk_identity,
        "alpha_strike_damage"
    );
    assert_ne!(selected.as_deref(), Some("alpha_strike_damage"));
    let total = pool
        .iter()
        .filter(|entry| Some(entry.perk_identity.as_str()) != selected.as_deref())
        .map(|entry| u128::from(entry.weight.unwrap_or(0)))
        .sum::<u128>();
    let occurrence = submission_occurrence(
        receipt::Submission::Modify,
        actor.placement_identity(),
        session,
        2,
    )
    .ok_or("draw occurrence")?;
    let seed = (0_u32..10_000)
        .find_map(|candidate| {
            let secret: [u8; 32] = Sha256::digest(candidate.to_be_bytes()).into();
            let seed = proficiency_shaping_seed(
                &secret,
                &progression.context.simulation,
                &active.revision,
                occurrence.as_bytes(),
            );
            let hash = Sha256::new()
                .chain_update(seed)
                .chain_update(0_u32.to_be_bytes())
                .finalize();
            let word = u64::from_be_bytes(hash[..8].try_into().ok()?);
            (u128::from(word) * total < (1_u128 << 64)).then_some(secret)
        })
        .ok_or("alpha draw seed")?;
    let mut tx = h.pool.begin().await?;
    sqlx::query("SET LOCAL session_replication_role=replica")
        .execute(&mut *tx)
        .await?;
    sqlx::query("UPDATE game_proficiency_shaping_decision_root SET secret=$1 WHERE singleton")
        .bind(seed.as_slice())
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    Ok(())
}

async fn send(
    client: &mut DuplexStream,
    generation: u64,
    id: u64,
    command_type: u32,
    payload: &[u8],
) -> TestResult<(CommandStatus, Vec<u8>)> {
    write_command(client, generation, id, command_type, payload).await?;
    loop {
        let frame = crate::gameplay_transport::tcp_tls::read_frame(client).await?;
        let envelope = protocol::decode_wire_envelope(&frame).map_err(debug)?;
        if envelope.message_type() == protocol::MessageType::CommandResult {
            let result = protocol::decode_command_result(envelope.payload()).map_err(debug)?;
            assert_eq!(result.command_id, id);
            return Ok((result.status, result.payload.to_vec()));
        }
    }
}

async fn write_command(
    client: &mut DuplexStream,
    generation: u64,
    id: u64,
    command_type: u32,
    payload: &[u8],
) -> TestResult {
    let frame = protocol::encode_client_command(
        generation,
        &protocol::ClientCommandValue {
            command_id: id,
            command_type,
            payload,
        },
    )
    .map_err(debug)?;
    client.write_u32(u32::try_from(frame.len())?).await?;
    client.write_all(&frame).await?;
    Ok(())
}

/// Credit the Character `amount` dust (one creature_kill GAIN, the chain's first entry).
/// Replica role allows the fixture chain to start at the maximum dust limit.
async fn seed_dust(h: &Harness, amount: i64) -> TestResult {
    let mut tx = h.pool.begin().await?;
    sqlx::query("SET LOCAL session_replication_role=replica")
        .execute(&mut *tx)
        .await?;
    for sql in [
        "INSERT INTO game_character_forge_dust (character_id, balance, dust_limit) \
         SELECT character_id, 0, 100 FROM game_character_roots",
        "INSERT INTO game_character_forge_dust_entries (entry_id, character_id, kind, cause, \
            cause_occurrence_id, transaction_id, amount, lost_amount, balance_before, \
            balance_after, dust_limit_before, dust_limit_after) \
         SELECT '01020304-0506-7008-8000-0000000000e1', character_id, 'GAIN', 'creature_kill', \
            '01020304-0506-7008-8000-0000000000e2', '01020304-0506-7008-8000-0000000000e3', \
            $1, 0, 0, $1, 4600, 4600 FROM game_character_roots",
        "UPDATE game_character_forge_dust SET balance = $1, dust_limit = 4600, \
            last_entry_id = '01020304-0506-7008-8000-0000000000e1'",
    ] {
        sqlx::query(sql).bind(amount).execute(&mut *tx).await?;
    }
    tx.commit().await?;
    Ok(())
}
