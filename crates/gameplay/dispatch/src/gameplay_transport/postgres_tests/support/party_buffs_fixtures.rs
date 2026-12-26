use crate::bestiary_postgres_harness::{
    self as fixture, CHANNEL, Harness, TestResult, WORLD, debug, id,
};

use crate::foundation::{
    ChannelId, ChannelRuntimeV1, CommandId, CommandRef, MovementLocalPosition, PartyAction, WorldId,
};

use crate::gameplay_transport::{
    ComposedFreshAdmission,
    connection::{AdmittedSession, FirstEntryOutcome, SessionContinuity},
};

use oteryn_gameplay_content::content::channel_content_pin::ChannelContentPin;

use oteryn_gameplay_domain::domain::condition::ConditionValues;

use std::time::Duration;

use tokio::sync::Mutex;

pub(super) fn run_party_list() -> TestResult {
    run_case(None, true, false, None)
}

pub(super) fn run_party_buffs(extra: Option<(&'static str, &'static str)>) -> TestResult {
    run_case(extra, false, false, None)
}

pub(super) fn run_client(client: super::ClientExercise<Harness>) -> TestResult {
    run_case(None, false, false, Some(client))
}

pub(super) fn run_party_logout() -> TestResult {
    run_case(Some(("protect_party", "paladin")), false, true, None)
}

fn run_case(
    extra: Option<(&'static str, &'static str)>,
    party_list: bool,
    logout: bool,
    client: Option<super::ClientExercise<Harness>>,
) -> TestResult {
    let Some(admin) = fixture::configured_admin() else {
        return Ok(());
    };
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || {
            fixture::runtime().map_err(debug)?.block_on(async move {
                let started = std::time::Instant::now();
                let tag = if logout {
                    "c05_party_logout"
                } else {
                    extra.map_or("party_buffs", |(key, _)| key)
                };
                let h = Harness::create(admin, tag, false).await.map_err(debug)?;
                let result = scenario(&h, extra, party_list, logout, client)
                    .await
                    .map_err(|error| error.to_string());
                h.cleanup().await.map_err(debug)?;
                eprintln!(
                    "POSTGRES_EXECUTED case={tag} elapsed={:.3}s",
                    started.elapsed().as_secs_f64()
                );
                result
            })
        })?
        .join()
        .map_err(|_| "party buff thread panicked")??;
    Ok(())
}

fn open_party_world(
    world: WorldId,
    channel: ChannelId,
) -> TestResult<crate::map::boot::BundleWorld> {
    use crate::map::boot;
    use oteryn_world_bundle::{bundle, writer};

    // The captured Thalom slice is only 32 tiles wide. Use a longer open row so
    // the distant member has real ground beyond the 36-tile party spell range.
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

async fn scenario(
    h: &Harness,
    extra: Option<(&str, &str)>,
    party_list: bool,
    logout: bool,
    client: Option<super::ClientExercise<Harness>>,
) -> TestResult {
    let now: i64 =
        sqlx::query_scalar("SELECT floor(extract(epoch FROM clock_timestamp()))::bigint")
            .fetch_one(&h.pool)
            .await?;
    let first =
        crate::world_party_runtime_postgres_cases::committed_fresh_player(h, 60, 62, 70, now)
            .await?;
    let second =
        crate::world_party_runtime_postgres_cases::committed_fresh_player(h, 61, 63, 71, now)
            .await?;
    let third =
        crate::world_party_runtime_postgres_cases::committed_fresh_player(h, 62, 64, 72, now)
            .await?;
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
        if extra.is_some_and(|(key, _)| key == "c11_monk") {
            32
        } else {
            // Three members and the three creatures of one master that the party list case holds.
            6
        },
        pin.clone(),
    )
    .map_err(debug)?;
    let mut players = Vec::new();
    let currents = [&first, &second, &third];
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
        let character = current.current_character_lease().character_id();
        if logout && players.is_empty() {
            super::player_trade_fixtures::seed_trade_backpack(
                &h.pool,
                *character.as_bytes(),
                130,
                131,
                "oteryn:item.tibia.i2874",
                1,
            )
            .await?;
        } else {
            sqlx::query("INSERT INTO game_character_equipment_state(character_id,revision) VALUES(encode($1,'hex')::uuid,1)")
                .bind(character.as_bytes().as_slice()).execute(&h.pool).await?;
        }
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
        (
            0,
            2,
            PartyAction::Invite {
                target: *third.current_character_lease().character_id().as_bytes(),
            },
        ),
        (2, 1, PartyAction::Leave),
    ] {
        let current = [&first, &second, &third][index];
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
            crate::durability::admission_journal::party_target_binding::prove_visible_party_target_in_transaction(&mut tx,&h.root,&authority,&runtime,
                players[0].0,players[if number == 1 { 1 } else { 2 }].0,players[if number == 1 { 1 } else { 2 }].1).await.map_err(debug)?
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
    let descriptor=crate::native_admission_source::descriptor::ProducerDescriptor::new("platform-test".into(),("127.0.0.1".into(),1),"source.test".into(),"source.test".into(),
        vec![rustls::pki_types::CertificateDer::from(include_bytes!("../../../../../../../apps/game-server/tests/support/spell-save-tls-fixture/ca.der").to_vec())],
        vec![rustls::pki_types::CertificateDer::from(include_bytes!("../../../../../../../apps/game-server/tests/support/spell-save-tls-fixture/client.der").to_vec())],
        rustls::pki_types::PrivateKeyDer::try_from(include_bytes!("../../../../../../../apps/game-server/tests/support/spell-save-tls-fixture/client-key.der").to_vec())?).map_err(debug)?;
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
        evidence: &evidence,
        world_id: world,
        channel_id: channel,
        required_capabilities:
            crate::gameplay_transport::world_required_capabilities::BoundRequiredCapabilities::for_channel_boot(
                &[],
                first.current_runtime_scope(),
                1,
                "policy-1",
                crate::gameplay_transport::world_required_capabilities::offered_for_scope(false, None),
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
        crate::gameplay_transport::spell_premium_coordinator::purchase_fixture::current(id(63));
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
    initialize_party_source_map(&mut owner, &room, Some(&room)).await;
    owner.clock_origin = std::time::Instant::now()
        .checked_sub(Duration::from_secs(60))
        .ok_or("clock")?;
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
        let vocation = if index == 0 {
            extra.map_or("paladin", |(_, vocation)| vocation)
        } else if extra.is_some_and(|(key, _)| key == "c11_monk") {
            "knight"
        } else {
            "monk"
        };
        let (facts, build) = if index == 0 && extra.is_some_and(|(key, _)| key == "c11_monk") {
            initialize_build_at_experience(
                &owner,
                session,
                vocation,
                90 + index as u8,
                40_000_000_000,
            )
            .await?
        } else {
            initialize_build(&owner, session, vocation, 90 + index as u8).await?
        };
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
    // Current Global supersedes Crystal: Enlighten is premium, +2 mana/2s for 120s.
    // docs/reference/spells/r21-local-candidate/bundles/instant-enlighten_party/manifest.json:100,440
    // Train retains +3 fist: Global Fandom F1182927, accepted owner decision D213.
    // docs/reference/spells/r21-local-candidate/bundles/instant-train_party/manifest.json:452
    // Membership was established while visible; 38 east steps put member 2 beyond both
    // casters' 36-tile Chebyshev range, while member 1 remains one step east.
    {
        let mut runtime = owner.runtime.lock().await;
        for (actor, steps) in [(players[1].0, 1), (players[2].0, 38)] {
            let mut snapshot = runtime.read_actor_position(actor).map_err(debug)?;
            for _ in 0..steps {
                let mut next = snapshot.position();
                next.x += 1;
                snapshot = runtime
                    .borrow_movement_position()
                    .commit_cardinal(snapshot, next)
                    .map_err(debug)?;
            }
        }
    }
    if extra.is_some_and(|(key, _)| key == "c11_monk") {
        return super::monk_virtues_fixtures::scenario(&mut owner, h, &players).await;
    }
    let logout_admission = if logout {
        use crate::gameplay_transport::connection::ControllerBinding;
        let admitted = AdmittedSession {
            game_session_id: players[0].1,
            world_id: world,
            channel_id: channel,
            runtime_actor: Some(players[0].0),
            first_entry: FirstEntryOutcome::Positioned,
            controller: Some(ControllerBinding {
                transport: first.current_transport().ok_or("party logout transport")?,
                account_id: id(62),
            }),
            continuity: SessionContinuity::FRESH,
            item_fence: crate::gameplay_transport::item_fence_of(first),
        };
        drink_fluid(h, &owner, admitted, players[0].0).await?;
        Some(admitted)
    } else {
        None
    };
    if let Some(exercise) = client {
        let selected = crate::gameplay_transport::capabilities::SelectedCapabilities::select(
            crate::gameplay_transport::capabilities::BUNDLE_WORLD_OFFERED_CAPABILITIES,
            &[6, 42, 383],
        ).ok_or("party member effects selection")?;
        return exercise(h, &owner, AdmittedSession {
            game_session_id: players[0].1,
            world_id: world,
            channel_id: channel,
            runtime_actor: Some(players[0].0),
            first_entry: FirstEntryOutcome::Positioned,
            controller: None,
            continuity: SessionContinuity { selected_capabilities: selected, ..SessionContinuity::FRESH },
            item_fence: crate::gameplay_transport::item_fence_of(first),
        }).await;
    }
    // Each eligible vocation casts on its own session; both nearby actors receive both buffs.
    let casts = extra.map_or_else(
        || vec![(20, "protect_party", 0), (21, "enlighten_party", 1)],
        |(key, _)| vec![(20, key, 0)],
    );
    let mut continuities = vec![SessionContinuity::FRESH; players.len()];
    for (number, key, caster) in casts {
        let spell = (1..=u32::try_from(spells.source_len())?)
            .filter_map(std::num::NonZeroU32::new)
            .find(|index| {
                spells
                    .source_indexed(*index)
                    .is_some_and(|(spell, _)| spell.key == format!("candidate:spell/{key}"))
            })
            .ok_or("party spell")?;
        assert!(spells.source_indexed(spell).ok_or("spell")?.0.premium);
        let result = owner
            .cast_spell_dispatch(
                players[caster].0,
                players[caster].1,
                number,
                crate::gameplay_transport::actor_spell::SpellCastIntent {
                    spell,
                    target: oteryn_protocol_oteryn::actor_spell::SpellTarget::None,
                    aim_at_target: false,
                },
            )
            .await
            .ok_or("cast result")?;
        assert_eq!(
            result.disposition,
            oteryn_protocol_oteryn::actor_spell::SpellCastDisposition::Cast,
            "{key}"
        );
        let runtime = owner.runtime.lock().await;
        let states = owner.states.spell_states.lock().await;
        for (index, (actor, session)) in players.iter().copied().enumerate() {
            let state = states.get(&runtime, actor, session).ok_or("party actor")?;
            let conditions: Vec<_> = state
                .owned_conditions()
                .instances()
                .iter()
                .filter(|instance| instance.definition().key().contains(key))
                .collect();
            assert_eq!(
                conditions.len(),
                usize::from(index != 2),
                "{key} member {index}"
            );
            for instance in conditions {
                assert_eq!(
                    instance.remaining_duration_ms(instance.started_at()),
                    Some(120_000)
                );
                match instance.definition().values() {
                    ConditionValues::SpellSkills {
                        duration_ms,
                        shielding,
                        ..
                    } if key == "protect_party" => {
                        assert_eq!(duration_ms, 120_000);
                        assert_eq!(shielding, 3);
                    }
                    ConditionValues::SpellRegeneration {
                        duration_ms,
                        mana_gain,
                        mana_interval_ms,
                        health_gain,
                        ..
                    } if key == "enlighten_party" => {
                        assert_eq!(
                            (duration_ms, mana_gain, mana_interval_ms, health_gain),
                            (120_000, 2, 2_000, 0)
                        );
                    }
                    ConditionValues::SpellSkills {
                        duration_ms,
                        melee,
                        distance,
                        fist,
                        ..
                    } if key == "train_party" => {
                        assert_eq!((duration_ms, melee, distance, fist), (120_000, 3, 3, 3));
                    }
                    ConditionValues::SpellSkills {
                        duration_ms,
                        magic_level,
                        ..
                    } if key == "enchant_party" => {
                        assert_eq!((duration_ms, magic_level), (120_000, 1));
                    }
                    ConditionValues::SpellRegeneration {
                        duration_ms,
                        health_gain,
                        health_interval_ms,
                        mana_gain,
                        ..
                    } if key == "heal_party" => {
                        assert_eq!(
                            (duration_ms, health_gain, health_interval_ms, mana_gain),
                            (120_000, 20, 2_000, 0)
                        );
                    }
                    other => return Err(format!("unexpected {key} condition: {other:?}").into()),
                }
            }
        }
        drop(states);
        drop(runtime);
        for (index, (actor, session)) in players.iter().copied().enumerate() {
            super::party_effects_fixtures::check_buffs(
                h,
                &owner,
                actor,
                session,
                &mut continuities[index],
                key,
                index != 2,
            )
            .await?;
        }
    }
    if let Some(admitted) = logout_admission {
        return logout_after_fence_reads(h, &owner, admitted).await;
    }
    super::party_member_effects_fixtures::check(&owner, &players).await?;
    if party_list {
        super::party_list_fixtures::check(&owner, &players, continuities[0]).await?;
    }
    Ok(())
}

async fn drink_fluid(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
    actor: crate::foundation::ExactActorRef,
) -> TestResult {
    use crate::gameplay_transport::{
        connection::{FreshAdmissionAuthority, UseCommand},
        item_view::ItemKey,
    };
    use oteryn_protocol_oteryn::world_object::UseDisposition;

    let mut seed = h.pool.begin().await?;
    sqlx::query("SET LOCAL session_replication_role = replica")
        .execute(&mut *seed)
        .await?;
    sqlx::query("INSERT INTO game_item_fluid_states(item_instance_id,world_id,fluid_subtype,last_transaction_id) SELECT item_instance_id,world_id,1,minted_transaction_id FROM game_item_instances WHERE item_instance_id=encode($1,'hex')::uuid")
        .bind(id(131).as_slice())
        .execute(&mut *seed)
        .await?;
    seed.commit().await?;
    let result = owner
        .use_item(
            actor,
            UseCommand {
                game_session_id: admitted.game_session_id,
                command_id: 19,
                item_fence: admitted.item_fence,
            },
            ItemKey::Instance(id(131)),
        )
        .await;
    assert_eq!(result.disposition, UseDisposition::Committed);
    Ok(())
}

async fn logout_after_fence_reads(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
) -> TestResult {
    use crate::durability::fresh_admission::FreshAdmissionStore;
    use crate::gameplay_transport::connection::{FreshAdmissionAuthority, LogoutReply};
    use oteryn_protocol_oteryn::logout::LogoutResult;

    let fence = admitted.item_fence.ok_or("logout fence")?;
    let session = admitted.game_session_id;
    assert_holder_released(
        h,
        owner,
        fence,
        "SELECT pg_advisory_xact_lock(hashtextextended('oteryn:character-recovery-admission', 0))",
        h.root.read_current_character(owner.character, fence.character_id),
    )
    .await?;
    assert_holder_released(
        h,
        owner,
        fence,
        "LOCK TABLE game_durability_admission_lifecycle_receipts IN ROW EXCLUSIVE MODE",
        h.root.read_current_gameplay_fence(owner.character, session),
    )
    .await?;
    assert_holder_released(
        h,
        owner,
        fence,
        "LOCK TABLE game_durability_fresh_admission_receipts IN ACCESS EXCLUSIVE MODE",
        h.root.observe_current_gameplay_fence(owner.character, session, false),
    )
    .await?;

    assert_eq!(
        owner.logout_command(admitted, 21).await,
        LogoutReply::Result(LogoutResult::Accepted)
    );
    let current = FreshAdmissionStore::from_root(h.root.clone())
        .current_session(session)
        .await?;
    assert_eq!(
        current.session_state(),
        crate::foundation::GameSessionState::Terminal
    );
    Ok(())
}

async fn assert_holder_released<T: std::fmt::Debug>(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    fence: crate::durability::item_transfer::CurrentCharacterItemFence,
    lock: &'static str,
    read: impl std::future::Future<
        Output = Result<T, crate::durability::character_authority::CharacterAuthorityError>,
    >,
) -> TestResult {
    use crate::durability::{
        DurabilityError, SqlxFailureClass, character_authority::CharacterAuthorityError,
        runtime_scope_assignment::AssignmentError,
    };
    use crate::gameplay_transport::{
        AdmissionRetryBudget, COMMAND_HOLDER_WINDOW, item_ref_admission::NativeItemWeights,
    };
    let native = owner
        .active_generation
        .and_then(|generation| generation.native_gameplay())
        .ok_or("native gameplay for capacity read")?;
    let weights = NativeItemWeights(native).with_wheel(owner.premium_coordinator);

    let mut blocker = h.pool.begin().await?;
    sqlx::query(lock).execute(&mut *blocker).await?;
    // Poll the fenced read first so the capacity read must retry its checkout.
    // None of the injected locks conflict with the capacity or assignment queries.
    let result = tokio::time::timeout(COMMAND_HOLDER_WINDOW, async {
        tokio::join!(biased; read, async {
            let budget = AdmissionRetryBudget::for_command(&h.root);
            let capacity = budget
                .retry_command_guard(async || {
                    h.root.read_inventory_capacity(
                        owner.character, owner.holder, fence, None, &weights,
                    ).await
                })
                .await?
                .ok_or("fenced capacity read")?;
            assert!(capacity.0 > capacity.1, "capacity and carried weight: {capacity:?}");

            let assignment = budget.retry_durability("assignment_after_character_read", async || {
                h.root
                    .read_runtime_scope_assignment(fence.runtime_scope)
                    .await
                    .map_err(|error| match error {
                        AssignmentError::Unavailable(error) => error,
                        _ => DurabilityError::InvalidStoredState,
                    })
            })
            .await?;
            assert!(assignment.is_some());
            Ok::<(), Box<dyn std::error::Error>>(())
        })
    })
    .await;
    blocker.rollback().await?;
    let (read, followers) =
        result.map_err(|_| format!("holder exceeded command window under {lock}"))?;
    assert!(
        matches!(
            read,
            Err(CharacterAuthorityError::Unavailable(DurabilityError::Database(
                SqlxFailureClass::RetryableStatement
            )))
        ),
        "{read:?}"
    );
    followers
}

pub(super) async fn initialize_build(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    session: crate::foundation::GameSessionId,
    vocation: &str,
    seed: u8,
) -> TestResult<(
    crate::spell::cast::CharacterCastFacts,
    crate::durability::character_build::DurableBuildState,
)> {
    initialize_build_at_experience(owner, session, vocation, seed, 16_000_000).await
}

async fn initialize_build_at_experience(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    session: crate::foundation::GameSessionId,
    vocation: &str,
    seed: u8,
    experience: i64,
) -> TestResult<(
    crate::spell::cast::CharacterCastFacts,
    crate::durability::character_build::DurableBuildState,
)> {
    let fence = owner
        .current_quest_fence(session)
        .await
        .map_err(|_| "current fence")?
        .ok_or("fence")?;
    let binding = owner
        .progression_binding(session)
        .ok_or("progression binding")?;
    owner
        .root
        .initialize_character_progression(
            owner.character,
            owner.holder,
            fence,
            crate::durability::character_progression::ProgressionInitializationRequest {
                context: binding.context.clone(),
                policy_revision: binding.policy_revision.clone(),
                reward_revision: binding.reward_revision.clone(),
                policy: binding.policy.clone(),
            },
        )
        .await
        .map_err(debug)?;
    let before = owner
        .root
        .read_character_build_state(owner.character, fence.character_id)
        .await
        .map_err(debug)?;
    let formula = crate::spell::mana_training::CompiledTrainingFormula::from_profile(
        include_bytes!(
            "../../../../../../../tools/content-schema/native-gameplay/build-training.json"
        ),
        "content-1",
    )
    .map_err(debug)?;
    let after = crate::durability::character_build::convert_vocation(&formula, &before, vocation)
        .map_err(debug)?;
    let mut slot = owner.revision_sequencer.acquire(fence.character_id).await;
    if before != after {
        slot.commit_build(
            owner.root,
            owner.character,
            owner.holder,
            fence,
            crate::durability::character_build::BuildChangeRequest {
                occurrence: crate::durability::character_build::BuildOccurrence::from_bytes(id(
                    seed,
                ))
                .map_err(debug)?,
                cause: if before.vocation() == "none" {
                    crate::durability::character_build::BuildCause::VocationChoice
                } else {
                    crate::durability::character_build::BuildCause::VocationTrial
                },
                before,
                after: after.clone(),
                pruned_stance: None,
            },
            &formula,
            None,
        )
        .await
        .map_err(debug)?;
    }
    slot.commit_experience(
        owner.root,
        owner.character,
        owner.holder,
        fence,
        crate::durability::character_progression::ExperienceAwardRequest {
            occurrence:
                crate::durability::character_progression::ExperienceRewardOccurrence::from_bytes(
                    id(seed + 10),
                )
                .map_err(debug)?,
            amount: oteryn_simulation_determinism::ExactI64::new(experience),
            context: binding.context.clone(),
            policy_revision: binding.policy_revision.clone(),
            reward_revision: binding.reward_revision.clone(),
            policy: binding.policy.clone(),
        },
        None,
    )
    .await
    .map_err(debug)?;
    let crate::gameplay_transport::CastFactsLoad::Ready { facts, .. } =
        crate::gameplay_transport::load_character_cast_facts(
            owner.root,
            owner.character,
            fence.character_id,
        )
        .await
    else {
        return Err("official classed Character facts".into());
    };
    Ok((facts, after))
}

pub(super) async fn initialize_party_source_map<'a>(
    owner: &mut crate::gameplay_transport::ComposedFreshAdmission<'a, '_, '_>,
    room: &'a crate::content::QualifiedNativeEntryRoom,
    qualified: Option<&'a crate::content::QualifiedNativeEntryRoom>,
) {
    owner.rooms = crate::gameplay_transport::SeamRooms::new(qualified, Some(room));
    assert!(owner.ensure_source_map_initialized().await);
}
