use crate::bestiary_postgres_harness::{
    self as fixture, CHANNEL, Harness, TestResult, WORLD, debug, id,
};

use crate::foundation::{
    ChannelId, ChannelRuntimeV1, CommandId, CommandRef, ExactActorRef, GameSessionId,
    MovementLocalPosition, PartyAction, WorldId,
};

use crate::gameplay_transport::{
    ComposedFreshAdmission,
    connection::{AdmittedSession, FirstEntryOutcome, SessionContinuity},
};

use oteryn_gameplay_content::content::channel_content_pin::ChannelContentPin;

use crate::spell::cast::PlayerSpellState;
use oteryn_protocol_oteryn::actor_spell::{SpellCastDisposition, SpellCastIntent, SpellTarget};

use std::sync::atomic::Ordering::Relaxed;

use tokio::sync::Mutex;

#[derive(Clone, Copy)]
enum Case {
    Cooldown,
    LostAck,
    Recast,
    Attachment,
    UnavailableOwner,
    PartyChanged,
    ReplacedActor,
    RecipientReconnect,
}

#[test]
fn f_s13c_cooldown_keeps_every_recipient_deadline() -> TestResult {
    run(
        Case::Cooldown,
        "f_s13c_cooldown_keeps_every_recipient_deadline",
    )
}

#[test]
fn f_s13c_lost_ack_replay_keeps_original_deadlines_and_debits_once() -> TestResult {
    run(
        Case::LostAck,
        "f_s13c_lost_ack_replay_keeps_original_deadlines_and_debits_once",
    )
}

#[test]
fn f_s13c_legal_recast_replaces_each_recipient_condition() -> TestResult {
    run(
        Case::Recast,
        "f_s13c_legal_recast_replaces_each_recipient_condition",
    )
}

#[test]
fn f_s13c_recipient_attachment_failure_rolls_back_every_recipient_and_cost() -> TestResult {
    run(
        Case::Attachment,
        "f_s13c_recipient_attachment_failure_rolls_back_every_recipient_and_cost",
    )
}

#[test]
fn f_s13c_unavailable_recipient_owner_refuses_without_spend() -> TestResult {
    run(
        Case::UnavailableOwner,
        "f_s13c_unavailable_recipient_owner_refuses_without_spend",
    )
}

#[test]
fn f_s13c_replaced_party_rejects_staged_cast_without_install_or_spend() -> TestResult {
    run(
        Case::PartyChanged,
        "f_s13c_replaced_party_rejects_staged_cast_without_install_or_spend",
    )
}

#[test]
fn f_s13c_party_predecessor_rejects_reused_recipient_actor_generation() -> TestResult {
    run(
        Case::ReplacedActor,
        "f_s13c_party_predecessor_rejects_reused_recipient_actor_generation",
    )
}

#[test]
fn f_s13c_recipient_resumes_after_staged_cast_refusal_without_ghost_effects() -> TestResult {
    run(
        Case::RecipientReconnect,
        "f_s13c_recipient_resumes_after_staged_cast_refusal_without_ghost_effects",
    )
}

fn run(case: Case, name: &'static str) -> TestResult {
    let Some(admin) = fixture::configured_admin() else {
        return Ok(());
    };
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || {
            fixture::runtime()
                .map_err(debug)?
                .block_on(async move {
                    let h = Harness::create_with_admission_seed(
                        admin,
                        "f_s13c_dispatch",
                        false,
                        !matches!(case, Case::RecipientReconnect),
                    )
                    .await
                    .map_err(debug)?;
                    let result = scenario(&h, case).await;
                    let cleanup = h.cleanup().await;
                    result.and(cleanup)?;
                    eprintln!("POSTGRES_CASE_COMPLETED {name}");
                    Ok::<(), Box<dyn std::error::Error>>(())
                })
                .map_err(|error| error.to_string())
        })?
        .join()
        .map_err(|_| "party spell thread panicked")??;
    Ok(())
}

fn open_party_world(
    world: WorldId,
    channel: ChannelId,
) -> TestResult<crate::map::boot::BundleWorld> {
    use crate::map::boot;
    use oteryn_world_bundle::{bundle, writer};

    let (bytes, mut pins) = boot::tests::bundle();
    let mut data = bundle::read(&bytes).map_err(debug)?;
    data.manifest.world.max_x = 64;
    data.manifest.palette.truncate(1);
    data.manifest.palette[0].key = "oteryn:item.tibia.i100".into();
    let sector = data.sectors.first().ok_or("party ground sector")?;
    let ground = sector.tiles.first().ok_or("party ground tile")?.clone();
    data.sectors = (0..=1)
        .map(|sx| writer::Sector {
            floor: -7,
            sx,
            sy: 0,
            tiles: (0..=2)
                .flat_map(|y| {
                    let ground = ground.clone();
                    (1..=40)
                        .filter(move |x| x / oteryn_world_bundle::sector::SECTOR_SIZE == sx)
                        .map(move |x| {
                            let mut tile = ground.clone();
                            tile.x = x;
                            tile.y = y;
                            tile
                        })
                })
                .collect(),
        })
        .collect();
    let bytes = writer::write(&data.manifest, &data.sectors, &data.spawns).map_err(debug)?;
    pins.digest = bundle::read(&bytes).map_err(debug)?.digest;
    let base = crate::map::load(&bytes, &pins).map_err(debug)?;
    Ok(boot::boot(
        &bytes,
        &boot::BootPins {
            bundle: pins,
            map_revision: crate::map::overlay::map_revision(&base),
            start: crate::map::overlay::TilePos {
                x: 1,
                y: 0,
                floor: -7,
            },
        },
        world,
        channel,
        |_| None,
    )
    .map_err(debug)?)
}

async fn scenario(h: &Harness, case: Case) -> TestResult {
    use super::house_transfer_fixtures::{RecoverySource, prepare_owned_session_on};
    use crate::durability::fresh_admission::FreshAdmissionStore;
    use crate::world_party_runtime_postgres_cases::{
        FreshPlayerOwners, committed_fresh_player, committed_fresh_player_from_source_owned,
    };

    let recovery_source = if matches!(case, Case::RecipientReconnect) {
        let source = RecoverySource::start_on(&h.root, &h.node, None).await?;
        prepare_owned_session_on(&h.root, &h.node, &h.pool).await?;
        Some(source)
    } else {
        None
    };
    let now: i64 =
        sqlx::query_scalar("SELECT floor(extract(epoch FROM clock_timestamp()))::bigint")
            .fetch_one(&h.pool)
            .await?;
    let (first, second, member_account) = if recovery_source.is_some() {
        let (leader, _) = committed_fresh_player_from_source_owned(
            &FreshPlayerOwners {
                root: h.root.clone(),
                node: h.node.clone(),
                recovery: &h.recovery,
            },
            60,
            62,
            70,
            now,
            Some("platform-test"),
        )
        .await?;
        let member = FreshAdmissionStore::from_root(h.root.clone())
            .current_session(GameSessionId::decode(&id(fixture::SESSION)).map_err(debug)?)
            .await?;
        (leader, member, id(40))
    } else {
        (
            committed_fresh_player(h, 60, 62, 70, now).await?,
            committed_fresh_player(h, 61, 63, 71, now).await?,
            id(63),
        )
    };
    let seal = h.recovery.seal_current().map_err(debug)?;
    let recovery = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let world = WorldId::decode(&id(WORLD)).map_err(debug)?;
    let channel = ChannelId::decode(&id(CHANNEL)).map_err(debug)?;
    let (controller, pin) =
        super::death_ml_loss_composed_fixtures::production_generation_with_pin(world, "content-1")?;
    let active = controller.active().ok_or("active")?;
    let native = active.native_gameplay().ok_or("native")?;
    let bundle = open_party_world(world, channel)?;
    let cells = bundle
        .movement_cells(pin.qualified_room().movement_cells())
        .map_err(debug)?;
    let position = MovementLocalPosition {
        x: 1,
        y: 0,
        floor: 7,
    };
    let room = pin
        .qualified_room()
        .bundle_view(
            cells,
            bundle.frame_binding_digest(world),
            bundle.map_revision_digest(),
            crate::content::NativeEntryStart {
                x: position.x,
                y: position.y,
                floor: position.floor,
            },
        )
        .ok_or("party ground room")?;
    let pin = ChannelContentPin::from_activation(
        world,
        pin.activation_sequence(),
        pin.identity().server_artifact_digest(),
        pin.identity().client_artifact_digest(),
        room.frame_binding().digest(),
        room.map_revision_digest(),
        (position.x, position.y, position.floor),
    );
    sqlx::query("INSERT INTO game_control_scope_grants(control_role,world_id,channel_id,operation) VALUES(session_user,encode($1,'hex')::uuid,encode($2,'hex')::uuid,4)")
        .bind(world.as_bytes().as_slice()).bind(channel.as_bytes().as_slice()).execute(&h.pool).await?;
    sqlx::query("SELECT game_content_record_activation(encode($1,'hex')::uuid,encode($2,'hex')::uuid,$3::text::numeric,NULL,$4,$5,$6)")
        .bind(world.as_bytes().as_slice()).bind(channel.as_bytes().as_slice()).bind(pin.activation_sequence().to_string())
        .bind(pin.server_artifact_digest().as_slice()).bind(pin.client_artifact_digest().as_slice()).bind(pin.frame_binding_digest().as_slice())
        .execute(&h.pool).await?;
    let mut runtime = ChannelRuntimeV1::from_committed_assignment(
        world,
        channel,
        h.node.fact().node_id(),
        h.node.fact().registration_revision(),
        1,
        1,
        "runtime-scope-assignment:1",
        5,
        pin.clone(),
    )
    .map_err(debug)?;
    let mut players = Vec::new();
    let currents = [&first, &second];
    for current in currents {
        let session = current.current_game_session_id();
        let reservation = runtime.reserve_fresh_session(session).map_err(debug)?;
        let actor = runtime.commit_fresh_session(reservation).map_err(debug)?;
        runtime
            .bind_attacker_lease(actor, session, current.current_character_lease())
            .map_err(debug)?;
        runtime
            .initialize_first_entry_position(actor)
            .map_err(debug)?;
        sqlx::query("INSERT INTO game_character_equipment_state(character_id,revision) VALUES(encode($1,'hex')::uuid,1)")
            .bind(current.current_character_lease().character_id().as_bytes().as_slice()).execute(&h.pool).await?;
        players.push((actor, session));
    }
    // Establish membership through the durable party command owner.
    let lane = crate::durability::spell_owner_commit::SpellLane::new(world, channel);
    let permit = lane.acquire().await.map_err(|_| "lane")?;
    let mut party = None;
    for (index, number, action) in [
        (
            0,
            1,
            PartyAction::Invite {
                target: *second.current_character_lease().character_id().as_bytes(),
            },
        ),
        (1, 1, PartyAction::Leave),
    ] {
        let current = [&first, &second][index];
        let item_fence = crate::durability::item_transfer::CurrentCharacterItemFence {
            character_id: crate::domain::CharacterId::from_bytes(
                *current.current_character_lease().character_id().as_bytes(),
            )
            .map_err(debug)?,
            game_session_id: current.current_game_session_id(),
            connection_generation: current.current_connection_generation(),
            character_lease_generation: current.current_character_lease().generation(),
            runtime_scope: current.current_runtime_scope(),
            scope_ownership_generation: current.current_scope_generation(),
        };
        let mut tx = h.pool.begin().await?;
        let authority =
            crate::durability::spell_item_transaction::assert_spell_item_authority_in_transaction(
                &mut tx,
                &permit,
                &h.root,
                &recovery,
                &h.node,
                &item_fence,
                CommandRef::new(
                    current.current_game_session_id(),
                    CommandId::new(number).map_err(debug)?,
                ),
                [1; 32],
            )
            .await
            .map_err(debug)?;
        let action = if index != 0 {
            PartyAction::Accept {
                party: party.ok_or("party")?,
            }
        } else {
            action
        };
        let visible = if matches!(action, PartyAction::Invite { .. }) {
            crate::durability::admission_journal::party_target_binding::prove_visible_party_target_in_transaction(
                &mut tx, &h.root, &authority, &runtime, players[0].0, players[1].0, players[1].1,
            ).await.map_err(debug)?
        } else {
            None
        };
        let receipt = crate::durability::world_party::apply_world_party_command_in_transaction(
            &mut tx,
            &authority,
            action,
            visible.as_ref(),
        )
        .await
        .map_err(debug)?;
        assert_eq!(receipt.disposition, "APPLIED");
        party = receipt.party_id;
        tx.commit().await?;
    }
    drop(permit);
    let door_content = crate::world_runtime::ReferenceContentGeneration::from_content(room.door())
        .map_err(debug)?;
    let door_fence = crate::world_runtime::ScopeContentGenerationFence::for_test(
        first.current_runtime_scope(),
        first.current_scope_generation(),
        door_content,
    );
    let door = Mutex::new(
        crate::world_runtime::bind_native_entry_door(
            room.door(),
            &door_fence,
            first.current_runtime_scope(),
            first.current_scope_generation(),
        )
        .map_err(debug)?,
    );
    let descriptor = crate::native_admission_source::descriptor::ProducerDescriptor::new(
        "platform-test".into(),
        ("127.0.0.1".into(), 1),
        "source.test".into(),
        "source.test".into(),
        vec![rustls::pki_types::CertificateDer::from(
            include_bytes!("../../../../../../apps/game-server/tests/support/spell-save-tls-fixture/ca.der").to_vec()
        )],
        vec![rustls::pki_types::CertificateDer::from(
            include_bytes!("../../../../../../apps/game-server/tests/support/spell-save-tls-fixture/client.der").to_vec()
        )],
        rustls::pki_types::PrivateKeyDer::try_from(
            include_bytes!("../../../../../../apps/game-server/tests/support/spell-save-tls-fixture/client-key.der").to_vec()
        )?,
    ).map_err(debug)?;
    let evidence = crate::gameplay_transport::fresh_evidence::FreshEvidenceSource::new(descriptor);
    let spells = native.spell_book();
    let achievements =
        crate::achievement_catalogue::AchievementCatalogue::embedded().map_err(debug)?;
    let charms =
        crate::content::charm_source::CanonicalCharmCatalogue::embedded().map_err(debug)?;
    let runtime = Mutex::new(runtime);
    let mut owner = crate::gameplay_transport::composed_test_owner::ComposedTestOwner {
        root: &h.root,
        character: &recovery,
        holder: &h.node,
        evidence: recovery_source.as_ref().map_or(&evidence, |source| &source.evidence),
        world_id: world,
        channel_id: channel,
        required_capabilities:
            crate::gameplay_transport::world_required_capabilities::BoundRequiredCapabilities::for_channel_boot(
                if recovery_source.is_some() {
                    &[
                        oteryn_protocol_oteryn::world_interaction::CAPABILITY_WORLD_INTERACTION_V1,
                        oteryn_protocol_oteryn::world_map::CAPABILITY_WORLD_MAP_VIEW_V1,
                        oteryn_protocol_oteryn::capability_tables::CAPABILITY_WORLD_SPATIAL_FIELDS,
                    ]
                } else {
                    &[]
                },
                first.current_runtime_scope(),
                1,
                "policy-1",
                crate::gameplay_transport::world_required_capabilities::offered_for_scope(
                    recovery_source.is_some(),
                    recovery_source.as_ref().map(|_| active),
                ),
            )
            .map_err(debug)?,
        runtime: &runtime,
        door: &door,
        spells,
        achievements: &achievements,
        imported_charms: &charms,
        room: &room,
    }
    .build();
    owner.active_generation = Some(active);
    let (consumer, clock, activation, _) =
        crate::gameplay_transport::spell_premium_coordinator::purchase_fixture::current(id(62));
    let (_, _, _, member_premium) =
        crate::gameplay_transport::spell_premium_coordinator::purchase_fixture::current(
            member_account,
        );
    consumer.prove_for_test(member_premium);
    h.root
        .latch_premium_activation(
            &activation.activation_id,
            activation.switch_over_us,
            activation.switch_over_us + 60_000_000,
        )
        .await
        .map_err(debug)?;
    let premium =
        crate::gameplay_transport::spell_premium_coordinator::SpellPremiumCoordinator::new(
            consumer,
            Some(clock),
            Some(activation),
            Some(h.root.clone()),
        );
    owner.premium_coordinator = Some(&premium);
    owner.rooms = crate::gameplay_transport::SeamRooms::new(Some(&room), Some(&room));
    assert!(owner.ensure_source_map_initialized().await);
    let clock = &owner.states.test_owner_time;
    clock.store(60_000_001, Relaxed);
    for (index, (actor, session)) in players.iter().copied().enumerate() {
        let (observed, _) =
            crate::durability::fresh_admission::FreshAdmissionStore::from_root(h.root.clone())
                .current_session_at(session)
                .await
                .map_err(|e| format!("party buff current session: {e:?}"))?;
        let character = crate::domain::CharacterId::from_bytes(
            *observed.current_character_lease().character_id().as_bytes(),
        )
        .map_err(debug)?;
        h.root
            .read_current_character(&recovery, character)
            .await
            .map_err(|e| format!("party buff current root: {e:?}"))?;
        owner
            .admit_progression_session(&mut AdmittedSession {
                game_session_id: session,
                world_id: world,
                channel_id: channel,
                runtime_actor: Some(actor),
                first_entry: FirstEntryOutcome::NotApplicable,
                controller: None,
                continuity: SessionContinuity::FRESH,
                item_fence: None,
            })
            .await;
        let (facts, build) = super::party_buffs_fixtures::initialize_build(
            &owner,
            session,
            if index == 0 { "paladin" } else { "monk" },
            90 + index as u8,
        )
        .await?;
        let runtime = owner.runtime.lock().await;
        let mut states = owner.states.spell_states.lock().await;
        assert!(
            states
                .initialize(&runtime, actor, session, facts, (0, 0), owner.owner_now())
                .is_some()
        );
        assert!(states.load_owned_build(&runtime, actor, session, &build));
        states
            .get_mut(&runtime, actor, session)
            .ok_or("party state")?
            .enable_owned_training(&build, native.training_formula().ok_or("training formula")?)
            .map_err(debug)?;
    }
    for (actor, session) in &players {
        assert!(owner.refresh_source_party_presence(*actor, *session).await);
    }
    {
        let mut runtime = owner.runtime.lock().await;
        let observed = runtime.read_actor_position(players[1].0).map_err(debug)?;
        let mut next = observed.position();
        next.x += 1;
        runtime
            .borrow_movement_position()
            .commit_cardinal(observed, next)
            .map_err(debug)?;
    }
    let spell = (1..=u32::try_from(spells.source_len())?)
        .filter_map(std::num::NonZeroU32::new)
        .find(|index| {
            spells
                .source_indexed(*index)
                .is_some_and(|(spell, _)| spell.key == "candidate:spell/protect_party")
        })
        .ok_or("Protect Party index")?;
    let intent = SpellCastIntent {
        spell,
        target: SpellTarget::None,
        aim_at_target: false,
    };
    let (actor, session) = players[0];
    if matches!(case, Case::ReplacedActor) {
        return stale_party_predecessor(h, &owner, &players, intent).await;
    }
    if matches!(case, Case::PartyChanged | Case::RecipientReconnect) {
        staged_party_change(h, &owner, &players, intent, member_account).await?;
        if matches!(case, Case::RecipientReconnect) {
            assert_recipient_resume_after_rejected_cast(h, &owner, players[1], member_account)
                .await?;
        }
        return Ok(());
    }
    if matches!(case, Case::Attachment | Case::UnavailableOwner) {
        let (member, member_session) = players[1];
        let removed = {
            let runtime = owner.runtime.lock().await;
            let mut states = owner.states.spell_states.lock().await;
            if matches!(case, Case::Attachment) {
                let recipient = states
                    .get_mut(&runtime, member, member_session)
                    .ok_or("recipient state")?;
                let ms = owner.owner_now().get() / 1_000 + 1;
                // The member has observed a newer owner turn than this cast.
                // The condition store must refuse an older attachment.
                crate::spell::actor_conditions::apply_combat_change(
                    recipient,
                    &crate::spell::combat_batch::OwnerCombatChange::ManaShield(
                        crate::spell::combat_batch::ManaShieldState {
                            capacity: 1,
                            expires_ms: ms + 2_000,
                        },
                    ),
                    ms,
                )
                .map_err(debug)?;
                None
            } else {
                let index = states
                    .actors
                    .iter()
                    .position(|(actor, session, _)| *actor == member && *session == member_session)
                    .ok_or("recipient vitals owner")?;
                Some(states.actors.remove(index))
            }
        };
        let observed = if removed.is_some() {
            &players[..1]
        } else {
            &players[..]
        };
        let before = snapshot(&owner, observed).await?;
        let refused = owner
            .cast_spell_dispatch(actor, session, 20, intent)
            .await
            .ok_or("refusal outcome")?;
        assert_eq!(refused.disposition, SpellCastDisposition::Rejected);
        assert_same_spell_effects(&snapshot(&owner, observed).await?, &before);
        assert!(receipts(h).await?.is_empty());
        if let Some(removed) = removed {
            owner.states.spell_states.lock().await.actors.push(removed);
            let recovered = owner
                .cast_spell_dispatch(actor, session, 21, intent)
                .await
                .ok_or("recovered outcome")?;
            assert_eq!(recovered.disposition, SpellCastDisposition::Cast);
            assert_eq!(receipts(h).await?, vec![21]);
        }
        return Ok(());
    }
    let before = snapshot(&owner, &players).await?;
    let first = owner
        .cast_spell_dispatch(actor, session, 20, intent)
        .await
        .ok_or("first cast outcome")?;
    assert_eq!(first.disposition, SpellCastDisposition::Cast);
    let applied = snapshot(&owner, &players).await?;
    // R21 instant-protect_party/manifest.json:452 pins base 90 from Canary
    // 99902524 data/scripts/spells/party/protect_party.lua. Two recipients cost
    // ceil(90 * 2 * 0.9).
    assert_eq!(before[0].vitals().mana - applied[0].vitals().mana, 162);
    for state in &applied {
        assert_eq!(protect_deadline(state)?.1, 120_000);
    }
    assert_eq!(receipts(h).await?, vec![20]);

    match case {
        Case::Attachment
        | Case::UnavailableOwner
        | Case::PartyChanged
        | Case::ReplacedActor
        | Case::RecipientReconnect => {
            return Err("unexpected fault case".into());
        }
        Case::Cooldown => {
            let refused = owner
                .cast_spell_dispatch(actor, session, 21, intent)
                .await
                .ok_or("cooldown outcome")?;
            assert_eq!(refused.disposition, SpellCastDisposition::CoolingDown);
        }
        Case::LostAck => {
            // Drop the first reply at the dispatch seam and retry the same command
            // past cooldown so a fresh cast could spend again.
            clock.store(63_000_001, Relaxed);
            let replay = owner
                .cast_spell_dispatch(actor, session, 20, intent)
                .await
                .ok_or("replay outcome")?;
            assert_eq!(replay, first);
        }
        Case::Recast => {
            clock.store(63_000_001, Relaxed);
            let recast = owner
                .cast_spell_dispatch(actor, session, 21, intent)
                .await
                .ok_or("recast outcome")?;
            assert_eq!(recast.disposition, SpellCastDisposition::Cast);
            let replaced = snapshot(&owner, &players).await?;
            assert_eq!(applied[0].vitals().mana - replaced[0].vitals().mana, 162);
            for (old, new) in applied.iter().zip(&replaced) {
                let (start, duration) = protect_deadline(new)?;
                assert_eq!(start - protect_deadline(old)?.0, 3_000_000);
                assert_eq!(duration, 120_000);
            }
            assert_eq!(receipts(h).await?, vec![20, 21]);
            return Ok(());
        }
    }
    assert_same_spell_effects(&snapshot(&owner, &players).await?, &applied);
    assert_eq!(receipts(h).await?, vec![20]);
    Ok(())
}

async fn snapshot(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    players: &[(ExactActorRef, GameSessionId)],
) -> TestResult<Vec<PlayerSpellState>> {
    let runtime = owner.runtime.lock().await;
    let states = owner.states.spell_states.lock().await;
    players
        .iter()
        .map(|(actor, session)| {
            states
                .get(&runtime, *actor, *session)
                .cloned()
                .ok_or_else(|| "party state unavailable".into())
        })
        .collect()
}

fn assert_same_spell_effects(actual: &[PlayerSpellState], previous: &[PlayerSpellState]) {
    assert_eq!(actual.len(), previous.len());
    for (index, (actual, previous)) in actual.iter().zip(previous).enumerate() {
        assert_eq!(
            actual.vitals(),
            previous.vitals(),
            "recipient {index} vitals"
        );
        assert_eq!(
            actual.owned_conditions(),
            previous.owned_conditions(),
            "recipient {index} conditions and timestamps",
        );
        assert_eq!(
            actual.cooldowns, previous.cooldowns,
            "recipient {index} cooldowns"
        );
        assert_eq!(
            actual.pending_training_checkpoint(),
            previous.pending_training_checkpoint(),
            "recipient {index} training",
        );
    }
}

fn protect_deadline(state: &PlayerSpellState) -> TestResult<(u64, i32)> {
    let [condition] = state.owned_conditions().instances() else {
        return Err("expected exactly one Protect Party condition".into());
    };
    assert_eq!(
        condition.definition().key(),
        "candidate:spell/protect_party/effect-attributes"
    );
    let start = condition.started_at();
    Ok((
        start,
        condition
            .remaining_duration_ms(start)
            .ok_or("Protect Party duration")?,
    ))
}

async fn receipts(h: &Harness) -> TestResult<Vec<i64>> {
    Ok(sqlx::query_scalar(
        "SELECT command_id::bigint FROM game_spell_item_receipts
         WHERE spell_production_key = 'candidate:spell/protect_party' ORDER BY command_id",
    )
    .fetch_all(&h.pool)
    .await?)
}

async fn staged_party_change(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    players: &[(ExactActorRef, GameSessionId)],
    intent: SpellCastIntent,
    member_account: [u8; 16],
) -> TestResult {
    use crate::durability::{spell_item_transaction, spell_owner_commit::SpellLane, world_party};

    let (caster, session) = players[0];
    let (member, member_session) = players[1];
    let before = snapshot(owner, players).await?;
    // A definitive transaction abort at the receipt write keeps the original
    // prepared attempt for retry, while releasing the durable party read locks.
    sqlx::raw_sql(
        "CREATE FUNCTION s13c_abort_receipt() RETURNS trigger LANGUAGE plpgsql AS $$
           BEGIN RAISE EXCEPTION USING ERRCODE = '40001', MESSAGE = 'S13c staged cast'; END $$;
         CREATE TRIGGER s13c_abort_receipt BEFORE INSERT ON game_spell_item_receipts
            FOR EACH ROW EXECUTE FUNCTION s13c_abort_receipt()",
    )
    .execute(&h.pool)
    .await?;

    let pending = owner.cast_spell_dispatch(caster, session, 20, intent).await;
    assert_eq!(pending, None);
    assert!(
        owner
            .runtime
            .lock()
            .await
            .assert_actor_spell_unreserved(member)
            .is_err()
    );
    assert!(receipts(h).await?.is_empty());
    assert_same_spell_effects(&snapshot(owner, players).await?, &before);
    let store = crate::durability::fresh_admission::FreshAdmissionStore::from_root(h.root.clone());
    let original = store.current_session(member_session).await?;
    let loss = owner
        .commit_control_loss(
            member_session,
            member,
            crate::gameplay_transport::connection::ControllerBinding {
                transport: original.current_transport().ok_or("recipient transport")?,
                account_id: member_account,
            },
        )
        .await;
    assert_eq!(
        loss,
        crate::gameplay_transport::connection::ControlLossResult::Unknown
    );
    let still_current = store.current_session(member_session).await?;
    assert_eq!(
        still_current.session_state(),
        crate::foundation::GameSessionState::Active
    );
    assert_eq!(
        still_current.current_connection_generation(),
        original.current_connection_generation()
    );
    assert_same_spell_effects(&snapshot(owner, players).await?, &before);
    sqlx::query("DROP TRIGGER s13c_abort_receipt ON game_spell_item_receipts")
        .execute(&h.pool)
        .await?;

    let fence = owner
        .current_quest_fence(session)
        .await
        .map_err(debug)?
        .ok_or("leader fence")?;
    let lane = SpellLane::new(owner.world_id, owner.channel_id);
    let permit = lane
        .acquire()
        .await
        .map_err(|_| "party spell lane unresolved")?;
    let mut tx = h.pool.begin().await?;
    let authority = spell_item_transaction::assert_spell_item_authority_in_transaction(
        &mut tx,
        &permit,
        &h.root,
        owner.character,
        &h.node,
        &fence.item_fence(),
        CommandRef::new(session, CommandId::new(5).map_err(debug)?),
        [1; 32],
    )
    .await
    .map_err(debug)?;
    let removal = world_party::apply_world_party_command_in_transaction(
        &mut tx,
        &authority,
        PartyAction::Kick {
            target: *original.current_character_lease().character_id().as_bytes(),
        },
        None,
    )
    .await
    .map_err(debug)?;
    assert_eq!(removal.disposition, "APPLIED");
    tx.commit().await?;
    drop(permit);

    let refused = owner
        .cast_spell_dispatch(caster, session, 20, intent)
        .await
        .ok_or("stale cast outcome")?;
    assert_eq!(refused.disposition, SpellCastDisposition::Rejected);
    assert_same_spell_effects(&snapshot(owner, players).await?, &before);
    assert!(receipts(h).await?.is_empty());
    assert!(
        owner
            .runtime
            .lock()
            .await
            .assert_actor_spell_unreserved(member)
            .is_ok()
    );
    Ok(())
}

async fn assert_recipient_resume_after_rejected_cast(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    (actor, session): (ExactActorRef, GameSessionId),
    account_id: [u8; 16],
) -> TestResult {
    use super::house_transfer_fixtures::{RecoverySource, resume_same_session};
    use crate::durability::fresh_admission::FreshAdmissionStore;
    use crate::gameplay_transport::connection::{
        ControlLossResult, ControllerBinding, FreshAdmissionAuthority,
    };
    use oteryn_protocol_oteryn::party_effects::{CAPABILITY_PARTY_EFFECTS_V1, PartyEffects};
    use std::time::Duration;

    let store = FreshAdmissionStore::from_root(h.root.clone());
    let current = store.current_session(session).await?;
    let prior_generation = current.current_connection_generation().get();
    let mut supported = owner.required_capabilities.effective().to_vec();
    supported.push(CAPABILITY_PARTY_EFFECTS_V1);
    let selected = owner
        .required_capabilities
        .authenticate_support(&supported)
        .map_err(debug)?
        .selected();
    assert!(selected.contains(CAPABILITY_PARTY_EFFECTS_V1));
    let old = AdmittedSession {
        game_session_id: session,
        world_id: owner.world_id,
        channel_id: owner.channel_id,
        runtime_actor: Some(actor),
        first_entry: FirstEntryOutcome::Positioned,
        controller: Some(ControllerBinding {
            transport: current
                .current_transport()
                .ok_or("original recipient transport")?,
            account_id,
        }),
        continuity: SessionContinuity {
            connection_generation: prior_generation,
            selected_capabilities: selected,
            ..SessionContinuity::FRESH
        },
        item_fence: crate::gameplay_transport::item_fence_of(current),
    };
    owner.states.command_ingress.admit(session);
    assert_eq!(
        owner.lose_control(old, Duration::ZERO, None).await,
        ControlLossResult::Recorded
    );
    let token = RecoverySource::token(95)?;
    let resumed = resume_same_session(owner, session, &token, 95, &supported).await?;
    assert_eq!(resumed.game_session_id, session);
    assert_eq!(resumed.runtime_actor, Some(actor));
    assert_eq!(
        resumed.continuity.connection_generation,
        prior_generation + 1
    );
    let current = store.current_session(session).await?;
    assert_eq!(
        current.current_connection_generation().get(),
        prior_generation + 1
    );
    assert_eq!(
        current.session_state(),
        crate::foundation::GameSessionState::Active
    );

    let policy = h.readiness_world_policy_revision().await?;
    sqlx::query(
        "INSERT INTO game_control_field_policy_grants VALUES (session_user, encode($1,'hex')::uuid, $2)
         ON CONFLICT DO NOTHING",
    ).bind(owner.world_id.as_bytes().as_slice()).bind(&policy).execute(&h.pool).await?;
    sqlx::query(
        "INSERT INTO game_spell_field_world_policies
         (world_id, world_policy_revision, world_type, protection_level, in_fight_ms, source_pin,
          control_role, decision_identity)
         VALUES (encode($1,'hex')::uuid, $2, 2, 8, 60000,
                 '99902524e052f37574194466c2949c576e4ab269', session_user, 's13c-resume')
         ON CONFLICT DO NOTHING",
    )
    .bind(owner.world_id.as_bytes().as_slice())
    .bind(&policy)
    .execute(&h.pool)
    .await?;
    let bytes = owner
        .party_effects_query(resumed, 21)
        .await
        .ok_or("resumed recipient effects")?;
    let effects = PartyEffects::decode(&bytes).ok_or("decode resumed party effects")?;
    assert_eq!(effects.party_spell_remaining_ms, [0; 5]);
    assert!(owner.party_effects_query(old, 21).await.is_none());
    assert!(receipts(h).await?.is_empty());
    Ok(())
}

async fn stale_party_predecessor(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    players: &[(ExactActorRef, GameSessionId)],
    intent: SpellCastIntent,
) -> TestResult {
    use crate::durability::{
        fresh_admission::FreshAdmissionStore, spell_item_transaction, spell_owner_commit::SpellLane,
    };
    use crate::gameplay_transport::party_spell_owner::read_source_party_world_in_transaction;

    let (caster, session) = players[0];
    let (recipient, member_session) = players[1];
    let fence = owner
        .current_quest_fence(session)
        .await
        .map_err(debug)?
        .ok_or("caster fence")?;
    let member = FreshAdmissionStore::from_root(h.root.clone())
        .current_session(member_session)
        .await?;
    let lane = SpellLane::new(owner.world_id, owner.channel_id);
    let permit = lane
        .acquire()
        .await
        .map_err(|_| "party spell lane unresolved")?;
    let before = snapshot(owner, players).await?;
    let replacement = {
        let mut runtime = owner.runtime.lock().await;
        let mut states = owner.states.spell_states.lock().await;
        let mut tx = h.pool.begin().await?;
        let authority = spell_item_transaction::assert_spell_item_authority_in_transaction(
            &mut tx,
            &permit,
            &h.root,
            owner.character,
            &h.node,
            &fence.item_fence(),
            CommandRef::new(session, CommandId::new(20).map_err(debug)?),
            [1; 32],
        )
        .await
        .map_err(debug)?;
        // The same source predecessor and revalidation that the native cast uses
        // before its guarded write. Keep the real snapshot across slot reuse.
        let original = read_source_party_world_in_transaction(
            &mut tx, &h.root, &authority, &runtime, &states, caster, session,
        )
        .await
        .map_err(debug)?;
        assert_eq!(original.player_predecessors().len(), 2);
        original
            .validate_physical(&runtime, &states)
            .map_err(debug)?;
        tx.rollback().await?;

        runtime.remove_test_actor(recipient).map_err(debug)?;
        let admitted = runtime
            .reserve_fresh_session(member_session)
            .map_err(debug)?;
        let replacement = runtime.commit_fresh_session(admitted).map_err(debug)?;
        assert_eq!(replacement.actor_local_id(), recipient.actor_local_id());
        assert!(replacement.actor_local_generation() > recipient.actor_local_generation());
        runtime
            .bind_attacker_lease(
                replacement,
                member_session,
                member.current_character_lease(),
            )
            .map_err(debug)?;
        runtime
            .initialize_first_entry_position(replacement)
            .map_err(debug)?;
        states
            .actors
            .push((replacement, member_session, before[1].clone()));

        assert!(original.validate_physical(&runtime, &states).is_err());
        assert!(states.get(&runtime, recipient, member_session).is_none());
        replacement
    };
    drop(permit);
    let current = [players[0], (replacement, member_session)];
    assert_eq!(snapshot(owner, &current).await?, before);
    assert!(receipts(h).await?.is_empty());
    let cast = owner
        .cast_spell_dispatch(caster, session, 21, intent)
        .await
        .ok_or("new cast outcome")?;
    assert_eq!(cast.disposition, SpellCastDisposition::Cast);
    for state in snapshot(owner, &current).await? {
        assert_eq!(protect_deadline(&state)?.1, 120_000);
    }
    assert_eq!(receipts(h).await?, vec![21]);
    Ok(())
}
