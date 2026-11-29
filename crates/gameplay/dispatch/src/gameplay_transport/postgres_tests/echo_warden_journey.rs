//! W06: one physical kill opens a portal, and the raid earns a persistent species reward.
use super::fixture::{Harness, debug, id};
use super::{Dependencies, TestResult, prepare_current_session};
use crate::durability::fresh_admission::FreshAdmissionStore;
use crate::foundation::GameSessionId;
use crate::foundation::fresh_admission_durability::FreshAdmissionCommitRequestV1;
use crate::gameplay_transport::ComposedFreshAdmission;
use crate::gameplay_transport::capabilities::{
    BUNDLE_WORLD_OFFERED_CAPABILITIES, SelectedCapabilities,
};
use crate::gameplay_transport::connection::{
    AdmittedSession, ConnectionEnd, ControllerBinding, FirstEntryOutcome, FreshAdmissionAuthority,
    IDLE_LIVENESS, SessionContinuity, serve_admitted,
};
use crate::gameplay_transport::tcp_tls::{read_frame, write_frame};
use oteryn_dev_client::native_session::{self, Session};
use oteryn_gameplay_domain::domain::echo_warden::{
    EchoRaidPlan, PORTAL_DELAY_MS, PORTAL_ITEM_ID, WARDEN_ADDS_MIN, first_species_charm_points,
};
use oteryn_gameplay_entities::content_adapters::NativeGameplayRuntimeExt;
use oteryn_protocol_oteryn::attack::{AttackIntentDisposition, FightMode, FightModes};
use oteryn_protocol_oteryn::charm_progression::{
    self as charm, CharmProgressionAction, CharmProgressionOutcome, catalogue,
};
use oteryn_protocol_oteryn::world_map::{MapDefinition, MapOrigin};
use oteryn_protocol_oteryn::world_spatial::{ActorPosition, StepDirection, StepDisposition};
use oteryn_protocol_oteryn::world_spatial_entities::{EntityKind, EntityRef};
use oteryn_protocol_oteryn::{
    CommandStatus, MessageType, ServerAcceptedValue, decode_wire_envelope, encode_server_accepted,
    logout::LogoutResult,
};
use std::time::Duration;
use tokio::io::DuplexStream;

#[path = "echo_warden_journey/logout_kill_fence_hold.rs"]
mod logout_kill_fence_hold;

const RAT: &str = "oteryn:creature.rat";
type Client = Session<DuplexStream>;

#[test]
fn w06_echo_warden_portal_raid_and_first_species_charm_survive_relog() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run_async(async |admin| {
        let h = Harness::create_with_admission_seed(admin, "w06_echo_warden", false, false).await?;
        let result = journey(&h, false).await;
        h.cleanup().await?;
        result
    })
}

#[test]
fn w06_charm_query_waits_for_the_busy_gameplay_fence() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run_async(async |admin| {
        let h = Harness::create_with_admission_seed(admin, "w06_charm_fence", false, false).await?;
        let result = journey(&h, true).await;
        h.cleanup().await?;
        result
    })
}

async fn journey(h: &Harness, check_busy_charm_read: bool) -> TestResult {
    eprintln!("W06 POSTGRES_CASE_STARTED");
    let seal = h.recovery.seal_current().map_err(debug)?;
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let world_id = crate::foundation::WorldId::decode(&id(42)).map_err(debug)?;
    let (content, pin) = super::death_ml_loss_composed_fixtures::production_generation_with_pin(
        world_id,
        "content-1",
    )?;
    let active = content.active().ok_or("active generation")?;
    let native = active.native_gameplay().ok_or("native generation")?;
    super::tutorial_vitals_fixture::publish_native_activation(h, &pin).await?;
    super::tutorial_vitals_fixture::native_asset_revisions(h, active).await?;

    let map = crate::map::spell_tiles::tests::movement_arena::rectangle((8, 8), (18, 18), -7);
    let start = map.start();
    let cells = map
        .movement_cells(pin.qualified_room().movement_cells())
        .map_err(debug)?;
    let room = pin
        .qualified_room()
        .bundle_view(
            cells,
            pin.frame_binding().digest(),
            map.map_revision_digest(),
            crate::content::NativeEntryStart {
                x: start.x.into(),
                y: start.y.into(),
                floor: i16::from(-start.floor),
            },
        )
        .ok_or("Echo fixture bundle room")?;
    let channel_pin = crate::foundation::ChannelContentPin::from_activation(
        world_id,
        pin.activation_sequence(),
        active.identity().server_artifact_digest(),
        active.identity().client_artifact_digest(),
        room.frame_binding().digest(),
        room.map_revision_digest(),
        (start.x.into(), start.y.into(), i16::from(-start.floor)),
    );
    let raid_size = usize::from(EchoRaidPlan::new(WARDEN_ADDS_MIN)?.spawn_count());
    let mut deps = Dependencies::with_content_and_capacity(
        channel_pin,
        room.clone(),
        native.spell_book().clone(),
        raid_size + 2,
    )?;
    deps.combat_room = Some(room);
    let mut owner = deps.owner(h, &authority);
    owner.active_generation = Some(active);
    let portal_key = format!("oteryn:item.tibia.i{PORTAL_ITEM_ID}");
    let index = native.item_index().ok_or("native Item index")?;
    let definition = |key: &str| -> TestResult<MapDefinition> {
        let revision = index.revision(key).ok_or("native Item revision")?;
        Ok(MapDefinition::Item(
            index
                .definition_ref("Item", key, revision)
                .ok_or("wire Item definition")?,
        ))
    };
    let portal = definition(&portal_key)?;
    let rat_reward = native.reward_table().row(RAT).map_err(debug)?;
    let corpse = definition(
        &rat_reward
            .corpse_item
            .as_ref()
            .ok_or("native Rat corpse")?
            .production_key,
    )?;
    let stars = native
        .reward_table()
        .encounter_facts(RAT)
        .and_then(|facts| facts.bestiary_stars)
        .ok_or("Rat Bestiary stars")?;
    let race = crate::gameplay_transport::charm_progression::canonical_races()
        .and_then(|races| races.iter().position(|race| race.key() == RAT))
        .ok_or("canonical Rat race")?;
    let race = u16::try_from(race + 1)?;
    let expected_points = first_species_charm_points(stars);
    assert!(expected_points > 0);

    let first_session = deps.admitted.game_session_id;
    let request = prepare_current_session(h).await?;
    // Seed only the character's vocation and level via the existing durable build fixture.
    let mut prospective = deps.admitted;
    owner.admit_progression_session(&mut prospective).await;
    super::party_buffs_fixtures::initialize_build(&owner, first_session, "knight", 181).await?;

    {
        let mut runtime = owner.runtime.lock().await;
        native
            .install_companion_policies(&mut runtime)
            .map_err(debug)?;
        // Place an ordinary Rat at its full content-derived health. Its death is earned on wire.
        let health = runtime.companion_policy(RAT).map_err(debug)?.maximum_health;
        let rat = runtime
            .admit_encounter_actor(
                RAT,
                health,
                crate::foundation::MovementLocalPosition {
                    x: i32::from(start.x) + 1,
                    y: start.y.into(),
                    floor: i16::from(-start.floor),
                },
            )
            .map_err(debug)?;
        runtime.install_creature_policy(rat, RAT).map_err(debug)?;
    }
    owner
        .states
        .attack
        .lock()
        .await
        .kills()
        .enable_qualification_echo_portal();
    crate::gameplay_transport::echo_warden::FORCE_WARDEN_ROLLS.set(true);
    let initial = admit(&owner, first_session, deps.actor, &request).await?;
    if check_busy_charm_read {
        return charm_query_with_busy_gameplay_fence(&owner, initial).await;
    }
    let (mut server, stream) = tokio::io::duplex(1 << 20);
    let shutdown = oteryn_foundation::CancellationToken::new();
    let serving = serve(&owner, &mut server, initial);
    let driving = async {
        let mut client = connect(stream).await?;
        assert_eq!(read_charm(&mut client, race).await?, (false, 0));
        assert!(client.world_map_snapshot().is_some());
        assert_eq!(locate_portal(&client, portal), None);

        let rat = wait_for(
            &mut client,
            Duration::from_secs(10),
            "ordinary Rat",
            |client| creatures(client).and_then(|targets| targets.into_iter().next()),
        )
        .await?;
        assert_eq!(
            client
                .set_fight_modes(&FightModes {
                    fight_mode: FightMode::Offensive,
                    ..FightModes::DEFAULT
                })
                .await?
                .disposition,
            AttackIntentDisposition::Ok
        );
        kill(&mut client, rat, corpse).await?;
        eprintln!("W06 ordinary Rat killed through ATTACK");

        let at = wait_for(
            &mut client,
            Duration::from_millis(PORTAL_DELAY_MS) + Duration::from_secs(15),
            "Echo Portal on map",
            |client| locate_portal(client, portal),
        )
        .await?;
        let origin = client.world_spatial().actor_position;
        assert_eq!(
            (at.x, at.y, at.floor),
            (origin.x + 1, origin.y, origin.floor)
        );
        let step = client.step(StepDirection::East).await?;
        assert_eq!(step.disposition, StepDisposition::Moved);
        assert_eq!(client.world_spatial().actor_position, at);
        let targets = wait_for(
            &mut client,
            Duration::from_secs(15),
            "full Warden raid",
            |client| creatures(client).filter(|targets| targets.len() == raid_size),
        )
        .await?;
        assert_eq!(
            locate_portal(&client, portal),
            None,
            "STEP consumes the portal"
        );
        assert_eq!(
            client.step(StepDirection::West).await?.disposition,
            StepDisposition::Moved
        );
        for target in targets {
            kill(&mut client, target, corpse).await?;
        }
        assert_eq!(creatures(&client), Some(Vec::new()));
        wait_for(
            &mut client,
            Duration::from_secs(80),
            "combat logout lock clear",
            |client| {
                client
                    .combat_state()
                    .filter(|state| !state.in_fight)
                    .map(|_| ())
            },
        )
        .await?;
        assert_eq!(
            read_charm(&mut client, race).await?,
            (true, expected_points)
        );
        eprintln!("W06 portal entered, raid cleared, first-species charm earned");
        assert_eq!(client.logout().await?.result, Some(LogoutResult::Accepted));
        Ok::<_, Box<dyn std::error::Error>>(())
    };
    // Use the same background Echo owner as the node. Cancel it when the wire journey exits.
    let run_raid = async { owner.run_echo_wardens(&shutdown).await };
    let exchange = async {
        let result = tokio::try_join!(serving, driving);
        shutdown.cancel();
        result
    };
    let (result, _) = tokio::time::timeout(Duration::from_secs(250), async {
        tokio::join!(exchange, run_raid)
    })
    .await?;
    assert!(matches!(result?.0, ConnectionEnd::AdmittedThenLoggedOut(_)));

    let (successor, relog) = super::full_world_support::relogin_request(h).await?;
    let actor = {
        let mut runtime = owner.runtime.lock().await;
        let reserved = runtime.reserve_fresh_session(successor).map_err(debug)?;
        runtime.commit_fresh_session(reserved).map_err(debug)?
    };
    let fresh = admit(&owner, successor, actor, &relog).await?;
    assert_ne!(fresh.game_session_id, initial.game_session_id);
    assert_ne!(fresh.runtime_actor, initial.runtime_actor);
    assert!(
        fresh
            .item_fence
            .ok_or("fresh item fence")?
            .character_lease_generation
            > initial
                .item_fence
                .ok_or("initial item fence")?
                .character_lease_generation
    );
    let (mut server, stream) = tokio::io::duplex(1 << 20);
    let readback = async {
        let mut client = connect(stream).await?;
        assert_eq!(client.next_command_id(), 1);
        assert_eq!(
            read_charm(&mut client, race).await?,
            (true, expected_points)
        );
        assert_eq!(client.logout().await?.result, Some(LogoutResult::Accepted));
        Ok::<_, Box<dyn std::error::Error>>(())
    };
    let (end, _) = tokio::try_join!(serve(&owner, &mut server, fresh), readback)?;
    assert!(matches!(end, ConnectionEnd::AdmittedThenLoggedOut(_)));
    let earned: Vec<(String, i16)> = sqlx::query_as(
        "SELECT species_key, charm_points FROM game_character_echo_warden_rewards
         WHERE character_id=encode($1,'hex')::uuid ORDER BY species_key LIMIT 2",
    )
    .bind(id(41).as_slice())
    .fetch_all(&h.pool)
    .await?;
    assert_eq!(
        earned,
        vec![(RAT.to_owned(), i16::try_from(expected_points)?)]
    );
    eprintln!("W06 POSTGRES_CASE_EXECUTED fresh_session_charm_points={expected_points}");
    Ok(())
}

async fn admit(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    session: GameSessionId,
    actor: crate::foundation::ExactActorRef,
    request: &FreshAdmissionCommitRequestV1,
) -> TestResult<AdmittedSession> {
    let current = FreshAdmissionStore::from_root(owner.root.clone())
        .current_session(session)
        .await?;
    let transport = current.current_transport().ok_or("admission transport")?;
    let (first_entry, item_fence, position) =
        Box::pin(owner.initialize_first_entry(request, session, transport, actor)).await;
    assert!(
        matches!(
            first_entry,
            FirstEntryOutcome::Positioned | FirstEntryOutcome::Reconciled
        ),
        "{first_entry:?}"
    );
    let offered = crate::gameplay_transport::charm_progression::offered_for_sources(
        BUNDLE_WORLD_OFFERED_CAPABILITIES,
        owner.charm_progression_offers_available(),
    );
    let selected = SelectedCapabilities::select(
        &offered,
        &[
            4,
            6,
            13,
            17,
            18,
            21,
            charm::CAPABILITY_BESTIARY_CHARM_PROGRESSION_V1,
        ],
    )
    .ok_or("production capability selection")?;
    let mut admitted = AdmittedSession {
        game_session_id: session,
        runtime_actor: Some(actor),
        first_entry,
        world_id: owner.world_id,
        channel_id: owner.channel_id,
        controller: Some(ControllerBinding {
            transport,
            account_id: id(40),
        }),
        continuity: SessionContinuity {
            selected_capabilities: selected,
            ..SessionContinuity::FRESH
        },
        item_fence,
    };
    let fence = owner
        .current_quest_fence(session)
        .await
        .map_err(|()| "position fence unavailable")?
        .ok_or("position fence")?;
    assert!(owner.track_restored(session, actor, &position.ok_or("restored position")?, fence));
    owner.admit_progression_session(&mut admitted).await;
    owner.admit_loop_training(&mut admitted).await;
    assert!(owner.progression_binding(session).is_some());
    assert_eq!(admitted.first_entry, first_entry);
    Ok(admitted)
}

async fn serve(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    server: &mut DuplexStream,
    admitted: AdmittedSession,
) -> TestResult<ConnectionEnd> {
    // Admission is already durably committed by the PostgreSQL fixture. The production
    // admitted connection owns every snapshot, state update and gameplay command from here.
    let bootstrap = read_frame(server).await?;
    assert_eq!(
        decode_wire_envelope(&bootstrap)
            .map_err(debug)?
            .message_type(),
        MessageType::ClientBootstrap
    );
    let bytes = encode_server_accepted(&ServerAcceptedValue {
        game_session_id: admitted.game_session_id,
        world_id: admitted.world_id,
        channel_id: admitted.channel_id,
        connection_generation: admitted.continuity.connection_generation,
        current_server_sequence: admitted.continuity.server_sequence,
        next_command_id: admitted.continuity.next_command_id,
        schema_revision: 1,
        selected_capabilities: admitted.continuity.selected_capabilities.as_slice(),
    })
    .map_err(debug)?;
    write_frame(server, &bytes).await?;
    Ok(serve_admitted(server, admitted, owner, IDLE_LIVENESS).await)
}

async fn connect(stream: DuplexStream) -> TestResult<Client> {
    Ok(Client::admit(
        stream,
        native_session::Admission {
            appearance_items: None,
            schema_revision: 1,
            character_id: oteryn_protocol_oteryn::CharacterId::decode(&id(41)).map_err(debug)?,
            admission_material: b"committed W06 fixture admission",
            client_build_id: "w06-echo-warden",
            supported_capabilities: native_session::CLIENT_SUPPORTED_CAPABILITIES,
            deadline: Duration::from_secs(15),
        },
    )
    .await?)
}

async fn wait_for<T>(
    client: &mut Client,
    budget: Duration,
    stage: &str,
    mut read: impl FnMut(&Client) -> Option<T>,
) -> TestResult<T> {
    let deadline = tokio::time::Instant::now() + budget;
    loop {
        if let Some(value) = read(client) {
            return Ok(value);
        }
        let left = deadline.saturating_duration_since(tokio::time::Instant::now());
        if left.is_zero() {
            return Err(format!("W06 deadline waiting for {stage}").into());
        }
        client
            .service_liveness_discarding_events(left.min(Duration::from_millis(100)))
            .await?;
    }
}

fn locate_portal(client: &Client, definition: MapDefinition) -> Option<ActorPosition> {
    client
        .world_map_snapshot()?
        .tiles
        .into_iter()
        .find_map(|tile| {
            tile.items
                .iter()
                .any(|item| item.definition == definition)
                .then_some(tile.position)
        })
}

fn creatures(client: &Client) -> Option<Vec<EntityRef>> {
    Some(
        client
            .world_entities()?
            .iter()
            .filter(|entry| entry.kind == EntityKind::Creature)
            .map(|entry| entry.entity)
            .collect(),
    )
}

fn corpse_handles(client: &Client, corpse: MapDefinition) -> Option<Vec<std::num::NonZeroU64>> {
    Some(
        client
            .world_map_snapshot()?
            .tiles
            .into_iter()
            .flat_map(|tile| tile.items)
            .filter_map(|item| match (item.definition, item.origin) {
                (definition, MapOrigin::Handle(handle)) if definition == corpse => Some(handle),
                _ => None,
            })
            .collect(),
    )
}

async fn kill(client: &mut Client, target: EntityRef, corpse: MapDefinition) -> TestResult {
    let prior = corpse_handles(client, corpse).ok_or("map projection before attack")?;
    assert_eq!(
        client.attack_target(Some(&target)).await?.disposition,
        AttackIntentDisposition::Ok,
    );
    wait_for(
        client,
        Duration::from_secs(15),
        "target death and new corpse",
        |client| {
            let entities = client.world_entities()?;
            let corpses = corpse_handles(client, corpse)?;
            (entities.get(&target).is_none()
                && corpses.iter().any(|handle| !prior.contains(handle)))
            .then_some(())
        },
    )
    .await
}

async fn charm_query_with_busy_gameplay_fence(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
) -> TestResult {
    use crate::gameplay_transport::guild_intent::GuildReply;
    use std::{
        future::{Future, poll_fn},
        task::Poll,
    };

    let request =
        charm::encode_charm_progression_request(&CharmProgressionAction::Query).map_err(debug)?;
    let held = owner.root.try_issue_background_semantic_pass()?;
    let mut query = Box::pin(owner.charm_progression_command(
        admitted,
        admitted.continuity.next_command_id,
        charm::COMMAND_TYPE_CHARM_PROGRESSION,
        &request,
    ));
    assert!(
        poll_fn(|cx| Poll::Ready(query.as_mut().poll(cx)))
            .await
            .is_pending(),
        "the admitted Charm query must wait on a transient holder refusal"
    );
    held.run(|_, _| Box::pin(async { Ok(()) })).await?;
    let GuildReply::Payload(payload) = query.await else {
        return Err("Charm query did not return its view after the holder was released".into());
    };
    let reply = charm::decode_charm_progression_reply(&payload).map_err(debug)?;
    assert_eq!(reply.outcome, CharmProgressionOutcome::Query);
    assert_eq!(reply.charms.charm_points_available, 0);
    Ok(())
}

async fn read_charm(client: &mut Client, race: u16) -> TestResult<(bool, u32)> {
    let request = catalogue::encode_echo_request(catalogue::Request {
        after: 0,
        race,
        category: 0,
    })
    .map_err(debug)?;
    let card = client
        .gated_command(
            charm::CAPABILITY_BESTIARY_CHARM_PROGRESSION_V1,
            charm::COMMAND_TYPE_CHARM_PROGRESSION,
            &request,
        )
        .await?;
    assert_eq!(card.status, CommandStatus::Accepted);
    let page = catalogue::decode_page(&card.payload).map_err(debug)?;
    assert_eq!(page.cards.len(), 1);
    assert_eq!(page.cards[0].race, race);
    let completed = page.cards[0]
        .echo_warden_completed
        .ok_or("Echo Bestiary completion flag")?;
    let request =
        charm::encode_charm_progression_request(&CharmProgressionAction::Query).map_err(debug)?;
    let reply = client
        .gated_command(
            charm::CAPABILITY_BESTIARY_CHARM_PROGRESSION_V1,
            charm::COMMAND_TYPE_CHARM_PROGRESSION,
            &request,
        )
        .await?;
    assert_eq!(reply.status, CommandStatus::Accepted);
    let reply = charm::decode_charm_progression_reply(&reply.payload).map_err(debug)?;
    assert_eq!(reply.outcome, CharmProgressionOutcome::Query);
    Ok((completed, reply.charms.charm_points_available))
}
