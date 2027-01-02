use super::equipment_mods_fixtures;
use crate::bestiary_postgres_harness::{
    self as fixture, CHANNEL, Harness, TestResult, WORLD, debug, id,
};
use crate::foundation::{
    ChannelId, ChannelRuntimeV1, ExactActorRef, GameSessionId, MovementLocalPosition, WorldId,
};
use crate::gameplay_transport::connection::{
    AdmittedSession, FirstEntryOutcome, SessionContinuity,
};
use oteryn_gameplay_content::content::channel_content_pin::ChannelContentPin;
use oteryn_gameplay_entities::content_adapters::NativeGameplayRuntimeExt;
use oteryn_gameplay_foundation::scheduled_events::{Schedule, test_clock};
use std::time::Duration;
use tokio::sync::Mutex;

#[path = "client_e2e/c01.rs"]
mod c01;
#[path = "client_e2e/c03.rs"]
mod c03;

#[test]
fn worn_perfect_shot_leech_is_saved_after_a_framed_attack_and_reflection() -> TestResult {
    run(
        "f_c03_native",
        stringify!(worn_perfect_shot_leech_is_saved_after_a_framed_attack_and_reflection),
        Case::SwingAndReflection,
    )
}

#[test]
fn stale_defender_and_replayed_reflection_cannot_damage_the_source() -> TestResult {
    run(
        "f_c03_refusals",
        stringify!(stale_defender_and_replayed_reflection_cannot_damage_the_source),
        Case::ReflectionRefusals,
    )
}

#[test]
fn critical_and_amplified_fatal_precede_conversion_armor_and_capped_leech() -> TestResult {
    run(
        "f_c03_fatal_conversion",
        stringify!(critical_and_amplified_fatal_precede_conversion_armor_and_capped_leech),
        Case::FatalConversion,
    )
}

#[test]
fn ranged_miss_restores_no_health_or_mana() -> TestResult {
    run(
        "f_c03_miss",
        stringify!(ranged_miss_restores_no_health_or_mana),
        Case::Miss,
    )
}

#[test]
fn physical_immunity_blocks_perfect_shot_damage_and_leech() -> TestResult {
    run(
        "f_c03_immunity",
        stringify!(physical_immunity_blocks_perfect_shot_damage_and_leech),
        Case::Immune,
    )
}

#[test]
fn cleave_hits_legal_flank_and_leaves_protection_zone_neighbour_untouched() -> TestResult {
    run(
        "f_c03_cleave",
        stringify!(cleave_hits_legal_flank_and_leaves_protection_zone_neighbour_untouched),
        Case::IllegalCleave,
    )
}

#[test]
fn reconnect_after_unread_reflected_kill_replays_intent_without_another_reward() -> TestResult {
    run(
        "f_c03_unread_kill",
        stringify!(reconnect_after_unread_reflected_kill_replays_intent_without_another_reward),
        Case::LostAck,
    )
}

#[derive(Clone, Copy)]
enum Case {
    ClientMelee,
    ClientLeech,
    SwingAndReflection,
    ReflectionRefusals,
    FatalConversion,
    Miss,
    Immune,
    IllegalCleave,
    LostAck,
}

fn client_melee(name: &'static str) -> TestResult {
    run("client_e2e_c01", name, Case::ClientMelee)
}

fn client_leech(name: &'static str) -> TestResult {
    run("client_e2e_c03", name, Case::ClientLeech)
}

fn run(tag: &'static str, name: &'static str, case: Case) -> TestResult {
    let Some(admin) = fixture::configured_admin() else {
        return Ok(());
    };
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || {
            let _clock = test_clock::set(Schedule::default(), 0);
            fixture::runtime()
                .map_err(|error| error.to_string())?
                .block_on(async move {
                    let h = Harness::create_with_admission_seed(
                        admin,
                        tag,
                        false,
                        !matches!(case, Case::LostAck),
                    )
                    .await?;
                    let result = exercise(&h, case).await;
                    h.cleanup().await?;
                    result?;
                    println!("POSTGRES_CASE_COMPLETED {name}");
                    Ok::<_, Box<dyn std::error::Error>>(())
                })
                .map_err(|error| error.to_string())
        })?
        .join()
        .map_err(|_| "C03 PostgreSQL thread panicked")?
        .map_err(Into::into)
}

async fn exercise(h: &Harness, case: Case) -> TestResult {
    let world = WorldId::decode(&id(WORLD)).map_err(debug)?;
    let (controller, pin) = equipment_mods_fixtures::activate(world)?;
    let now: i64 =
        sqlx::query_scalar("SELECT floor(extract(epoch FROM clock_timestamp()))::bigint")
            .fetch_one(&h.pool)
            .await?;
    use super::house_transfer_fixtures::RecoverySource;
    use crate::durability::fresh_admission::FreshAdmissionStore;

    let source = if matches!(case, Case::LostAck) {
        let source = RecoverySource::start_on(&h.root, &h.node, None).await?;
        super::house_transfer_fixtures::prepare_owned_session_on(&h.root, &h.node, &h.pool).await?;
        Some(source)
    } else {
        None
    };
    const FRESH_PLAYER_ACCOUNT: u8 = 62;
    let first = if source.is_some() {
        FreshAdmissionStore::from_root(h.root.clone())
            .current_session(GameSessionId::decode(&id(fixture::SESSION)).map_err(debug)?)
            .await?
    } else {
        crate::world_party_runtime_postgres_cases::committed_fresh_player(h, 60, FRESH_PLAYER_ACCOUNT, 70, now)
            .await?
    };
    let seal = h.recovery.seal_current().map_err(debug)?;
    let recovery = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let channel = ChannelId::decode(&id(CHANNEL)).map_err(debug)?;
    let active = controller.active().ok_or("active")?;
    let native = active.native_gameplay().ok_or("native")?;
    let room = pin.qualified_room().clone();
    let position = MovementLocalPosition {
        x: 2,
        y: 11,
        floor: -7,
    };
    let pin = ChannelContentPin::from_activation(
        world,
        pin.activation_sequence(),
        pin.identity().server_artifact_digest(),
        pin.identity().client_artifact_digest(),
        pin.frame_binding().digest(),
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
    if matches!(case, Case::Immune) {
        let mut policy = native
            .policies()
            .policies()
            .iter()
            .find(|policy| policy.definition_key == "oteryn:creature.cave_rat")
            .ok_or("cave rat policy")?
            .as_ref()
            .clone();
        policy.damage_immunities.push("physical".to_owned());
        let policies =
            crate::content::creature_policy::CompiledCreaturePolicies::from_active_artifact(
                native.source_digest(),
                vec![policy],
            )
            .map_err(debug)?;
        runtime
            .install_companion_policies(policies)
            .map_err(debug)?;
    } else {
        native
            .install_companion_policies(&mut runtime)
            .map_err(debug)?;
    }

    let policy = runtime
        .companion_policy("oteryn:creature.cave_rat")
        .map_err(debug)?;
    let mut sources = vec![(
        vec![(1, 11, -7)],
        60_000,
        5_000,
        "oteryn:creature.cave_rat".to_owned(),
        u64::try_from(policy.maximum_health)?,
    )];
    if matches!(case, Case::IllegalCleave) {
        // Same two directional flanks, with the northern one on the Thalom PZ stair.
        for y in [10, 12] {
            sources.push((
                vec![(1, y, -7)],
                60_000,
                5_000,
                "oteryn:creature.cave_rat".to_owned(),
                u64::try_from(policy.maximum_health)?,
            ));
        }
    }
    runtime.realize_activation_spawns(sources).map_err(debug)?;
    let session = first.current_game_session_id();
    let reservation = runtime.reserve_fresh_session(session).map_err(debug)?;
    let actor = runtime.commit_fresh_session(reservation).map_err(debug)?;
    let character = first.current_character_lease().character_id();
    runtime
        .bind_attacker_lease(actor, session, first.current_character_lease())
        .map_err(debug)?;
    runtime
        .initialize_first_entry_position(actor)
        .map_err(debug)?;
    sqlx::query("INSERT INTO game_character_equipment_state(character_id,revision) VALUES(encode($1,'hex')::uuid,1)")
        .bind(character.as_bytes().as_slice()).execute(&h.pool).await?;
    let creature = runtime
        .visible_entities()
        .creatures
        .into_iter()
        .find(|row| {
            runtime
                .read_actor_position(row.actor)
                .is_ok_and(|position| position.position().y == 11)
        })
        .ok_or("primary rat")?;
    let rat = oteryn_protocol_oteryn::world_spatial_entities::EntityRef {
        identity: creature.actor.placement_identity(),
        generation: creature.generation,
    };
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
        vec![rustls::pki_types::CertificateDer::from(include_bytes!("../../../../../../apps/game-server/tests/support/spell-save-tls-fixture/ca.der").to_vec())],
        vec![rustls::pki_types::CertificateDer::from(include_bytes!("../../../../../../apps/game-server/tests/support/spell-save-tls-fixture/client.der").to_vec())],
        rustls::pki_types::PrivateKeyDer::try_from(include_bytes!("../../../../../../apps/game-server/tests/support/spell-save-tls-fixture/client-key.der").to_vec())?).map_err(debug)?;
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
    if let Some(source) = &source {
        owner.evidence = &source.evidence;
    }
    owner.active_generation = Some(active);
    owner.rooms = crate::gameplay_transport::composed_test_owner::test_rooms(None, Some(&room));
    owner.clock_origin = std::time::Instant::now()
        .checked_sub(Duration::from_secs(60))
        .ok_or("clock")?;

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
    let (facts, build) =
        super::character_build_fixtures::initialize_build(&owner, session, "monk", 90).await?;
    {
        let runtime = owner.runtime.lock().await;
        let mut states = owner.states.spell_states.lock().await;
        assert!(
            states
                .initialize(&runtime, actor, session, facts, (0, 0), owner.owner_now())
                .is_some()
        );
        assert!(states.load_owned_build(&runtime, actor, session, &build));
        let state = states.get_mut(&runtime, actor, session).ok_or("vitals")?;
        if !matches!(case, Case::ClientMelee) {
            state.facts.level = 1;
        }
        state.restore_saved_vitals(1, 0);
    }
    // Test custody provisioning only. All tested reads, installation and damage use real owners.
    let mut tx = h.pool.begin().await?;
    sqlx::query("SET LOCAL session_replication_role=replica")
        .execute(&mut *tx)
        .await?;
    let (weapon, quantity) = if matches!(case, Case::IllegalCleave | Case::ClientMelee) {
        ("oteryn:item.tibia.i3264", 1_i64)
    } else {
        ("oteryn:item.tibia.i2992", 100)
    };
    for (seed, key, slot, tier, quantity) in [
        (112_u8, weapon, 6_i16, 0_i16, quantity),
        (114, "oteryn:item.tibia.i6529", 4, 10, 1),
    ] {
        sqlx::query("INSERT INTO game_item_instances(item_instance_id,world_id,definition_family,definition_production_key,definition_revision_ref,quantity,lifecycle,minted_transaction_id) VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,'Item',$3,'definition-r1',$4,1,encode($1,'hex')::uuid)")
            .bind(id(seed).as_slice()).bind(id(42).as_slice()).bind(key).bind(quantity).execute(&mut *tx).await?;
        sqlx::query("INSERT INTO game_character_equipment_slots(character_id,world_id,slot,item_instance_id,placed_transaction_id) VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,$3,encode($4,'hex')::uuid,encode($4,'hex')::uuid)")
            .bind(character.as_bytes().as_slice()).bind(id(42).as_slice()).bind(slot).bind(id(seed).as_slice()).execute(&mut *tx).await?;
        if tier > 0 {
            sqlx::query("INSERT INTO game_item_tiers(item_instance_id,tier) VALUES(encode($1,'hex')::uuid,$2)").bind(id(seed).as_slice()).bind(tier).execute(&mut *tx).await?;
        }
    }

    tx.commit().await?;

    let effects = owner
        .read_admission_effects(session)
        .await
        .map_err(|_| "equipment")?;
    {
        let mut runtime = owner.runtime.lock().await;
        owner
            .install_admission_suppressions(&runtime, actor, session, effects)
            .await
            .ok_or("install")?;
        runtime
            .set_test_creature_health(creature.actor, 10_000)
            .map_err(debug)?;
    }
    match case {
        Case::ClientMelee | Case::ClientLeech => {
            use crate::gameplay_transport::{
                capabilities::{PRODUCTION_OFFERED_CAPABILITIES, SelectedCapabilities},
                connection::ControllerBinding,
            };
            let admitted = AdmittedSession {
                game_session_id: session,
                world_id: world,
                channel_id: channel,
                runtime_actor: Some(actor),
                first_entry: FirstEntryOutcome::Positioned,
                controller: first.current_transport().map(|transport| ControllerBinding {
                    transport,
                    account_id: id(FRESH_PLAYER_ACCOUNT),
                }),
                item_fence: crate::gameplay_transport::item_fence_of(first),
                continuity: SessionContinuity {
                    selected_capabilities: SelectedCapabilities::select(
                        PRODUCTION_OFFERED_CAPABILITIES,
                        &[6, 17],
                    )
                    .ok_or("attack capabilities")?,
                    ..SessionContinuity::FRESH
                },
            };
            if matches!(case, Case::ClientMelee) {
                return c01::exercise(h, &owner, admitted, rat, creature.actor).await;
            }
            let fence = owner
                .current_quest_fence(session)
                .await
                .map_err(|_| "fence")?
                .ok_or("fence")?;
            assert!(owner.track_restored(
                session,
                actor,
                &crate::gameplay_transport::last_position::AdmissionPosition::FirstLogin,
                fence,
            ));
            let paid = c03::exercise(&owner, admitted, rat).await?;
            assert_eq!(owner.write_due_last_positions(true).await, 0);
            let saved: (i32, i32) = sqlx::query_as(
                "SELECT health,mana FROM game_character_last_positions WHERE character_id=encode($1,'hex')::uuid",
            )
            .bind(character.as_bytes().as_slice())
            .fetch_one(&h.pool)
            .await?;
            assert_eq!(saved, (i32::try_from(paid.0)?, i32::try_from(paid.1)?));
            return Ok(());
        }
        Case::ReflectionRefusals => {
            return reflection_refusals(&owner, h, actor, session, creature.actor).await;
        }
        Case::FatalConversion => {
            return fatal_conversion(&mut owner, actor, session, creature.actor, rat).await;
        }
        Case::Miss | Case::Immune => {
            return refused_damage(&owner, h, actor, session, (creature.actor, rat), case).await;
        }
        Case::IllegalCleave => {
            return illegal_cleave(&mut owner, actor, session, rat).await;
        }
        Case::LostAck => {
            use crate::gameplay_transport::capabilities::SelectedCapabilities;
            use crate::gameplay_transport::connection::{
                ControllerBinding, FreshAdmissionAuthority,
            };
            let mut admitted = AdmittedSession {
                game_session_id: session,
                world_id: world,
                channel_id: channel,
                runtime_actor: Some(actor),
                first_entry: FirstEntryOutcome::Positioned,
                controller: Some(ControllerBinding {
                    transport: first.current_transport().ok_or("controller transport")?,
                    account_id: id(40),
                }),
                item_fence: crate::gameplay_transport::item_fence_of(first),
                continuity: SessionContinuity::FRESH,
            };
            admitted.continuity.selected_capabilities =
                SelectedCapabilities::select(owner.offered_capabilities(), &[6, 17])
                    .ok_or("attack capabilities")?;
            return reflected_kill_with_unread_reply(
                &owner,
                h,
                admitted,
                (actor, creature.actor),
                rat,
            )
            .await;
        }
        Case::SwingAndReflection => {}
    }
    let fence = owner
        .current_quest_fence(session)
        .await
        .map_err(|_| "fence")?
        .ok_or("fence")?;
    assert!(owner.track_restored(
        session,
        actor,
        &crate::gameplay_transport::last_position::AdmissionPosition::FirstLogin,
        fence
    ));
    assert_eq!(owner.write_due_last_positions(true).await, 0);
    let saved_vitals = || async {
        sqlx::query_as::<_, (Option<i32>, Option<i32>)>("SELECT health,mana FROM game_character_last_positions WHERE character_id=encode($1,'hex')::uuid")
            .bind(character.as_bytes().as_slice()).fetch_one(&h.pool).await
    };
    assert_eq!(saved_vitals().await?, (Some(1), Some(0)));
    let (_, starting_vitals) =
        crate::gameplay_transport::connection::FreshAdmissionAuthority::observe_vitals(
            &owner, actor, session,
        )
        .await
        .ok_or("vitals before swing")?;

    equipment_mods_fixtures::framed_target(&owner, actor, session, rat).await?;
    owner.refresh_attack_weapon(actor, session).await;
    let recording = if let Some(directory) = std::env::var_os("OTERYN_C03_CAPTURE_DIR") {
        // The ordinary attack refresh writes the same encoded CombatStats read by the tab route.
        let offence = sqlx::query_scalar::<_, Vec<u8>>(
            "SELECT offence FROM game_character_cyclopedia_combat WHERE character_id=encode($1,'hex')::uuid",
        ).bind(character.as_bytes().as_slice()).fetch_one(&h.pool).await?;
        Some((std::path::PathBuf::from(directory), offence))
    } else {
        None
    };

    owner.drain_auto_attacks().await;
    let health_after = owner
        .runtime
        .lock()
        .await
        .live_creature_health(creature.actor)
        .ok_or("living target")?;
    let damage = u32::try_from(10_000 - health_after)?;
    // Crystal 201189f8 weapons.cpp:608-656,782-806 adds the exact-range
    // bonus after block. A level-one snowball has zero pre-modifier damage.
    assert_eq!(damage, 42);
    let (_, vitals) =
        crate::gameplay_transport::connection::FreshAdmissionAuthority::observe_vitals(
            &owner, actor, session,
        )
        .await
        .ok_or("vitals")?;
    let (_, feedback) =
        crate::gameplay_transport::connection::FreshAdmissionAuthority::observe_sounds(
            &owner, actor, session, 0,
        )
        .await
        .ok_or("combat feedback")?;
    assert!(
        feedback.iter().any(|event| matches!(
            event.kind,
            oteryn_protocol_oteryn::presentation::PresentationEventKind::Sound {
                cue_id: 15,
                secondary_cue_id: 8,
                source: oteryn_protocol_oteryn::presentation::PresentationSource::Own,
                ..
            }
        )),
        "throwing hit emits its own combat sound"
    );
    if let Some((directory, offence)) = recording {
        record_client_swing(&offence, &starting_vitals, &vitals, &feedback, &directory)?;
    }
    let recovery = damage.div_ceil(2);
    let expected = (
        (1 + recovery).min(vitals.max_health),
        recovery.min(vitals.max_mana),
    );
    assert_eq!((vitals.health, vitals.mana), expected);
    assert_eq!(owner.write_due_last_positions(true).await, 0);
    assert_eq!(
        saved_vitals().await?,
        (
            Some(i32::try_from(expected.0)?),
            Some(i32::try_from(expected.1)?)
        )
    );
    let quantity: i64 = sqlx::query_scalar(
        "SELECT quantity FROM game_item_instances WHERE item_instance_id=encode($1,'hex')::uuid",
    )
    .bind(id(112).as_slice())
    .fetch_one(&h.pool)
    .await?;
    assert_eq!(quantity, 99, "one swing spends one projectile");
    // Crystal 201189f8 game.cpp:7296-7320,7964-7998: physical reflection
    // runs before the mana shield and commits damage to the attacking creature.
    {
        let mut runtime = owner.runtime.lock().await;
        crate::gameplay_transport::drive_owner_spawns(&mut runtime, owner.owner_now().get());
        let mut states = owner.states.spell_states.lock().await;
        let state = states
            .get_mut(&runtime, actor, session)
            .ok_or("shield vitals")?;
        state.restore_saved_vitals(state.facts.max_health, state.facts.max_mana);
        state.install_equipped_mana_shield(true);
    }
    // A fully blocked bite still deals flat reflection. Leave the source at
    // its high fixture health until a real hit has exercised the shield.
    for _ in 0..16 {
        owner.drain_monster_melee().await;
        let spent = {
            let runtime = owner.runtime.lock().await;
            let states = owner.states.spell_states.lock().await;
            let state = states.get(&runtime, actor, session).ok_or("shield vitals")?;
            state.vitals().mana < state.facts.max_mana
        };
        owner.clock_origin -= Duration::from_secs(3);
        if spent {
            break;
        }
    }
    {
        let mut runtime = owner.runtime.lock().await;
        let states = owner.states.spell_states.lock().await;
        let state = states.get(&runtime, actor, session).ok_or("shield vitals")?;
        assert!(
            state.vitals().mana < state.facts.max_mana,
            "shield spent mana before lethal reflection"
        );
        runtime
            .set_test_creature_health(creature.actor, 1)
            .map_err(debug)?;
    }
    let reward_count = || async {
        sqlx::query_scalar::<_, i64>("SELECT count(*) FROM game_character_xp_receipts WHERE character_id=encode($1,'hex')::uuid")
            .bind(character.as_bytes().as_slice()).fetch_one(&h.pool).await
    };
    assert_eq!(reward_count().await?, 0);
    for _ in 0..16 {
        owner.drain_monster_melee().await;
        if owner
            .runtime
            .lock()
            .await
            .live_creature_health(creature.actor)
            .is_none()
        {
            break;
        }
        owner.clock_origin -= Duration::from_secs(3);
    }
    assert_eq!(
        owner
            .runtime
            .lock()
            .await
            .live_creature_health(creature.actor),
        None,
        "reflection kills the source without another player swing"
    );
    let (_, shielded) =
        crate::gameplay_transport::connection::FreshAdmissionAuthority::observe_vitals(
            &owner, actor, session,
        )
        .await
        .ok_or("shielded vitals")?;
    assert_eq!(shielded.health, shielded.max_health);
    assert!(
        shielded.mana < shielded.max_mana,
        "the incoming hit spent shield mana"
    );
    assert_eq!(owner.write_due_last_positions(true).await, 0);
    assert_eq!(
        saved_vitals().await?,
        (
            Some(i32::try_from(shielded.health)?),
            Some(i32::try_from(shielded.mana)?)
        )
    );
    for _ in 0..8 {
        if owner.drain_kill_rewards(session).await
            == crate::gameplay_transport::kill_reward::DrainOutcome::Drained
        {
            break;
        }
    }
    assert_eq!(reward_count().await?, 1);
    assert_eq!(
        owner.drain_kill_rewards(session).await,
        crate::gameplay_transport::kill_reward::DrainOutcome::Drained
    );
    assert_eq!(reward_count().await?, 1);
    Ok(())
}

async fn reflection_refusals(
    owner: &crate::gameplay_transport::ComposedFreshAdmission<'_, '_, '_>,
    h: &Harness,
    defender: ExactActorRef,
    session: GameSessionId,
    source: ExactActorRef,
) -> TestResult {
    use crate::ability::creature_bite::CreatureBiteVitals;
    use crate::foundation::owner_timer::SemanticTimeMicros;
    use oteryn_protocol_oteryn::attack::AttackIntentDisposition;

    let mut runtime = owner.runtime.lock().await;
    let mut states = owner.states.spell_states.lock().await;
    let before = states
        .get(&runtime, defender, session)
        .ok_or("defender vitals")?
        .vitals();
    let now = SemanticTimeMicros::from_micros(owner.owner_now().get());
    // Elementless effects skip reflection even with a magnitude and an equipped reflector.
    assert!(states.reflect_equipment_damage(
        &mut runtime,
        source,
        defender,
        session,
        None,
        100,
        b"c03-elementless",
        now,
    ));
    assert_eq!(runtime.live_creature_health(source), Some(10_000));
    assert_eq!(
        states
            .get(&runtime, defender, session)
            .ok_or("defender vitals")?
            .vitals(),
        before
    );

    // Crystal 201189f8 game.cpp:7964-7998 caps reflection to 1% of source maximum,
    // rounded up. The repeated source clock cannot apply a second leaf hit.
    let maximum = u64::try_from(
        runtime
            .companion_snapshot(source)
            .map_err(debug)?
            .maximum_health,
    )?;
    let after_reflection = Some(10_000 - maximum.div_ceil(100));
    for _ in 0..2 {
        assert!(states.reflect_equipment_damage(
            &mut runtime,
            source,
            defender,
            session,
            Some("physical"),
            100,
            b"c03-replay",
            now,
        ));
        assert_eq!(runtime.live_creature_health(source), after_reflection);
        assert_eq!(
            states
                .get(&runtime, defender, session)
                .ok_or("defender vitals")?
                .vitals(),
            before
        );
    }
    runtime
        .remove_terminal_session(session, defender)
        .map_err(debug)?;
    let replacement_session = GameSessionId::decode(&id(71)).map_err(debug)?;
    let reserved = runtime
        .reserve_fresh_session(replacement_session)
        .map_err(debug)?;
    let replacement = runtime.commit_fresh_session(reserved).map_err(debug)?;
    assert_ne!(replacement, defender);
    assert!(!states.reflect_equipment_damage(
        &mut runtime,
        source,
        defender,
        session,
        Some("physical"),
        100,
        b"c03-stale",
        now,
    ));
    assert_eq!(runtime.live_creature_health(source), after_reflection);
    drop(states);
    drop(runtime);
    assert_eq!(
        owner
            .select_attack_target(defender, session, 30, None)
            .await,
        AttackIntentDisposition::Rejected,
    );
    owner.drain_auto_attacks().await;
    let (projectiles, receipts): (i64, i64) = sqlx::query_as(
        "SELECT quantity, (SELECT count(*) FROM game_character_xp_receipts) FROM game_item_instances WHERE item_instance_id=encode($1,'hex')::uuid",
    ).bind(id(112).as_slice()).fetch_one(&h.pool).await?;
    assert_eq!((projectiles, receipts), (100, 0));
    Ok(())
}

async fn fatal_conversion(
    owner: &mut crate::gameplay_transport::ComposedFreshAdmission<'_, '_, '_>,
    actor: ExactActorRef,
    session: GameSessionId,
    source: ExactActorRef,
    target: oteryn_protocol_oteryn::world_spatial_entities::EntityRef,
) -> TestResult {
    use crate::content::ProjectV2RangedElement;
    use crate::gameplay_transport::connection::FreshAdmissionAuthority;
    use oteryn_gameplay_combat_rules::attack::AttackConstants;
    use oteryn_gameplay_combat_rules::resolution::{
        creature_damage_response, swing_draw, swing_mitigated,
    };
    use oteryn_protocol_oteryn::attack::AttackIntentDisposition;
    use oteryn_simulation_determinism::GameplayDecisionRoot;

    let constants = AttackConstants::checked_in().ok_or("attack constants")?;
    let root = GameplayDecisionRoot::from_bytes(
        owner
            .runtime
            .lock()
            .await
            .content_pin()
            .server_artifact_digest(),
    );
    // Crystal 201189f8 combat.cpp:2724-2742 and TibiaWiki Exaltation Forge:
    // 20 level damage receives 110% extra critical damage, then round(42 * .6).
    // Tier 10 succeeds above its unamplified threshold of 905 only with tier 10 boots.
    // Canary combat.cpp:942-979 splits post-extension physical damage before armor.
    // 67 converts to 33 physical and 33 fire with independent integer truncation.
    let mut command = 30;
    for capped in [false, true] {
        let chosen = (command..command + 1000)
            .find(|candidate| {
                swing_draw(
                    &root,
                    actor.placement_identity(),
                    (*session.as_bytes(), *candidate),
                    0,
                    b"fatal-hit",
                    "attack.fatal-hit",
                    0,
                    10_000,
                )
                .is_some_and(|roll| (905..=1424).contains(&roll))
            })
            .ok_or("roll inside amplified-only fatal range")?;
        command = chosen + 1;
        let now = owner.owner_now();
        let (expected_damage, before) = {
            let mut runtime = owner.runtime.lock().await;
            runtime
                .set_test_creature_health(source, 10_000)
                .map_err(debug)?;
            let snapshot = runtime.companion_snapshot(source).map_err(debug)?;
            let policy = &snapshot.state.policy;
            let armored = swing_mitigated(
                &root,
                constants,
                actor.placement_identity(),
                (*session.as_bytes(), chosen),
                0,
                33,
                None,
                policy.armor.ok_or("cave rat armor")?,
            )
            .ok_or("reference armored physical damage")?;
            let physical =
                creature_damage_response(policy, armored, "physical").ok_or("physical")?;
            let fire = creature_damage_response(policy, 33, "fire").ok_or("fire")?;
            let mut states = owner.states.spell_states.lock().await;
            let state = states
                .get_mut(&runtime, actor, session)
                .ok_or("swing vitals")?;
            state.facts.level = 100;
            let mut offence = state.equipped_offence();
            offence.weapon_tier = 10;
            offence.elemental_conversion = Some((ProjectV2RangedElement::Fire, 50));
            state.install_equipped_offence(offence);
            if capped {
                state.restore_saved_vitals(state.facts.max_health - 1, state.facts.max_mana - 1);
            } else {
                state.restore_saved_vitals(1, 0);
            }
            assert!(state.owned_conditions().accepts_time(now.get()));
            (u32::try_from(physical + fire + 42)?, state.vitals())
        };
        assert_eq!(
            owner
                .select_attack_target(actor, session, chosen, Some(target))
                .await,
            AttackIntentDisposition::Ok
        );
        owner.refresh_attack_weapon(actor, session).await;
        owner.drain_auto_attacks().await;
        let health = owner
            .runtime
            .lock()
            .await
            .live_creature_health(source)
            .ok_or("living target")?;
        assert_eq!(10_000 - health, u64::from(expected_damage));
        let (_, after) = owner
            .observe_vitals(actor, session)
            .await
            .ok_or("swing reply vitals")?;
        let leeched = expected_damage.div_ceil(2);
        assert_eq!(
            (after.health, after.mana),
            (
                (before.health + leeched).min(before.max_health),
                (before.mana + leeched).min(before.max_mana),
            )
        );
        owner.clock_origin -= Duration::from_secs(3);
    }
    Ok(())
}

async fn refused_damage(
    owner: &crate::gameplay_transport::ComposedFreshAdmission<'_, '_, '_>,
    h: &Harness,
    actor: ExactActorRef,
    session: GameSessionId,
    (creature, target): (
        ExactActorRef,
        oteryn_protocol_oteryn::world_spatial_entities::EntityRef,
    ),
    case: Case,
) -> TestResult {
    use crate::gameplay_transport::connection::FreshAdmissionAuthority;
    use oteryn_gameplay_combat_rules::resolution::swing_draw;
    use oteryn_protocol_oteryn::attack::AttackIntentDisposition;
    use oteryn_simulation_determinism::GameplayDecisionRoot;

    let (command, before) = {
        let runtime = owner.runtime.lock().await;
        let root = GameplayDecisionRoot::from_bytes(runtime.content_pin().server_artifact_digest());
        let mut states = owner.states.spell_states.lock().await;
        let state = states
            .get_mut(&runtime, actor, session)
            .ok_or("swing vitals")?;
        state.facts.level = 100;
        let command = if matches!(case, Case::Miss) {
            // Keep critical/leech worn and choose a draw outside the snowball's 75% hit cap.
            let mut offence = state.equipped_offence();
            offence.perfect_shot.clear();
            state.install_equipped_offence(offence);
            (30..1030)
                .find(|command| {
                    swing_draw(
                        &root,
                        actor.placement_identity(),
                        (*session.as_bytes(), *command),
                        0,
                        b"hit-chance",
                        "attack.hit-chance",
                        0,
                        99,
                    )
                    .is_some_and(|roll| roll >= 75)
                })
                .ok_or("miss roll")?
        } else {
            assert_eq!(state.equipped_offence().perfect_damage(1, 0), 42);
            30
        };
        (command, state.vitals())
    };
    assert_eq!(
        owner
            .select_attack_target(actor, session, command, Some(target))
            .await,
        AttackIntentDisposition::Ok
    );
    owner.refresh_attack_weapon(actor, session).await;
    owner.drain_auto_attacks().await;
    assert_eq!(
        owner.runtime.lock().await.live_creature_health(creature),
        Some(10_000)
    );
    let (_, after) = owner
        .observe_vitals(actor, session)
        .await
        .ok_or("swing reply vitals")?;
    assert_eq!(
        after, before,
        "the accepted target intent produced no modifier recovery"
    );
    let (quantity, rewards): (i64, i64) = sqlx::query_as(
        "SELECT quantity, (SELECT count(*) FROM game_character_xp_receipts) FROM game_item_instances WHERE item_instance_id=encode($1,'hex')::uuid",
    ).bind(id(112).as_slice()).fetch_one(&h.pool).await?;
    assert_eq!(
        (quantity, rewards),
        (99, 0),
        "one ordinary shot cost and no kill reward"
    );
    Ok(())
}

async fn illegal_cleave(
    owner: &mut crate::gameplay_transport::ComposedFreshAdmission<'_, '_, '_>,
    actor: ExactActorRef,
    session: GameSessionId,
    target: oteryn_protocol_oteryn::world_spatial_entities::EntityRef,
) -> TestResult {
    let (protected, open) = {
        let mut runtime = owner.runtime.lock().await;
        let visible = runtime.visible_entities();
        let flank = |y| {
            visible
                .creatures
                .iter()
                .find(|row| {
                    runtime
                        .read_actor_position(row.actor)
                        .is_ok_and(|position| position.position().y == y)
                })
                .map(|row| row.actor)
                .ok_or("cleave flank")
        };
        let (protected, open) = (flank(10)?, flank(12)?);
        for creature in [protected, open] {
            runtime
                .set_test_creature_health(creature, 10_000)
                .map_err(debug)?;
        }
        let mut states = owner.states.spell_states.lock().await;
        let state = states
            .get_mut(&runtime, actor, session)
            .ok_or("swing vitals")?;
        state.facts.level = 100;
        assert_eq!(state.equipped_offence().cleave, 10_000);
        (protected, open)
    };
    equipment_mods_fixtures::framed_target(owner, actor, session, target).await?;
    for _ in 0..8 {
        owner.refresh_attack_weapon(actor, session).await;
        owner.drain_auto_attacks().await;
        let runtime = owner.runtime.lock().await;
        assert_eq!(runtime.live_creature_health(protected), Some(10_000));
        if runtime
            .live_creature_health(open)
            .is_some_and(|health| health < 10_000)
        {
            return Ok(());
        }
        drop(runtime);
        owner.clock_origin -= Duration::from_secs(3);
    }
    Err("the unprotected flank never received a cleave".into())
}

async fn reflected_kill_with_unread_reply(
    owner: &crate::gameplay_transport::ComposedFreshAdmission<'_, '_, '_>,
    h: &Harness,
    admitted: AdmittedSession,
    (defender, creature): (ExactActorRef, ExactActorRef),
    target: oteryn_protocol_oteryn::world_spatial_entities::EntityRef,
) -> TestResult {
    use crate::ability::creature_bite::CreatureBiteVitals;
    use crate::foundation::{CommandId, CommandRef, owner_timer::SemanticTimeMicros};
    use crate::gameplay_transport::{
        connection::{
            ConnectionEnd, ControlLossResult, FreshAdmissionAuthority, IDLE_LIVENESS,
            serve_admitted,
        },
        kill_reward::DrainOutcome,
        tcp_tls::write_frame,
    };
    use oteryn_protocol_oteryn::attack::{
        self, AttackIntentDisposition, COMMAND_TYPE_ATTACK_TARGET_INTENT,
    };

    let session = admitted.game_session_id;
    equipment_mods_fixtures::framed_target(owner, defender, session, target).await?;
    owner.refresh_attack_weapon(defender, session).await;
    owner.drain_auto_attacks().await;
    let (_, leeched) = owner
        .observe_vitals(defender, session)
        .await
        .ok_or("leeched vitals")?;
    assert_eq!(leeched.health, 22);
    let command = admitted.continuity.next_command_id;
    assert_eq!(
        owner
            .select_attack_target(defender, session, command, None)
            .await,
        AttackIntentDisposition::Ok
    );

    let payload = attack::encode_attack_target_intent(None).map_err(debug)?;
    let wire = oteryn_protocol_oteryn::encode_client_command(
        admitted.continuity.connection_generation,
        &oteryn_protocol_oteryn::ClientCommandValue {
            command_id: command,
            command_type: COMMAND_TYPE_ATTACK_TARGET_INTENT,
            payload: &payload,
        },
    )?;
    let reference = CommandRef::new(session, CommandId::new(command).map_err(debug)?);
    let ingress = &owner.states.command_ingress;
    ingress.admit(session);
    let (mut server, mut client) = tokio::io::duplex(1 << 20);
    let (end, completed) = tokio::time::timeout(Duration::from_secs(15), async {
        tokio::join!(
            serve_admitted(&mut server, admitted, owner, IDLE_LIVENESS),
            async {
                write_frame(&mut client, &wire).await?;
                while !ingress.original_terminalized(reference) {
                    tokio::task::yield_now().await;
                }
                {
                    let mut runtime = owner.runtime.lock().await;
                    let mut states = owner.states.spell_states.lock().await;
                    runtime
                        .set_test_creature_health(creature, 1)
                        .map_err(debug)?;
                    assert!(states.reflect_equipment_damage(
                        &mut runtime,
                        creature,
                        defender,
                        session,
                        Some("physical"),
                        10,
                        b"c03-unread-reflection",
                        SemanticTimeMicros::from_micros(owner.owner_now().get()),
                    ));
                    assert_eq!(runtime.live_creature_health(creature), None);
                }
                // A normal owner turn publishes the reflected death to the durable reward queue.
                owner.drain_auto_attacks().await;
                // The served connection shares the holder. A drain that meets it defers and
                // leaves the kill queued for the next turn, as the production callers do.
                tokio::time::timeout(std::time::Duration::from_secs(30), async {
                    while owner.drain_kill_rewards(session).await != DrainOutcome::Drained {
                        tokio::task::yield_now().await;
                    }
                })
                .await
                .map_err(|_| "the kill reward drain stayed deferred for 30 s")?;
                drop(client);
                Ok::<_, Box<dyn std::error::Error>>(())
            }
        )
    })
    .await?;
    completed?;
    let ConnectionEnd::AdmittedThenDisconnected(ended) = end else {
        return Err(format!("lost-ack connection ended as {end:?}").into());
    };

    let receipt = || async {
        sqlx::query_scalar::<_, String>(
            "SELECT reward_occurrence_id::text FROM game_character_xp_receipts ORDER BY reward_occurrence_id LIMIT 2",
        ).fetch_all(&h.pool).await
    };
    let (_, before_resume) = owner
        .observe_vitals(defender, session)
        .await
        .ok_or("post-reflection vitals")?;
    let original = receipt().await?;
    assert_eq!(original.len(), 1);
    assert_eq!(
        owner.lose_control(ended, Duration::ZERO, None).await,
        ControlLossResult::Recorded
    );
    let token = super::house_transfer_fixtures::RecoverySource::token(97)?;
    let mut resumed =
        super::house_transfer_fixtures::resume_same_session(owner, session, &token, 97, &[6, 17])
            .await?;
    assert_eq!(resumed.runtime_actor, Some(defender));
    assert_eq!(
        resumed.continuity.connection_generation,
        ended.continuity.connection_generation + 1
    );
    assert_eq!(resumed.continuity.next_command_id, command + 1);
    tokio::time::timeout(
        Duration::from_secs(15),
        super::admitted_wire_fixtures::drive(owner, &mut resumed, async |peer| {
            assert_eq!(
                peer.send(command, COMMAND_TYPE_ATTACK_TARGET_INTENT, &payload)
                    .await?,
                attack::encode_attack_intent_result(AttackIntentDisposition::Ok)
            );
            Ok(())
        }),
    )
    .await??;
    assert!(matches!(
        owner.lose_control(ended, Duration::ZERO, None).await,
        ControlLossResult::Refused | ControlLossResult::NotApplicable
    ));
    assert_eq!(
        owner.drain_kill_rewards(session).await,
        DrainOutcome::Drained
    );
    let current =
        crate::durability::fresh_admission::FreshAdmissionStore::from_root(h.root.clone())
            .current_session(session)
            .await?;
    assert_eq!(
        current.current_connection_generation().get(),
        resumed.continuity.connection_generation
    );
    assert_eq!(
        current.current_transport(),
        resumed.controller.map(|binding| binding.transport)
    );
    assert_eq!(receipt().await?, original);
    let (_, after) = owner
        .observe_vitals(defender, session)
        .await
        .ok_or("replacement vitals")?;
    assert_eq!(
        (after.health, after.mana),
        (before_resume.health, before_resume.mana)
    );
    let quantity: i64 = sqlx::query_scalar(
        "SELECT quantity FROM game_item_instances WHERE item_instance_id=encode($1,'hex')::uuid",
    )
    .bind(id(112).as_slice())
    .fetch_one(&h.pool)
    .await?;
    assert_eq!(quantity, 99, "replay never recharges the shot");
    Ok(())
}

fn record_client_swing(
    offence: &[u8],
    before: &oteryn_protocol_oteryn::actor_spell::ActorVitals,
    after: &oteryn_protocol_oteryn::actor_spell::ActorVitals,
    feedback: &[oteryn_protocol_oteryn::presentation::PresentationEvent],
    directory: &std::path::Path,
) -> TestResult {
    use oteryn_protocol_oteryn as wire;
    use wire::{actor_spell, presentation};

    let [swing] = feedback
        .iter()
        .filter(|event| {
            matches!(
                event.kind,
                presentation::PresentationEventKind::Sound {
                    source: presentation::PresentationSource::Own,
                    cue_id: 15,
                    secondary_cue_id: 8,
                    ..
                }
            )
        })
        .copied()
        .collect::<Vec<_>>()[..]
    else {
        return Err("expected one swing recording".into());
    };
    let start = actor_spell::encode_actor_vitals(before).map_err(debug)?;
    let recovered = actor_spell::encode_actor_vitals(after).map_err(debug)?;
    let presentation = presentation::encode_presentation_batch(&[swing]).map_err(debug)?;
    let result = wire::encode_command_result(1, 1, 1, wire::CommandStatus::Accepted, offence)?;
    let vitals = wire::encode_state_delta(
        1,
        2,
        actor_spell::STATE_DOMAIN_ACTOR_VITALS,
        1,
        2,
        actor_spell::DELTA_TYPE_ACTOR_VITALS_V1,
        &recovered,
    )?;
    let sound = wire::encode_state_delta(
        1,
        3,
        wire::presentation::STATE_DOMAIN_WORLD_PRESENTATION,
        1,
        2,
        wire::presentation::DELTA_TYPE_WORLD_PRESENTATION_BATCH_V1,
        &presentation,
    )?;
    std::fs::create_dir_all(directory)?;
    for (name, bytes) in [
        ("c03-vitals-snapshot.bin", start),
        ("c03-offence-result.bin", result),
        ("c03-swing-vitals.bin", vitals),
        ("c03-swing-feedback.bin", sound),
    ] {
        std::fs::write(directory.join(name), bytes)?;
    }
    Ok(())
}
