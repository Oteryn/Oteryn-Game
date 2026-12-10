//! First-entry relocation and the snapshot served after the placement commits.
use super::character_home_town_fixtures::towns;
use super::f_p20_promotion_wire::{
    Confirmation, assert_old_generation_is_refused, assert_promotion_dialogue, purse, record,
};
use super::fixture::{Harness, debug, fence, id};
use super::house_transfer_fixtures::{RecoverySource, prepare_owned_session_request};
use super::{Dependencies, TestResult, prepare_current_session, reset};
use crate::durability::premium_fence::EntitlementState;
use crate::foundation::{
    AuthenticatedTransportRefV1, CharacterLease, MessageType, MovementLocalPosition,
};
use crate::gameplay_transport::connection::{
    AdmittedSession, ConnectionEnd, FirstEntryOutcome, IDLE_LIVENESS, LogoutReply, serve_admitted,
};
use crate::gameplay_transport::spell_premium_coordinator::{
    RegisteredSpellAccessOwner, SpellPremiumCoordinator, purchase_fixture,
};
use oteryn_gameplay_entities::content_adapters::NativeGameplayRuntimeExt as _;
use oteryn_protocol_oteryn::world_spatial::{ActorPosition, decode_world_spatial};
use oteryn_protocol_oteryn::{decode_snapshot_chunk, decode_wire_envelope};
use tokio::io::AsyncWriteExt;

#[test]
fn renewal_after_edron_relocation_publishes_thais_once() -> TestResult {
    run("p20_renewal_after_relocation", (11, 14), false, true)
}

#[test]
fn wire_promotion_survives_expired_premium_relogin_in_the_thais_temple() -> TestResult {
    run(
        "p20_wire_promotion_then_expired_relogin",
        (11, 14),
        true,
        false,
    )
}

#[test]
fn renewal_before_relocation_publication_and_stale_purchase_replay_settle_once() -> TestResult {
    run("p20_renewal_and_stale_purchase", (11, 14), true, true)
}

#[test]
fn expired_free_town_citizen_keeps_the_home_temple_and_citizenship() -> TestResult {
    run("p20_expired_free_town", (6, 8), false, false)
}

fn run(
    name: &'static str,
    home: (u32, i32),
    buy_promotion: bool,
    renew_after_placement: bool,
) -> TestResult {
    super::kill_reward_e2e_fixtures::scenario_thread::run_async(async move |admin| {
        reset();
        let h = Harness::create_with_admission_seed(admin, name, false, false).await?;
        let result = relocate(&h, home, buy_promotion, renew_after_placement).await;
        let cleanup = h.cleanup().await;
        result.and(cleanup)?;
        println!("POSTGRES_CASE_COMPLETED {name}");
        Ok(())
    })
}

async fn relocate(
    h: &Harness,
    (home_town, home_temple_x): (u32, i32),
    buy_promotion: bool,
    renew_after_placement: bool,
) -> TestResult {
    let source = RecoverySource::start(h).await?;
    let request = if buy_promotion {
        // Production first entry initializes native Prey against a committed world save.
        super::daily_reward_fixtures::epoch(h, 1).await?;
        prepare_owned_session_request(h).await?
    } else {
        prepare_current_session(h).await?
    };
    let seal = h.recovery.seal_current().map_err(debug)?;
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let world_id = fence(1)?.runtime_scope.world_id();
    let (controller, pin) =
        super::death_ml_loss_composed_fixtures::production_generation_with_source(
            world_id,
            "content-1",
            None,
        )?;
    let active = controller.active().ok_or("active generation")?;
    let bundle = world(world_id)?;
    let cells = bundle
        .movement_cells(pin.qualified_room().movement_cells())
        .map_err(debug)?;
    let room = pin
        .qualified_room()
        .bundle_view(
            cells.clone(),
            bundle.frame_binding_digest(world_id),
            bundle.map_revision_digest(),
            crate::content::NativeEntryStart {
                x: 2,
                y: 11,
                floor: 7,
            },
        )
        .ok_or("bundle room")?;
    let channel_pin = crate::foundation::ChannelContentPin::from_activation(
        world_id,
        1,
        pin.identity().server_artifact_digest(),
        pin.identity().client_artifact_digest(),
        room.frame_binding().digest(),
        room.map_revision_digest(),
        (2, 11, 7),
    );
    // Real first entry independently verifies this activation before P20 placement.
    sqlx::query("INSERT INTO game_control_scope_grants VALUES(session_user,encode($1,'hex')::uuid,encode($2,'hex')::uuid,4)")
                .bind(id(42).as_slice()).bind(id(43).as_slice()).execute(&h.pool).await?;
    sqlx::query("SELECT game_content_record_activation(encode($1,'hex')::uuid,encode($2,'hex')::uuid,1,NULL,$3,$4,$5)")
                .bind(id(42).as_slice()).bind(id(43).as_slice())
                .bind(channel_pin.server_artifact_digest().as_slice())
                .bind(channel_pin.client_artifact_digest().as_slice())
                .bind(channel_pin.frame_binding_digest().as_slice()).execute(&h.pool).await?;
    let mut deps = Dependencies::with_content(
        channel_pin,
        room,
        active
            .native_gameplay()
            .ok_or("native")?
            .spell_book()
            .clone(),
    )?;
    deps.combat_room = Some(deps.room.clone());
    active
        .native_gameplay()
        .ok_or("native companion policies")?
        .install_companion_policies(&mut *deps.runtime.lock().await)
        .map_err(debug)?;

    let (consumer, clock, activation, mut proof) = purchase_fixture::current(id(40));
    h.root
        .latch_premium_activation(
            &activation.activation_id,
            activation.switch_over_us,
            activation.switch_over_us + 60_000_000,
        )
        .await?;
    let coordinator = SpellPremiumCoordinator::new(
        consumer.clone(),
        Some(clock),
        Some(activation),
        Some(h.root.clone()),
    );
    let mut owner = deps.owner(h, &authority);
    owner.active_generation = Some(active);
    owner.evidence = &source.evidence;
    owner.movement_cells = (&cells).into();
    owner.premium_coordinator = Some(&coordinator);
    let actor = deps.actor;
    let session = deps.admitted.game_session_id;
    let mut admitted = deps.admitted;
    owner.admit_progression_session(&mut admitted).await;
    let home_temple = MovementLocalPosition {
        x: home_temple_x,
        y: 11,
        floor: 7,
    };
    {
        let mut runtime = deps.runtime.lock().await;
        runtime
            .initialize_admitted_player_position(actor, session, Some(home_temple), false, |cell| {
                cell == home_temple
            })
            .map_err(debug)?;
        runtime
            .bind_attacker_lease(
                actor,
                session,
                CharacterLease::new(
                    crate::foundation::CharacterId::decode(&id(41)).map_err(debug)?,
                    2,
                )
                .map_err(debug)?,
            )
            .map_err(debug)?;
    }
    if buy_promotion {
        super::srx3_activity_source_fixture::prepare_player_with_operation(
            h,
            &owner,
            &mut admitted,
            20,
            "knight",
            request.operation(),
        )
        .await?;
    } else {
        deps.initialize(&owner).await;
    }
    assert_eq!(
        owner.home_town(session, Some((actor, home_town))).await,
        Some(home_town)
    );
    let saved = {
        let runtime = owner.runtime.lock().await;
        owner.placed_record(&runtime, home_temple)
    };
    let fence = owner
        .current_quest_fence(session)
        .await
        .map_err(debug)?
        .ok_or("position fence")?;
    assert_eq!(
        h.root
            .write_character_last_position(
                &authority,
                &h.node,
                fence,
                saved.write_sequence,
                saved.record
            )
            .await?,
        crate::durability::character_last_position::LastPositionWrite::Written
    );
    assert!(owner.premium_gate(id(40)).await.premium_current());

    let purchase_frame = if buy_promotion {
        // The seeded predecessor logs out normally. Both tested entries use ClientBootstrap
        // and fresh transport/session identities accepted by the real admission route.
        assert!(owner.track_restored(
            session,
            actor,
            &crate::gameplay_transport::last_position::AdmissionPosition::FirstLogin,
            fence,
        ));
        admitted.first_entry = FirstEntryOutcome::Positioned;
        admitted.item_fence = Some(fence.item_fence());
        assert_eq!(
            owner.logout_session(admitted).await,
            LogoutReply::Result(oteryn_protocol_oteryn::logout::LogoutResult::Accepted)
        );
        super::item_look_fixtures::seed_main_backpack(h, &[("oteryn:item.tibia.i3043", 5)]).await?;

        let current = wire_login(&owner, 91).await?;
        let actor = current.runtime_actor.ok_or("current Premium actor")?;
        assert_eq!(
            owner
                .runtime
                .lock()
                .await
                .read_actor_position(actor)
                .map_err(debug)?
                .position(),
            home_temple
        );
        assert_eq!(
            owner.home_town(current.game_session_id, None).await,
            Some(home_town)
        );
        let [npc] = super::classic_quests_fixtures::install_with_offsets(
            &owner,
            &current,
            ["oteryn:npc.king_tibianus"],
            Some([(1, 0)]),
        )
        .await?;
        assert_eq!(purse(h).await?, (0, 0, 0, 5));
        let (purchased, purchase_frame) = assert_promotion_dialogue(
            h,
            &owner,
            current,
            npc,
            "Hail King!",
            if renew_after_placement {
                Confirmation::ReplayConfirmed
            } else {
                Confirmation::Current
            },
            "You are now promoted.",
        )
        .await?;
        assert_eq!(purse(h).await?, (1, 1, 1, 3));
        // Crystal 201189f8, data/XML/vocations.xml:62,123: Knight caps at 100 soul,
        // and Elite Knight caps at 200 while the permanent promotion is active.
        assert_soul_maximum(&owner, purchased, 200).await?;
        record_vocation(&owner, purchased, "current-vocation").await?;
        assert_eq!(
            owner.logout_session(purchased).await,
            LogoutReply::Result(oteryn_protocol_oteryn::logout::LogoutResult::Accepted)
        );
        Some(purchase_frame)
    } else {
        None
    };
    consumer.prove_for_test(crate::durability::premium_fence::PremiumEvidence {
        state: EntitlementState::Expired,
        ..proof.clone()
    });

    let pin = deps.runtime.lock().await.content_pin().clone();
    let mut fresh = Dependencies::with_content(pin, deps.room.clone(), deps.spells.clone())?;
    fresh.combat_room = deps.combat_room.clone();
    active
        .native_gameplay()
        .ok_or("native companion policies")?
        .install_companion_policies(&mut *fresh.runtime.lock().await)
        .map_err(debug)?;
    let mut login = fresh.owner(h, &authority);
    login.active_generation = Some(active);
    login.movement_cells = (&cells).into();
    login.premium_coordinator = Some(&coordinator);

    login.evidence = &source.evidence;
    let admitted = if buy_promotion {
        let admitted = wire_login(&login, 92).await?;
        let current_fence = admitted.item_fence.ok_or("expired Premium session fence")?;
        assert!(
            h.root
                .read_promotion_for_session(&authority, &h.node, current_fence)
                .await?
        );
        assert_eq!(
            login
                .states
                .premium_sessions
                .lock()
                .map_err(debug)?
                .1
                .get(&admitted.game_session_id),
            Some(&false)
        );
        assert_soul_maximum(&login, admitted, 100).await?;
        record_vocation(&login, admitted, "expired-vocation").await?;
        admitted
    } else {
        let (outcome, item_fence, _) = Box::pin(login.initialize_first_entry(
            &request,
            session,
            AuthenticatedTransportRefV1::decode(&[9; 16]).map_err(debug)?,
            fresh.actor,
        ))
        .await;
        AdmittedSession {
            first_entry: outcome,
            item_fence,
            ..fresh.admitted
        }
    };
    assert_eq!(admitted.first_entry, FirstEntryOutcome::Positioned);
    // Crystal 201189f8, data-global/scripts/creaturescripts/others/login.lua:5-15,
    // sends an expired Edron citizen to the Thais temple and preserves free-town citizenship.
    // Its data/scripts/creaturescripts/player/login.lua:44-54 suspends promotion on expiry.
    let (expected_town, expected_x, expected_relocations) = match home_town {
        11 => (8, 2, 1),
        6 => (6, 8, 0),
        _ => unreachable!("fixture only places Edron and the free-account control town"),
    };
    let durable: (i32, i32, i32, i16, i64) = sqlx::query_as(
        "SELECT t.town_id, p.tile_x, p.tile_y, p.tile_floor,
                (SELECT count(*) FROM game_character_home_town_receipts
                 WHERE character_id=t.character_id AND town_before=$2 AND town_after=8 AND town_before<>town_after)
         FROM game_character_home_towns t JOIN game_character_last_positions p USING (character_id)
         WHERE t.character_id=encode($1,'hex')::uuid",
    )
    .bind(id(41).as_slice())
    .bind(i32::try_from(home_town)?)
    .fetch_one(&h.pool)
    .await?;
    assert_eq!(
        durable,
        (expected_town, expected_x, 11, 7, expected_relocations)
    );
    // The runtime actor and durable relocation now exist. Renew before the server
    // publishes the snapshot so the transport observes the committed placement.
    if buy_promotion {
        assert!(!login.premium_gate(id(40)).await.premium_current());
        assert_eq!(purse(h).await?, (1, 1, 1, 3));
    }
    if renew_after_placement {
        proof.lifecycle_revision += 1;
        proof.authority_revision += 1;
        consumer.prove_for_test(proof);
        assert!(login.premium_gate(id(40)).await.premium_current());
        if buy_promotion {
            assert_soul_maximum(&login, admitted, 200).await?;
        }
    }

    let (mut server, mut client) = tokio::io::duplex(1 << 20);
    let serving = async {
        let end = serve_admitted(&mut server, admitted, &login, IDLE_LIVENESS).await;
        match end {
            ConnectionEnd::AdmittedThenDisconnected(session) => Ok(session),
            otherwise => Err(format!("relocated connection ended as {otherwise:?}")),
        }
    };
    let reading = async {
        let mut position = None;
        loop {
            let frame = oteryn_session::read_frame(&mut client).await?;
            let envelope = decode_wire_envelope(&frame)?;
            if envelope.message_type() == MessageType::SnapshotCommit {
                break;
            }
            if envelope.message_type() == MessageType::SnapshotChunk {
                for domain in decode_snapshot_chunk(envelope.payload())?.1 {
                    if domain.domain_id == 1 {
                        assert!(position.is_none());
                        record("expired-spawn", domain.payload);
                        position = Some(
                            decode_world_spatial(domain.payload)
                                .map_err(debug)?
                                .actor_position,
                        );
                    }
                }
            }
        }
        assert_eq!(
            position,
            Some(ActorPosition {
                x: expected_x,
                y: 11,
                floor: 7
            })
        );
        client.shutdown().await?;
        Ok::<_, Box<dyn std::error::Error>>(())
    };
    let (disconnected, wire) = tokio::time::timeout(
        std::time::Duration::from_secs(10),
        super::fixture::join_two(serving, reading),
    )
    .await?;
    wire?;
    let disconnected = disconnected?;
    if renew_after_placement && let Some(frame) = purchase_frame {
        assert_old_generation_is_refused(&login, disconnected, &frame).await?;
        assert_eq!(purse(h).await?, (1, 1, 1, 3));
    }
    let relocations: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM game_character_home_town_receipts WHERE town_before=$1 AND town_after=8 AND town_before<>town_after",
    ).bind(i32::try_from(home_town)?).fetch_one(&h.pool).await?;
    assert_eq!(relocations, expected_relocations);
    Ok(())
}

async fn wire_login(
    owner: &crate::gameplay_transport::ComposedFreshAdmission<'_, '_, '_>,
    nonce: u8,
) -> TestResult<AdmittedSession> {
    use crate::foundation::{CharacterId, GameSessionId};
    use crate::gameplay_transport::connection::{ConnectionIdentifiers, admit_frame};
    use oteryn_protocol_oteryn::cyclopedia_character::{
        CAPABILITY_CYCLOPEDIA_CHARACTER_V1, CAPABILITY_CYCLOPEDIA_CHARACTER_VOCATION_V1,
    };
    use oteryn_protocol_oteryn::npc_service::CAPABILITY_NPC_SERVICE_V1;
    use oteryn_protocol_oteryn::{ClientBootstrapValue, encode_client_bootstrap};

    struct Identifiers(u8);
    impl ConnectionIdentifiers for Identifiers {
        fn game_session_id(&self) -> Option<GameSessionId> {
            GameSessionId::decode(&id(self.0)).ok()
        }
        fn transport_ref(&self) -> Option<AuthenticatedTransportRefV1> {
            AuthenticatedTransportRefV1::decode(&[self.0; 16]).ok()
        }
    }

    super::maintain_ready(owner.root).await?;
    let grant = RecoverySource::fresh_token(nonce)?;
    let frame = encode_client_bootstrap(&ClientBootstrapValue {
        schema_revision: 1,
        character_id: CharacterId::decode(&id(41))?,
        admission_material: grant.as_bytes(),
        client_build_id: "p20-promotion-relogin",
        supported_capabilities: &[
            CAPABILITY_NPC_SERVICE_V1,
            CAPABILITY_CYCLOPEDIA_CHARACTER_V1,
            CAPABILITY_CYCLOPEDIA_CHARACTER_VOCATION_V1,
        ],
    })?;
    let (mut server, mut client) = tokio::io::duplex(1 << 20);
    let admitted = Box::pin(admit_frame(&mut server, &frame, owner, &Identifiers(nonce)))
        .await
        .map_err(debug)?;
    assert_eq!(
        admitted.first_entry,
        FirstEntryOutcome::Positioned,
        "ClientBootstrap {nonce} must finish first entry"
    );
    let accepted = oteryn_session::read_frame(&mut client).await?;
    let envelope = decode_wire_envelope(&accepted)?;
    assert_eq!(envelope.message_type(), MessageType::ServerAccepted);
    let accepted = oteryn_protocol_oteryn::decode_server_accepted(envelope.payload())?;
    assert_eq!(accepted.game_session_id, admitted.game_session_id);
    assert_eq!(
        accepted.connection_generation,
        admitted.continuity.connection_generation
    );
    // Admission can retire a holder while cancelling optional join work.
    // The direct fixture has no node maintenance loop to replenish it.
    owner.root.await_ready().await?;
    Ok(admitted)
}

async fn assert_soul_maximum(
    owner: &crate::gameplay_transport::ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
    expected: u32,
) -> TestResult {
    let actor = admitted.runtime_actor.ok_or("soul actor")?;
    let session = admitted.game_session_id;
    let access = owner.refresh_and_apply_spell_access(actor, session).await;
    assert!(!matches!(
        access.as_ref(),
        RegisteredSpellAccessOwner::Unavailable { .. }
    ));
    let runtime = owner.runtime.lock().await;
    let spell = owner.states.spell_states.lock().await;
    let state = spell.get(&runtime, actor, session).ok_or("soul state")?;
    assert_eq!(state.character_facts().max_soul, expected);
    Ok(())
}

async fn record_vocation(
    owner: &crate::gameplay_transport::ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
    label: &str,
) -> TestResult {
    use oteryn_protocol_oteryn::cyclopedia_character::{
        CAPABILITY_CYCLOPEDIA_CHARACTER_VOCATION_V1, COMMAND_TYPE_CYCLOPEDIA_CHARACTER_TAB,
        CharacterTab,
    };
    if std::env::var_os("OTERYN_P20_RECORD").is_none() {
        return Ok(());
    }
    assert!(
        admitted
            .continuity
            .selected_capabilities
            .contains(CAPABILITY_CYCLOPEDIA_CHARACTER_VOCATION_V1)
    );
    let payload = owner
        .cyclopedia_character_wire(
            admitted,
            10,
            COMMAND_TYPE_CYCLOPEDIA_CHARACTER_TAB,
            &[CharacterTab::GeneralStats as u8, 0, 0, 10],
        )
        .await
        .map_err(|()| "Cyclopedia general stats recording refused")?;
    record(label, &payload);
    Ok(())
}

fn world(world: crate::foundation::WorldId) -> TestResult<crate::map::boot::BundleWorld> {
    use oteryn_world_bundle::sector::{Attrs, Item, Tile};
    use oteryn_world_bundle::writer::{
        self, BuildClass, Extent, Family, Identity, Manifest, PaletteEntry, Sector, Terrain,
        TerrainKind,
    };
    let manifest = Manifest {
        subareas: towns(),
        format: writer::FORMAT.into(),
        min_reader_version: writer::VERSION,
        projection_class: "server".into(),
        compiler_version: "p20-renewal-test".into(),
        build_class: BuildClass::Production,
        identity: Identity {
            project_format_version: "OTERYN_WORLD_PROJECT/v2".into(),
            world_schema_version: "world-schema-1".into(),
            content_revision: "rev-1".into(),
            ..Default::default()
        },
        world: Extent {
            min_x: 0,
            min_y: 0,
            max_x: 32,
            max_y: 32,
            floors: vec![-7],
        },
        palette: vec![PaletteEntry {
            family: Family::Terrain,
            key: "oteryn:item.tibia.i100".into(),
            id: 0,
            terrain: Some(Terrain {
                kind: TerrainKind::Ground,
                walkable: Some(true),
                ground_speed: Some(150),
                blocks_projectile: None,
            }),
        }],
        draft_areas: vec![],
        skipped_provisional_keys: vec![],
        dropped_teleports: vec![],
        spawns: Default::default(),
        npcs: Default::default(),
    };
    // The P20 restart case saves a real walkable cell in the premium town, Edron (14, 11).
    let tiles = [(2, 0), (3, 0), (8, 0), (14, 0), (15, 0)]
        .into_iter()
        .map(|(x, flags)| Tile {
            x,
            y: 11,
            flags,
            house: 0,
            zones: vec![],
            items: vec![Item {
                palette: 0,
                depth: 0,
                attrs: Attrs {
                    action: (x == 9).then_some(4253),
                    unique: (x == 3).then_some(9056),
                    ..Attrs::default()
                },
            }],
        })
        .collect();
    let bytes = writer::write(
        &manifest,
        &[Sector {
            floor: -7,
            sx: 0,
            sy: 0,
            tiles,
        }],
        &Default::default(),
    )
    .map_err(debug)?;
    let pins = crate::map::BundlePins {
        digest: oteryn_world_bundle::bundle::read(&bytes)
            .map_err(debug)?
            .digest,
        project_format_version: "OTERYN_WORLD_PROJECT/v2".into(),
        world_schema_version: "world-schema-1".into(),
        content_revision: "rev-1".into(),
        production: false,
    };
    let base = crate::map::load(&bytes, &pins).map_err(debug)?;
    crate::map::boot::boot(
        &bytes,
        &crate::map::boot::BootPins {
            bundle: pins,
            map_revision: crate::map::overlay::map_revision(&base),
            start: crate::map::overlay::TilePos {
                x: 2,
                y: 11,
                floor: -7,
            },
        },
        world,
        crate::foundation::ChannelId::decode(&id(43)).map_err(debug)?,
        |_| None,
    )
    .map_err(debug)
}
//! First-entry relocation and the snapshot served after the placement commits.
use super::character_home_town_fixtures::towns;
use super::f_p20_promotion_wire::{
    Confirmation, assert_old_generation_is_refused, assert_promotion_dialogue, purse, record,
};
use super::fixture::{Harness, debug, fence, id};
use super::house_transfer_fixtures::{RecoverySource, prepare_owned_session_request};
use super::{Dependencies, TestResult, prepare_current_session, reset};
use crate::durability::premium_fence::EntitlementState;
use crate::foundation::{
    AuthenticatedTransportRefV1, CharacterLease, MessageType, MovementLocalPosition,
};
use crate::gameplay_transport::connection::{
    AdmittedSession, ConnectionEnd, FirstEntryOutcome, IDLE_LIVENESS, LogoutReply, serve_admitted,
};
use crate::gameplay_transport::spell_premium_coordinator::{
    RegisteredSpellAccessOwner, SpellPremiumCoordinator, purchase_fixture,
};
use oteryn_gameplay_entities::content_adapters::NativeGameplayRuntimeExt as _;
use oteryn_protocol_oteryn::world_spatial::{ActorPosition, decode_world_spatial};
use oteryn_protocol_oteryn::{decode_snapshot_chunk, decode_wire_envelope};
use tokio::io::AsyncWriteExt;

#[test]
fn renewal_after_edron_relocation_publishes_thais_once() -> TestResult {
    run("p20_renewal_after_relocation", (11, 14), false, true)
}

#[test]
fn wire_promotion_survives_expired_premium_relogin_in_the_thais_temple() -> TestResult {
    run(
        "p20_wire_promotion_then_expired_relogin",
        (11, 14),
        true,
        false,
    )
}

#[test]
fn renewal_before_relocation_publication_and_stale_purchase_replay_settle_once() -> TestResult {
    run("p20_renewal_and_stale_purchase", (11, 14), true, true)
}

#[test]
fn expired_free_town_citizen_keeps_the_home_temple_and_citizenship() -> TestResult {
    run("p20_expired_free_town", (6, 8), false, false)
}

fn run(
    name: &'static str,
    home: (u32, i32),
    buy_promotion: bool,
    renew_after_placement: bool,
) -> TestResult {
    super::kill_reward_e2e_fixtures::scenario_thread::run_async(async move |admin| {
        reset();
        let h = Harness::create_with_admission_seed(admin, name, false, false).await?;
        let result = relocate(&h, home, buy_promotion, renew_after_placement).await;
        let cleanup = h.cleanup().await;
        result.and(cleanup)?;
        println!("POSTGRES_CASE_COMPLETED {name}");
        Ok(())
    })
}

async fn relocate(
    h: &Harness,
    (home_town, home_temple_x): (u32, i32),
    buy_promotion: bool,
    renew_after_placement: bool,
) -> TestResult {
    let source = RecoverySource::start(h).await?;
    let request = if buy_promotion {
        // Production first entry initializes native Prey against a committed world save.
        super::daily_reward_fixtures::epoch(h, 1).await?;
        prepare_owned_session_request(h).await?
    } else {
        prepare_current_session(h).await?
    };
    let seal = h.recovery.seal_current().map_err(debug)?;
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let world_id = fence(1)?.runtime_scope.world_id();
    let (controller, pin) =
        super::death_ml_loss_composed_fixtures::production_generation_with_source(
            world_id,
            "content-1",
            None,
        )?;
    let active = controller.active().ok_or("active generation")?;
    let bundle = world(world_id)?;
    let cells = bundle
        .movement_cells(pin.qualified_room().movement_cells())
        .map_err(debug)?;
    let room = pin
        .qualified_room()
        .bundle_view(
            cells.clone(),
            bundle.frame_binding_digest(world_id),
            bundle.map_revision_digest(),
            crate::content::NativeEntryStart {
                x: 2,
                y: 11,
                floor: 7,
            },
        )
        .ok_or("bundle room")?;
    let channel_pin = crate::foundation::ChannelContentPin::from_activation(
        world_id,
        1,
        pin.identity().server_artifact_digest(),
        pin.identity().client_artifact_digest(),
        room.frame_binding().digest(),
        room.map_revision_digest(),
        (2, 11, 7),
    );
    // Real first entry independently verifies this activation before P20 placement.
    sqlx::query("INSERT INTO game_control_scope_grants VALUES(session_user,encode($1,'hex')::uuid,encode($2,'hex')::uuid,4)")
                .bind(id(42).as_slice()).bind(id(43).as_slice()).execute(&h.pool).await?;
    sqlx::query("SELECT game_content_record_activation(encode($1,'hex')::uuid,encode($2,'hex')::uuid,1,NULL,$3,$4,$5)")
                .bind(id(42).as_slice()).bind(id(43).as_slice())
                .bind(channel_pin.server_artifact_digest().as_slice())
                .bind(channel_pin.client_artifact_digest().as_slice())
                .bind(channel_pin.frame_binding_digest().as_slice()).execute(&h.pool).await?;
    let mut deps = Dependencies::with_content(
        channel_pin,
        room,
        active
            .native_gameplay()
            .ok_or("native")?
            .spell_book()
            .clone(),
    )?;
    deps.combat_room = Some(deps.room.clone());
    active
        .native_gameplay()
        .ok_or("native companion policies")?
        .install_companion_policies(&mut *deps.runtime.lock().await)
        .map_err(debug)?;

    let (consumer, clock, activation, mut proof) = purchase_fixture::current(id(40));
    h.root
        .latch_premium_activation(
            &activation.activation_id,
            activation.switch_over_us,
            activation.switch_over_us + 60_000_000,
        )
        .await?;
    let coordinator = SpellPremiumCoordinator::new(
        consumer.clone(),
        Some(clock),
        Some(activation),
        Some(h.root.clone()),
    );
    let mut owner = deps.owner(h, &authority);
    owner.active_generation = Some(active);
    owner.evidence = &source.evidence;
    owner.movement_cells = (&cells).into();
    owner.premium_coordinator = Some(&coordinator);
    let actor = deps.actor;
    let session = deps.admitted.game_session_id;
    let mut admitted = deps.admitted;
    owner.admit_progression_session(&mut admitted).await;
    let home_temple = MovementLocalPosition {
        x: home_temple_x,
        y: 11,
        floor: 7,
    };
    {
        let mut runtime = deps.runtime.lock().await;
        runtime
            .initialize_admitted_player_position(actor, session, Some(home_temple), false, |cell| {
                cell == home_temple
            })
            .map_err(debug)?;
        runtime
            .bind_attacker_lease(
                actor,
                session,
                CharacterLease::new(
                    crate::foundation::CharacterId::decode(&id(41)).map_err(debug)?,
                    2,
                )
                .map_err(debug)?,
            )
            .map_err(debug)?;
    }
    if buy_promotion {
        super::srx3_activity_source_fixture::prepare_player_with_operation(
            h,
            &owner,
            &mut admitted,
            20,
            "knight",
            request.operation(),
        )
        .await?;
    } else {
        deps.initialize(&owner).await;
    }
    assert_eq!(
        owner.home_town(session, Some((actor, home_town))).await,
        Some(home_town)
    );
    let saved = {
        let runtime = owner.runtime.lock().await;
        owner.placed_record(&runtime, home_temple)
    };
    let fence = owner
        .current_quest_fence(session)
        .await
        .map_err(debug)?
        .ok_or("position fence")?;
    assert_eq!(
        h.root
            .write_character_last_position(
                &authority,
                &h.node,
                fence,
                saved.write_sequence,
                saved.record
            )
            .await?,
        crate::durability::character_last_position::LastPositionWrite::Written
    );
    assert!(owner.premium_gate(id(40)).await.premium_current());

    let purchased_from = if buy_promotion {
        // The seeded predecessor logs out normally. Both tested entries use ClientBootstrap
        // and fresh transport/session identities accepted by the real admission route.
        assert!(owner.track_restored(
            session,
            actor,
            &crate::gameplay_transport::last_position::AdmissionPosition::FirstLogin,
            fence,
        ));
        admitted.first_entry = FirstEntryOutcome::Positioned;
        admitted.item_fence = Some(fence.item_fence());
        assert_eq!(
            owner.logout_session(admitted).await,
            LogoutReply::Result(oteryn_protocol_oteryn::logout::LogoutResult::Accepted)
        );
        super::item_look_fixtures::seed_main_backpack(h, &[("oteryn:item.tibia.i3043", 5)]).await?;

        let current = wire_login(&owner, 91).await?;
        let actor = current.runtime_actor.ok_or("current Premium actor")?;
        assert_eq!(
            owner
                .runtime
                .lock()
                .await
                .read_actor_position(actor)
                .map_err(debug)?
                .position(),
            home_temple
        );
        assert_eq!(
            owner.home_town(current.game_session_id, None).await,
            Some(home_town)
        );
        let [npc] = super::classic_quests_fixtures::install_with_offsets(
            &owner,
            &current,
            ["oteryn:npc.king_tibianus"],
            Some([(1, 0)]),
        )
        .await?;
        assert_eq!(purse(h).await?, (0, 0, 0, 5));
        let purchased = assert_promotion_dialogue(
            h,
            &owner,
            current,
            npc,
            "Hail King!",
            Confirmation::Current,
            "You are now promoted.",
        )
        .await?;
        assert_eq!(purse(h).await?, (1, 1, 1, 3));
        // Crystal 201189f8, data/XML/vocations.xml:62,123: Knight caps at 100 soul,
        // and Elite Knight caps at 200 while the permanent promotion is active.
        assert_soul_maximum(&owner, purchased, 200).await?;
        record_vocation(&owner, purchased, "current-vocation").await?;
        assert_eq!(
            owner.logout_session(purchased).await,
            LogoutReply::Result(oteryn_protocol_oteryn::logout::LogoutResult::Accepted)
        );
        Some(npc)
    } else {
        None
    };
    consumer.prove_for_test(crate::durability::premium_fence::PremiumEvidence {
        state: EntitlementState::Expired,
        ..proof.clone()
    });

    let pin = deps.runtime.lock().await.content_pin().clone();
    let mut fresh = Dependencies::with_content(pin, deps.room.clone(), deps.spells.clone())?;
    fresh.combat_room = deps.combat_room.clone();
    active
        .native_gameplay()
        .ok_or("native companion policies")?
        .install_companion_policies(&mut *fresh.runtime.lock().await)
        .map_err(debug)?;
    let mut login = fresh.owner(h, &authority);
    login.active_generation = Some(active);
    login.movement_cells = (&cells).into();
    login.premium_coordinator = Some(&coordinator);

    login.evidence = &source.evidence;
    let admitted = if buy_promotion {
        let admitted = wire_login(&login, 92).await?;
        let current_fence = admitted.item_fence.ok_or("expired Premium session fence")?;
        assert!(
            h.root
                .read_promotion_for_session(&authority, &h.node, current_fence)
                .await?
        );
        assert_eq!(
            login
                .states
                .premium_sessions
                .lock()
                .map_err(debug)?
                .1
                .get(&admitted.game_session_id),
            Some(&false)
        );
        assert_soul_maximum(&login, admitted, 100).await?;
        record_vocation(&login, admitted, "expired-vocation").await?;
        admitted
    } else {
        let (outcome, item_fence, _) = Box::pin(login.initialize_first_entry(
            &request,
            session,
            AuthenticatedTransportRefV1::decode(&[9; 16]).map_err(debug)?,
            fresh.actor,
        ))
        .await;
        AdmittedSession {
            first_entry: outcome,
            item_fence,
            ..fresh.admitted
        }
    };
    assert_eq!(admitted.first_entry, FirstEntryOutcome::Positioned);
    // Crystal 201189f8, data-global/scripts/creaturescripts/others/login.lua:5-15,
    // sends an expired Edron citizen to the Thais temple and preserves free-town citizenship.
    // Its data/scripts/creaturescripts/player/login.lua:44-54 suspends promotion on expiry.
    let (expected_town, expected_x, expected_relocations) = match home_town {
        11 => (8, 2, 1),
        6 => (6, 8, 0),
        _ => unreachable!("fixture only places Edron and the free-account control town"),
    };
    let durable: (i32, i32, i32, i16, i64) = sqlx::query_as(
        "SELECT t.town_id, p.tile_x, p.tile_y, p.tile_floor,
                (SELECT count(*) FROM game_character_home_town_receipts
                 WHERE character_id=t.character_id AND town_before=$2 AND town_after=8 AND town_before<>town_after)
         FROM game_character_home_towns t JOIN game_character_last_positions p USING (character_id)
         WHERE t.character_id=encode($1,'hex')::uuid",
    )
    .bind(id(41).as_slice())
    .bind(i32::try_from(home_town)?)
    .fetch_one(&h.pool)
    .await?;
    assert_eq!(
        durable,
        (expected_town, expected_x, 11, 7, expected_relocations)
    );
    // The runtime actor and durable relocation now exist. Renew before the server
    // publishes the snapshot so the transport observes the committed placement.
    if buy_promotion {
        assert!(!login.premium_gate(id(40)).await.premium_current());
        assert_eq!(purse(h).await?, (1, 1, 1, 3));
    }
    if renew_after_placement {
        proof.lifecycle_revision += 1;
        proof.authority_revision += 1;
        consumer.prove_for_test(proof);
        assert!(login.premium_gate(id(40)).await.premium_current());
        if buy_promotion {
            assert_soul_maximum(&login, admitted, 200).await?;
        }
    }

    let (mut server, mut client) = tokio::io::duplex(1 << 20);
    let serving = async {
        let end = serve_admitted(&mut server, admitted, &login, IDLE_LIVENESS).await;
        match end {
            ConnectionEnd::AdmittedThenDisconnected(session) => Ok(session),
            otherwise => Err(format!("relocated connection ended as {otherwise:?}")),
        }
    };
    let reading = async {
        let mut position = None;
        loop {
            let frame = oteryn_session::read_frame(&mut client).await?;
            let envelope = decode_wire_envelope(&frame)?;
            if envelope.message_type() == MessageType::SnapshotCommit {
                break;
            }
            if envelope.message_type() == MessageType::SnapshotChunk {
                for domain in decode_snapshot_chunk(envelope.payload())?.1 {
                    if domain.domain_id == 1 {
                        assert!(position.is_none());
                        record("expired-spawn", domain.payload);
                        position = Some(
                            decode_world_spatial(domain.payload)
                                .map_err(debug)?
                                .actor_position,
                        );
                    }
                }
            }
        }
        assert_eq!(
            position,
            Some(ActorPosition {
                x: expected_x,
                y: 11,
                floor: 7
            })
        );
        client.shutdown().await?;
        Ok::<_, Box<dyn std::error::Error>>(())
    };
    let (disconnected, wire) = tokio::time::timeout(
        std::time::Duration::from_secs(10),
        super::fixture::join_two(serving, reading),
    )
    .await?;
    wire?;
    let disconnected = disconnected?;
    if renew_after_placement && let Some(npc) = purchased_from {
        assert_old_generation_is_refused(&login, disconnected, npc).await?;
        assert_eq!(purse(h).await?, (1, 1, 1, 3));
    }
    let relocations: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM game_character_home_town_receipts WHERE town_before=$1 AND town_after=8 AND town_before<>town_after",
    ).bind(i32::try_from(home_town)?).fetch_one(&h.pool).await?;
    assert_eq!(relocations, expected_relocations);
    Ok(())
}

async fn wire_login(
    owner: &crate::gameplay_transport::ComposedFreshAdmission<'_, '_, '_>,
    nonce: u8,
) -> TestResult<AdmittedSession> {
    use crate::foundation::{CharacterId, GameSessionId};
    use crate::gameplay_transport::connection::{ConnectionIdentifiers, admit_frame};
    use oteryn_protocol_oteryn::cyclopedia_character::{
        CAPABILITY_CYCLOPEDIA_CHARACTER_V1, CAPABILITY_CYCLOPEDIA_CHARACTER_VOCATION_V1,
    };
    use oteryn_protocol_oteryn::npc_service::CAPABILITY_NPC_SERVICE_V1;
    use oteryn_protocol_oteryn::{ClientBootstrapValue, encode_client_bootstrap};

    struct Identifiers(u8);
    impl ConnectionIdentifiers for Identifiers {
        fn game_session_id(&self) -> Option<GameSessionId> {
            GameSessionId::decode(&id(self.0)).ok()
        }
        fn transport_ref(&self) -> Option<AuthenticatedTransportRefV1> {
            AuthenticatedTransportRefV1::decode(&[self.0; 16]).ok()
        }
    }

    super::maintain_ready(owner.root).await?;
    let grant = RecoverySource::fresh_token(nonce)?;
    let frame = encode_client_bootstrap(&ClientBootstrapValue {
        schema_revision: 1,
        character_id: CharacterId::decode(&id(41))?,
        admission_material: grant.as_bytes(),
        client_build_id: "p20-promotion-relogin",
        supported_capabilities: &[
            CAPABILITY_NPC_SERVICE_V1,
            CAPABILITY_CYCLOPEDIA_CHARACTER_V1,
            CAPABILITY_CYCLOPEDIA_CHARACTER_VOCATION_V1,
        ],
    })?;
    let (mut server, mut client) = tokio::io::duplex(1 << 20);
    let admitted = Box::pin(admit_frame(&mut server, &frame, owner, &Identifiers(nonce)))
        .await
        .map_err(debug)?;
    assert_eq!(
        admitted.first_entry,
        FirstEntryOutcome::Positioned,
        "ClientBootstrap {nonce} must finish first entry"
    );
    let accepted = oteryn_session::read_frame(&mut client).await?;
    let envelope = decode_wire_envelope(&accepted)?;
    assert_eq!(envelope.message_type(), MessageType::ServerAccepted);
    let accepted = oteryn_protocol_oteryn::decode_server_accepted(envelope.payload())?;
    assert_eq!(accepted.game_session_id, admitted.game_session_id);
    assert_eq!(
        accepted.connection_generation,
        admitted.continuity.connection_generation
    );
    // Admission can retire a holder while cancelling optional join work.
    // The direct fixture has no node maintenance loop to replenish it.
    owner.root.await_ready().await?;
    Ok(admitted)
}

async fn assert_soul_maximum(
    owner: &crate::gameplay_transport::ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
    expected: u32,
) -> TestResult {
    let actor = admitted.runtime_actor.ok_or("soul actor")?;
    let session = admitted.game_session_id;
    let access = owner.refresh_and_apply_spell_access(actor, session).await;
    assert!(!matches!(
        access.as_ref(),
        RegisteredSpellAccessOwner::Unavailable { .. }
    ));
    let runtime = owner.runtime.lock().await;
    let spell = owner.states.spell_states.lock().await;
    let state = spell.get(&runtime, actor, session).ok_or("soul state")?;
    assert_eq!(state.character_facts().max_soul, expected);
    Ok(())
}

async fn record_vocation(
    owner: &crate::gameplay_transport::ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
    label: &str,
) -> TestResult {
    use oteryn_protocol_oteryn::cyclopedia_character::{
        CAPABILITY_CYCLOPEDIA_CHARACTER_VOCATION_V1, COMMAND_TYPE_CYCLOPEDIA_CHARACTER_TAB,
        CharacterTab,
    };
    if std::env::var_os("OTERYN_P20_RECORD").is_none() {
        return Ok(());
    }
    assert!(
        admitted
            .continuity
            .selected_capabilities
            .contains(CAPABILITY_CYCLOPEDIA_CHARACTER_VOCATION_V1)
    );
    let payload = owner
        .cyclopedia_character_wire(
            admitted,
            10,
            COMMAND_TYPE_CYCLOPEDIA_CHARACTER_TAB,
            &[CharacterTab::GeneralStats as u8, 0, 0, 10],
        )
        .await
        .map_err(|()| "Cyclopedia general stats recording refused")?;
    record(label, &payload);
    Ok(())
}

fn world(world: crate::foundation::WorldId) -> TestResult<crate::map::boot::BundleWorld> {
    use oteryn_world_bundle::sector::{Attrs, Item, Tile};
    use oteryn_world_bundle::writer::{
        self, BuildClass, Extent, Family, Identity, Manifest, PaletteEntry, Sector, Terrain,
        TerrainKind,
    };
    let manifest = Manifest {
        subareas: towns(),
        format: writer::FORMAT.into(),
        min_reader_version: writer::VERSION,
        projection_class: "server".into(),
        compiler_version: "p20-renewal-test".into(),
        build_class: BuildClass::Production,
        identity: Identity {
            project_format_version: "OTERYN_WORLD_PROJECT/v2".into(),
            world_schema_version: "world-schema-1".into(),
            content_revision: "rev-1".into(),
            ..Default::default()
        },
        world: Extent {
            min_x: 0,
            min_y: 0,
            max_x: 32,
            max_y: 32,
            floors: vec![-7],
        },
        palette: vec![PaletteEntry {
            family: Family::Terrain,
            key: "oteryn:item.tibia.i100".into(),
            id: 0,
            terrain: Some(Terrain {
                kind: TerrainKind::Ground,
                walkable: Some(true),
                ground_speed: Some(150),
                blocks_projectile: None,
            }),
        }],
        draft_areas: vec![],
        skipped_provisional_keys: vec![],
        dropped_teleports: vec![],
        spawns: Default::default(),
        npcs: Default::default(),
    };
    // The P20 restart case saves a real walkable cell in the premium town, Edron (14, 11).
    let tiles = [(2, 0), (3, 0), (8, 0), (14, 0), (15, 0)]
        .into_iter()
        .map(|(x, flags)| Tile {
            x,
            y: 11,
            flags,
            house: 0,
            zones: vec![],
            items: vec![Item {
                palette: 0,
                depth: 0,
                attrs: Attrs {
                    action: (x == 9).then_some(4253),
                    unique: (x == 3).then_some(9056),
                    ..Attrs::default()
                },
            }],
        })
        .collect();
    let bytes = writer::write(
        &manifest,
        &[Sector {
            floor: -7,
            sx: 0,
            sy: 0,
            tiles,
        }],
        &Default::default(),
    )
    .map_err(debug)?;
    let pins = crate::map::BundlePins {
        digest: oteryn_world_bundle::bundle::read(&bytes)
            .map_err(debug)?
            .digest,
        project_format_version: "OTERYN_WORLD_PROJECT/v2".into(),
        world_schema_version: "world-schema-1".into(),
        content_revision: "rev-1".into(),
        production: false,
    };
    let base = crate::map::load(&bytes, &pins).map_err(debug)?;
    crate::map::boot::boot(
        &bytes,
        &crate::map::boot::BootPins {
            bundle: pins,
            map_revision: crate::map::overlay::map_revision(&base),
            start: crate::map::overlay::TilePos {
                x: 2,
                y: 11,
                floor: -7,
            },
        },
        world,
        crate::foundation::ChannelId::decode(&id(43)).map_err(debug)?,
        |_| None,
    )
    .map_err(debug)
}
