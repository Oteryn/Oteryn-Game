//! Fresh admission, canonical chest USE and successor admission on the captured map.
use super::annihilator_route_fixtures::{step, use_target};
use super::fixture::{Harness, debug, id};
use super::quest_catalogue_chests_fixtures::{CatalogueChest, cases_including};
use super::{AdmittedSession, ComposedFreshAdmission, Dependencies, TestResult};
use crate::content::channel_content_pin::ChannelContentPin;
use crate::durability::fresh_admission::FreshAdmissionStore;
use crate::foundation::ChannelRuntimeV1;
use crate::gameplay_transport::capabilities::SelectedCapabilities;
use crate::gameplay_transport::connection::{
    ControllerBinding, FirstEntryOutcome, FreshAdmissionAuthority, LogoutReply, SessionContinuity,
};
use crate::gameplay_transport::item_ref_admission::NativeItemWeights;
use crate::gameplay_transport::last_position::AdmissionPosition;
use crate::gameplay_transport::quest_log::QuestLogLines;
use crate::map::{overlay::TilePos, view::MapFacts};
use oteryn_gameplay_quests::quest::{
    loader::load_embedded_quest_state, log::loader::load_embedded_quest_log,
};
use oteryn_protocol_oteryn::quest_log::{
    COMMAND_TYPE_QUEST_LOG_QUERY, QuestLogQuery, QuestLogView, decode_quest_log,
    encode_quest_log_query,
};
use oteryn_protocol_oteryn::world_object::{UseDisposition, WorldObjectTarget};
use oteryn_protocol_oteryn::world_spatial::StepDirection;
use std::sync::Arc;

pub(super) struct Route {
    pub name: &'static str,
    pub quest: &'static str,
    pub claim: &'static str,
    pub start: TilePos,
    pub minimum: TilePos,
    pub maximum: TilePos,
    pub entry: StepDirection,
    pub retreat: StepDirection,
    pub approach: StepDirection,
}

pub(super) const fn cell(x: u16, y: u16, floor: i8) -> TilePos {
    TilePos { x, y, floor }
}

pub(super) fn run(route: Route) -> TestResult {
    super::kill_reward_e2e_fixtures::scenario_thread::run_async(async move |admin| {
        let h =
            Harness::create_with_admission_seed(admin, "chest_quest_journey", false, false).await?;
        eprintln!("POSTGRES_CASE_STARTED {}", route.name);
        let result = play(&h, &route).await;
        h.cleanup().await?;
        result?;
        eprintln!("POSTGRES_CASE_COMPLETED {}", route.name);
        Ok(())
    })
}

async fn play(h: &Harness, route: &Route) -> TestResult {
    let lowered = load_embedded_quest_state("content-1").map_err(debug)?;
    let catalogue = Arc::new(lowered.catalogue().clone());
    let log = load_embedded_quest_log(&lowered)?.content;
    let journal = log
        .active()
        .quests()
        .iter()
        .position(|row| row.key == route.quest)
        .map(u32::try_from)
        .transpose()?;
    let mut chests = cases_including(|key| key == route.claim)?;
    chests.retain(|chest| chest.claim == route.claim && chest.servable);
    assert_eq!(chests.len(), 1, "one Crystal reward placement");
    let chest = chests.pop().ok_or("Crystal chest")?;

    super::prepare_current_session(h).await?;
    let seal = h.recovery.seal_current().map_err(debug)?;
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let mut deps = Dependencies::new()?;
    let (controller, activation) =
        super::death_ml_loss_composed_fixtures::production_generation_with_pin(
            deps.admitted.world_id,
            "content-1",
        )?;
    super::tutorial_vitals_fixture::publish_native_activation(h, &activation).await?;
    let generation = controller.active().ok_or("production generation")?;
    let native = generation.native_gameplay().ok_or("native gameplay")?;
    let world = super::source_world_crop::compiled_region(
        route.minimum,
        route.maximum,
        route.start,
        native,
    )?;
    let cells = world
        .movement_cells(activation.qualified_room().movement_cells())
        .map_err(debug)?;
    let pin = ChannelContentPin::from_activation(
        deps.admitted.world_id,
        1,
        generation.identity().server_artifact_digest(),
        generation.identity().client_artifact_digest(),
        activation.frame_binding().digest(),
        world.map_revision_digest(),
        (
            i32::from(route.start.x),
            i32::from(route.start.y),
            -i16::from(route.start.floor),
        ),
    );
    let mut runtime = ChannelRuntimeV1::from_committed_assignment(
        deps.admitted.world_id,
        deps.admitted.channel_id,
        crate::foundation::NodeId::decode(&id(1)).map_err(debug)?,
        1,
        1,
        1,
        "runtime-scope-assignment:1",
        2,
        pin,
    )
    .map_err(debug)?;
    let reserved = runtime
        .reserve_fresh_session(deps.admitted.game_session_id)
        .map_err(debug)?;
    deps.actor = runtime.commit_fresh_session(reserved).map_err(debug)?;
    runtime
        .initialize_first_entry_position(deps.actor)
        .map_err(debug)?;
    deps.runtime = tokio::sync::Mutex::new(runtime);

    use crate::gameplay_transport::spell_premium_coordinator::{
        SpellPremiumCoordinator, purchase_fixture,
    };
    let (consumer, clock, activation, _) = purchase_fixture::current(id(40));
    h.root
        .latch_premium_activation(
            &activation.activation_id,
            activation.switch_over_us,
            activation.switch_over_us + 60_000_000,
        )
        .await
        .map_err(debug)?;
    let premium = SpellPremiumCoordinator::new(
        consumer,
        Some(clock),
        Some(activation),
        Some(h.root.clone()),
    );
    let mut owner = deps.owner(h, &authority);
    owner.active_generation = Some(generation);
    owner.movement_cells = (&cells).into();
    owner.quest_catalogue = Some(catalogue);
    owner.quest_log_content = Some(QuestLogLines::new(log).ok_or("quest log bounds")?);

    let mut admitted = deps.admitted;
    admitted.runtime_actor = Some(deps.actor);
    admitted.first_entry = FirstEntryOutcome::Positioned;
    admitted.continuity.selected_capabilities =
        SelectedCapabilities::select(owner.offered_capabilities(), &[4, 6, 13, 15, 16])
            .ok_or("journey capabilities")?;
    let fence = owner
        .current_quest_fence(admitted.game_session_id)
        .await
        .map_err(|()| "gameplay fence")?
        .ok_or("session")?;
    owner
        .runtime
        .lock()
        .await
        .bind_attacker_lease(
            deps.actor,
            admitted.game_session_id,
            crate::foundation::CharacterLease::new(
                crate::foundation::CharacterId::decode(fence.character_id.as_bytes())
                    .map_err(debug)?,
                fence.character_lease_generation,
            )
            .map_err(debug)?,
        )
        .map_err(debug)?;
    admitted.item_fence = Some(fence.item_fence());
    let admission = super::fresh_fixture::fresh::Source::new(0)?.request()?;
    h.root
        .initialize_admission_equipment(
            &authority,
            &h.node,
            &fence.item_fence(),
            generation.identity().server_artifact_digest(),
            admission.operation(),
        )
        .await
        .map_err(debug)?;
    let template = crate::durability::starter_grant::StarterTemplate {
        definition: crate::durability::item_mint::TypedDefinitionRef {
            family: "Item".into(),
            production_key: "oteryn:item.tibia.i2854".into(),
            revision_ref: "definition-r1".into(),
        },
        ..crate::durability::starter_grant::StarterTemplate::main()
    };
    h.root
        .grant_starter_items(
            &authority,
            &h.node,
            &fence.item_fence(),
            &NativeItemWeights(native),
            &template,
        )
        .await
        .map_err(debug)?;
    owner.admit_progression_session(&mut admitted).await;
    owner.admit_quest_session(&admitted).await;
    deps.initialize(&owner).await;
    assert!(owner.track_restored(
        admitted.game_session_id,
        deps.actor,
        &AdmissionPosition::FirstLogin,
        fence
    ));

    assert!(
        list(&owner, &mut admitted)
            .await?
            .iter()
            .all(|row| Some(row.quest_index) != journal)
    );
    step(&mut owner, &mut admitted, route.entry).await?;
    assert!(
        list(&owner, &mut admitted)
            .await?
            .iter()
            .all(|row| Some(row.quest_index) != journal),
        "entry without Premium must leave the quest hidden",
    );
    step(&mut owner, &mut admitted, route.retreat).await?;
    owner.premium_coordinator = Some(&premium);
    owner.admit_premium(id(40), admitted.game_session_id);
    step(&mut owner, &mut admitted, route.entry).await?;
    let journal = journal.ok_or("quest log has no production entry")?;
    assert_journal(&owner, &mut admitted, journal, 1).await?;
    step(&mut owner, &mut admitted, route.approach).await?;
    assert_journal(&owner, &mut admitted, journal, 2).await?;

    let target = chest_target(&owner, route, &chest)?;
    assert_eq!(
        use_target(&mut owner, &mut admitted, &target).await?,
        UseDisposition::Committed
    );
    assert_finished(h, &owner, &mut admitted, route, journal, &chest).await?;

    let mut successor = reconnect(&owner, admitted, h).await?;
    deps.initialize_player(
        &owner,
        successor.runtime_actor.ok_or("successor actor")?,
        successor.game_session_id,
    )
    .await;
    assert_finished(h, &owner, &mut successor, route, journal, &chest).await?;
    assert_eq!(
        use_target(&mut owner, &mut successor, &target).await?,
        UseDisposition::NothingToUse
    );
    assert_finished(h, &owner, &mut successor, route, journal, &chest).await
}

fn chest_target(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    route: &Route,
    chest: &CatalogueChest,
) -> TestResult<WorldObjectTarget> {
    let map = owner.bundle_map().ok_or("source map")?;
    let bound = crate::content::world_reward_claims::bind_embedded_reward_claims(
        map.overlay.base().as_ref(),
        &|_| true,
    )?;
    let key = bound
        .served
        .iter()
        .find(|claim| claim.key.as_str() == route.claim)
        .and_then(|claim| {
            claim.placements.iter().find(|placement| {
                (placement.cell.x, placement.cell.y, placement.cell.floor) == chest.position
            })
        })
        .ok_or("canonical chest missing from source map")?
        .bundle_placement_key;
    let mut placement = map.overlay.base().digest().to_vec();
    placement.extend_from_slice(&key.to_be_bytes());
    Ok(WorldObjectTarget {
        placement,
        expected_revision: map.facts.object_revision(key),
    })
}

async fn await_journal_query_slot(admitted: &AdmittedSession) -> TestResult {
    let interval = std::time::Duration::from_millis(20);
    tokio::time::timeout(std::time::Duration::from_secs(3), async {
        let mut poll = tokio::time::interval(interval);
        loop {
            // Read readiness from a copy; only dispatch consumes the actual slot.
            let mut window = admitted.continuity.quest_log.queries;
            if window.admit(tokio::time::Instant::now()) {
                break;
            }
            poll.tick().await;
        }
    })
    .await?;
    Ok(())
}

async fn query(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    query: QuestLogQuery,
) -> TestResult<QuestLogView> {
    await_journal_query_slot(admitted).await?;
    let command = admitted.continuity.next_command_id;
    let reply = super::quest_world_callbacks_fixtures::wire(
        owner,
        admitted,
        command,
        COMMAND_TYPE_QUEST_LOG_QUERY,
        encode_quest_log_query(&query).map_err(debug)?,
    )
    .await?;
    decode_quest_log(&reply)
        .map_err(debug)?
        .view
        .ok_or_else(|| "missing quest log view".into())
}

async fn list(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
) -> TestResult<Vec<oteryn_protocol_oteryn::quest_log::QuestListEntry>> {
    let QuestLogView::List(rows) = query(owner, admitted, QuestLogQuery::ListOnly).await? else {
        return Err("quest log did not return a list".into());
    };
    Ok(rows)
}

async fn assert_journal(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    quest_index: u32,
    stage: usize,
) -> TestResult {
    use crate::gameplay_transport::connection::{ConnectionEnd, IDLE_LIVENESS, serve_admitted};
    use oteryn_protocol_oteryn::quest_log::STATE_DOMAIN_QUEST_LOG;
    use oteryn_protocol_oteryn::{
        ClientCommandValue, CommandStatus, MessageType, decode_command_result, decode_state_delta,
        decode_wire_envelope, encode_client_command,
    };
    use tokio::io::AsyncWriteExt;

    await_journal_query_slot(admitted).await?;
    let command = admitted.continuity.next_command_id;
    let payload = encode_quest_log_query(&QuestLogQuery::Quest { quest_index }).map_err(debug)?;
    let request = encode_client_command(
        admitted.continuity.connection_generation,
        &ClientCommandValue {
            command_id: command,
            command_type: COMMAND_TYPE_QUEST_LOG_QUERY,
            payload: &payload,
        },
    )
    .map_err(debug)?;
    let (mut server, mut client) = tokio::io::duplex(1 << 20);
    client
        .write_all(&u32::try_from(request.len())?.to_be_bytes())
        .await?;
    client.write_all(&request).await?;
    let receive = async {
        let mut accepted = false;
        let mut line = None;
        while let Ok(frame) = crate::gameplay_transport::tcp_tls::read_frame(&mut client).await {
            let envelope = decode_wire_envelope(&frame).map_err(debug)?;
            match envelope.message_type() {
                MessageType::CommandResult => {
                    let result = decode_command_result(envelope.payload()).map_err(debug)?;
                    assert_eq!(result.command_id, command);
                    assert_eq!(result.status, CommandStatus::Accepted);
                    accepted = true;
                    client.shutdown().await?;
                }
                MessageType::StateDelta => {
                    let delta = decode_state_delta(envelope.payload()).map_err(debug)?;
                    if delta.domain_id == STATE_DOMAIN_QUEST_LOG
                        && let Some(QuestLogView::Line(result)) =
                            decode_quest_log(delta.payload).map_err(debug)?.view
                    {
                        line = Some(result);
                    }
                }
                _ => {}
            }
            if accepted && let Some(line) = line.take() {
                return Ok::<_, Box<dyn std::error::Error>>(line);
            }
        }
        Err("quest log did not send a line delta".into())
    };
    let (end, line) = tokio::time::timeout(std::time::Duration::from_secs(10), async {
        tokio::join!(
            serve_admitted(&mut server, *admitted, owner, IDLE_LIVENESS),
            receive
        )
    })
    .await?;
    let ConnectionEnd::AdmittedThenDisconnected(next) = end else {
        return Err(format!("quest log connection closed: {end:?}").into());
    };
    *admitted = next;
    let line = line?;
    assert_eq!(line.quest_index, quest_index);
    assert_eq!(line.completed, stage == 3);
    assert_eq!(line.missions.len(), stage);
    for (index, mission) in line.missions.iter().enumerate() {
        assert_eq!(usize::try_from(mission.mission_index)?, index);
        assert!(mission.done);
        assert!(!mission.text.is_empty());
    }
    Ok(())
}

async fn assert_finished(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    route: &Route,
    journal: u32,
    chest: &CatalogueChest,
) -> TestResult {
    assert_journal(owner, admitted, journal, 3).await?;
    let fence = owner
        .current_quest_fence(admitted.game_session_id)
        .await
        .map_err(|()| "quest fence")?
        .ok_or("character")?;
    let state = h
        .root
        .read_character_quest_state(owner.character, fence.character_id)
        .await
        .map_err(debug)?;
    assert!(
        state
            .states()
            .get(route.quest)
            .is_some_and(|row| row.completed)
    );
    let claims: Vec<String> = sqlx::query_scalar(
        "SELECT claim_production_key FROM game_reward_claims WHERE character_id=encode($1,'hex')::uuid ORDER BY claim_production_key"
    ).bind(fence.character_id.as_bytes().as_slice()).fetch_all(&h.pool).await?;
    assert_eq!(claims, [route.claim]);
    let obligations: Vec<String> = sqlx::query_scalar(
        "SELECT state FROM game_character_quest_obligations
         WHERE character_id=encode($1,'hex')::uuid",
    )
    .bind(fence.character_id.as_bytes().as_slice())
    .fetch_all(&h.pool)
    .await?;
    assert_eq!(obligations, ["CONSUMED"]);
    let receipt_root: Vec<u8> = sqlx::query_scalar(
        "SELECT uuid_send(r.item_instance_id) FROM game_reward_claims c
         JOIN game_reward_claim_mint_receipts r ON r.transaction_id = c.claimed_transaction_id
         WHERE c.character_id = encode($1,'hex')::uuid AND c.claim_production_key = $2",
    )
    .bind(fence.character_id.as_bytes().as_slice())
    .bind(route.claim)
    .fetch_one(&h.pool)
    .await?;
    super::quest_catalogue_chests_fixtures::assert_charges(
        &h.pool,
        receipt_root.as_slice().try_into()?,
        chest,
    )
    .await?;
    let inventory: Vec<(String, i64)> = sqlx::query_as(
        "SELECT i.definition_production_key, i.quantity::bigint FROM game_item_container_entries e
         JOIN game_item_instances i USING (item_instance_id)
         WHERE e.character_id=encode($1,'hex')::uuid ORDER BY i.definition_production_key, i.quantity"
    ).bind(fence.character_id.as_bytes().as_slice()).fetch_all(&h.pool).await?;
    assert_eq!(inventory, [(chest.root.clone(), i64::from(chest.quantity))]);
    let contents: Vec<(String, i64)> = sqlx::query_as(
        "SELECT i.definition_production_key, i.quantity::bigint FROM game_item_nested_entries e
         JOIN game_item_instances i USING (item_instance_id)
         WHERE e.parent_item_instance_id = encode($1,'hex')::uuid
         ORDER BY i.definition_production_key, i.quantity",
    )
    .bind(&receipt_root)
    .fetch_all(&h.pool)
    .await?;
    let mut expected: Vec<_> = chest
        .contents
        .iter()
        .map(|(key, quantity, _)| (key.clone(), *quantity))
        .collect();
    expected.sort_unstable();
    assert_eq!(contents, expected);
    Ok(())
}

async fn reconnect(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    old: AdmittedSession,
    h: &Harness,
) -> TestResult<AdmittedSession> {
    let prior = owner
        .current_quest_fence(old.game_session_id)
        .await
        .map_err(|()| "old fence")?
        .ok_or("old session")?;
    assert_eq!(
        owner.logout_session(old).await,
        LogoutReply::Result(oteryn_protocol_oteryn::logout::LogoutResult::Accepted)
    );
    let session = super::full_world_support::relogin(h).await?;
    assert_ne!(session, old.game_session_id);
    let current = FreshAdmissionStore::from_root(h.root.clone())
        .current_session(session)
        .await
        .map_err(debug)?;
    let fence = owner
        .current_quest_fence(session)
        .await
        .map_err(|()| "successor fence")?
        .ok_or("successor session")?;
    assert_eq!(
        fence.character_lease_generation,
        prior.character_lease_generation + 1
    );
    let decided = owner
        .read_admission_position(fence)
        .await
        .map_err(|()| "successor position")?;
    assert!(matches!(decided, AdmissionPosition::Stored(_)));
    let actor = {
        let mut runtime = owner.runtime.lock().await;
        let reserved = runtime.reserve_fresh_session(session).map_err(debug)?;
        let actor = runtime.commit_fresh_session(reserved).map_err(debug)?;
        runtime
            .bind_attacker_lease(actor, session, current.current_character_lease())
            .map_err(debug)?;
        owner
            .initialize_admitted_position(&mut runtime, actor, session, &decided)
            .await
            .map_err(debug)?;
        actor
    };
    assert!(owner.track_restored(session, actor, &decided, fence));
    let mut successor = AdmittedSession {
        game_session_id: session,
        runtime_actor: Some(actor),
        controller: Some(ControllerBinding {
            transport: current.current_transport().ok_or("successor controller")?,
            account_id: id(40),
        }),
        item_fence: Some(fence.item_fence()),
        continuity: SessionContinuity {
            connection_generation: current.current_connection_generation().get(),
            selected_capabilities: old.continuity.selected_capabilities,
            ..SessionContinuity::FRESH
        },
        ..old
    };
    owner.admit_progression_session(&mut successor).await;
    owner.admit_premium(id(40), session);
    owner.admit_quest_session(&successor).await;
    Ok(successor)
}
