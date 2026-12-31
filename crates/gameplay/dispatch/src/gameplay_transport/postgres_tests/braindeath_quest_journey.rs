//! Qualify the Braindeath quest at the Beregar coffin, whose bag stays a once-only chest reward.
use std::{sync::Arc, time::Duration};

use super::fixture::{Harness, debug, id};
use super::quest_world_callbacks_fixtures::wire;
use super::{AdmittedSession, ComposedFreshAdmission, Dependencies, TestResult};
use crate::durability::fresh_admission::FreshAdmissionStore;
use crate::foundation::ChannelContentPin;
use crate::gameplay_transport::{
    capabilities::SelectedCapabilities,
    connection::{
        ControllerBinding, FirstEntryOutcome, FreshAdmissionAuthority, LogoutReply,
        SessionContinuity,
    },
    item_ref_admission::NativeItemWeights,
    last_position::AdmissionPosition,
    quest_log::{QUEST_LOG_QUERY_WINDOW, QuestLogLines},
    spell_premium_coordinator::{SpellPremiumCoordinator, purchase_fixture},
};
use crate::map::{overlay::TilePos, view::MapFacts};
use oteryn_gameplay_entities::content_adapters::NativeGameplayRuntimeExt;
use oteryn_gameplay_quests::quest::{
    loader::load_embedded_quest_state, log::loader::load_embedded_quest_log,
};
use oteryn_protocol_oteryn::{
    attack::{
        AttackIntentDisposition, COMMAND_TYPE_ATTACK_TARGET_INTENT, encode_attack_intent_result,
        encode_attack_target_intent,
    },
    logout::LogoutResult,
    quest_log::{
        COMMAND_TYPE_QUEST_LOG_QUERY, QuestLogQuery, QuestLogView, decode_quest_log,
        encode_quest_log_query,
    },
    world_object::{UseDisposition, WorldObjectTarget},
    world_spatial::StepDirection::{East, West},
    world_spatial_entities::EntityRef,
};

const QUEST: &str = "oteryn:quest.authored.braindeath_quest";
const STAGE: &str = "oteryn:quest-progress/chosen/braindeath/stage";
const KILLS: &str = "oteryn:quest-progress/chosen/braindeath/kills";
const GUARDIAN: &str = "oteryn:quest-death/braindeath";
const COFFIN: &str = oteryn_gameplay_quests::quest::world_callbacks::BRAINDEATH_COFFIN;
const CLAIM: &str = "oteryn:reward-claim.quest.u8_4.the_hidden_city_of_beregar.bpthe_undeath_stare";
/// Crystal startup/tables/chest.lua:2709-2716, sorted as `assert_rewards` reads them.
const BAG: [(&str, &str, i64); 6] = [
    ("", "oteryn:item.tibia.i2867", 1),
    ("oteryn:item.tibia.i2867", "oteryn:item.tibia.i239", 2),
    ("oteryn:item.tibia.i2867", "oteryn:item.tibia.i268", 1),
    ("oteryn:item.tibia.i2867", "oteryn:item.tibia.i3003", 1),
    ("oteryn:item.tibia.i2867", "oteryn:item.tibia.i3035", 13),
    ("oteryn:item.tibia.i2867", "oteryn:item.tibia.i3457", 1),
];

#[test]
fn braindeath_quest_full_journey() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run_async(async |admin| {
        let h =
            Harness::create_with_admission_seed(admin, "braindeath_journey", false, false).await?;
        let result = play(&h, false).await;
        h.cleanup().await?;
        result?;
        eprintln!("POSTGRES_CASE_COMPLETED braindeath_quest_full_journey");
        Ok(())
    })
}

#[test]
fn coffin_requires_free_capacity_above_its_contents() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run_async(async |admin| {
        let h = Harness::create_with_admission_seed(admin, "coffin_capacity", false, false).await?;
        let result = play(&h, true).await;
        h.cleanup().await?;
        result
    })
}

async fn play(h: &Harness, check_threshold: bool) -> TestResult {
    let request = super::prepare_current_session(h).await?;
    let seal = h.recovery.seal_current().map_err(debug)?;
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let world_id = super::fence(1)?.runtime_scope.world_id();
    let (controller, activation) =
        super::death_ml_loss_composed_fixtures::production_generation_with_pin(
            world_id,
            "content-1",
        )?;
    super::tutorial_vitals_fixture::publish_native_activation(h, &activation).await?;
    let generation = controller.active().ok_or("production generation")?;
    let native = generation.native_gameplay().ok_or("native gameplay")?;
    let source = load_embedded_quest_state("content-1").map_err(debug)?;
    let journal = load_embedded_quest_log(&source)?.content;
    let journal_index = u32::try_from(
        journal
            .active()
            .quests()
            .iter()
            .position(|entry| entry.key == QUEST && entry.shown_in_quest_log)
            .ok_or("Braindeath has no production quest log entry")?,
    )?;

    let callbacks = oteryn_gameplay_quests::quest::world_callbacks::load_for(source.catalogue())
        .map_err(debug)?;
    let entry = callbacks
        .iter()
        .find(|callback| callback.key == "oteryn:quest-callback/authored-braindeath")
        .ok_or("Beregar passage callback")?
        .selector
        .position
        .ok_or("passage position")?;
    let coffin = callbacks
        .iter()
        .find(|callback| callback.key == COFFIN)
        .ok_or("Beregar coffin callback")?;
    let at = coffin.selector.position.ok_or("coffin position")?;
    let start = TilePos {
        x: entry.x - 1,
        y: entry.y,
        floor: entry.floor,
    };
    let world = super::source_world_crop::world(
        start,
        TilePos {
            x: at.x,
            y: at.y,
            floor: at.floor,
        },
        start,
        native,
    )?;
    let cells = world
        .movement_cells(activation.qualified_room().movement_cells())
        .map_err(debug)?;
    let pin = ChannelContentPin::from_activation(
        world_id,
        1,
        generation.identity().server_artifact_digest(),
        generation.identity().client_artifact_digest(),
        activation.frame_binding().digest(),
        world.map_revision_digest(),
        (
            i32::from(start.x),
            i32::from(start.y),
            -i16::from(start.floor),
        ),
    );
    let deps = Dependencies::with_content_and_capacity(
        pin,
        activation.qualified_room().clone(),
        crate::spell::cast::v1_spell_book().map_err(debug)?,
        8,
    )?;
    let room = activation
        .qualified_room()
        .bundle_view(
            cells.clone(),
            activation.frame_binding().digest(),
            world.map_revision_digest(),
            crate::content::NativeEntryStart {
                x: i32::from(start.x),
                y: i32::from(start.y),
                floor: -i16::from(start.floor),
            },
        )
        .ok_or("qualified Beregar combat room")?;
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
    owner.rooms = crate::gameplay_transport::composed_test_owner::test_rooms(None, Some(&room));
    owner.active_generation = Some(generation);
    owner.movement_cells = (&cells).into();
    owner.quest_catalogue = Some(Arc::new(source.catalogue().clone()));
    owner.quest_log_content = Some(QuestLogLines::new(journal).ok_or("quest log bounds")?);

    let mut admitted = deps.admitted;
    let session = admitted.game_session_id;
    let store = FreshAdmissionStore::from_root(h.root.clone());
    let lease = store
        .current_session(session)
        .await?
        .current_character_lease();
    {
        let mut runtime = owner.runtime.lock().await;
        runtime
            .initialize_first_entry_position(deps.actor)
            .map_err(debug)?;
        runtime
            .bind_attacker_lease(deps.actor, session, lease)
            .map_err(debug)?;
        native
            .install_companion_policies(&mut runtime)
            .map_err(debug)?;
    }
    admitted.first_entry = FirstEntryOutcome::Positioned;
    admitted.continuity.selected_capabilities =
        SelectedCapabilities::select(owner.offered_capabilities(), &[4, 6, 13, 15, 16, 17])
            .ok_or("Braindeath capabilities")?;
    let fence = owner
        .current_quest_fence(session)
        .await
        .map_err(debug)?
        .ok_or("fresh fence")?;
    admitted.item_fence = Some(fence.item_fence());
    h.root
        .initialize_admission_equipment(
            &authority,
            &h.node,
            &fence.item_fence(),
            generation.identity().server_artifact_digest(),
            request.operation(),
        )
        .await
        .map_err(debug)?;
    let starter = crate::durability::starter_grant::StarterTemplate {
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
            &starter,
        )
        .await
        .map_err(debug)?;
    owner.admit_progression_session(&mut admitted).await;
    owner.admit_quest_session(&admitted).await;
    deps.initialize(&owner).await;
    assert!(owner.track_restored(session, deps.actor, &AdmissionPosition::FirstLogin, fence));

    let key = crate::map::view::placement_key(
        TilePos {
            x: at.x,
            y: at.y,
            floor: at.floor,
        },
        u8::try_from(coffin.selector.ordinal.ok_or("coffin placement ordinal")?)?,
    )
    .ok_or("coffin placement")?;
    let step = super::annihilator_route_fixtures::step;
    assert_progress(&owner, &admitted, h, (None, None), false).await?;
    step(&mut owner, &mut admitted, East).await?;
    assert_progress(&owner, &admitted, h, (None, None), false).await?;
    assert_unlisted(&owner, &mut admitted, journal_index).await?;

    owner.premium_coordinator = Some(&premium);
    owner.admit_premium(id(40), session);
    step(&mut owner, &mut admitted, West).await?;
    step(&mut owner, &mut admitted, East).await?;
    assert_progress(&owner, &admitted, h, (Some(1), Some(0)), false).await?;
    assert_journal(&owner, &mut admitted, journal_index, [false, false]).await?;
    assert_rewards(h, &[]).await?;
    if check_threshold {
        load_to_threshold(&owner, &admitted, h, entry).await?;
        for _ in 0..2 {
            assert_eq!(
                use_coffin(&mut owner, &mut admitted, key).await?,
                UseDisposition::Rejected
            );
            assert_progress(&owner, &admitted, h, (Some(1), Some(0)), false).await?;
            let claims: i64 = sqlx::query_scalar("SELECT count(*) FROM game_reward_claim_mint_reservations WHERE claim_production_key=$1")
                .bind(CLAIM).fetch_one(&h.pool).await?;
            assert_eq!(claims, 0);
        }
        return Ok(());
    }
    // Before the kill the coffin is only the chest, which does not touch the quest.
    assert_eq!(
        use_coffin(&mut owner, &mut admitted, key).await?,
        UseDisposition::Committed
    );
    assert_rewards(h, &BAG).await?;
    assert_progress(&owner, &admitted, h, (Some(1), Some(0)), false).await?;
    assert_eq!(
        use_coffin(&mut owner, &mut admitted, key).await?,
        UseDisposition::NothingToUse
    );

    defeat_braindeath(&mut owner, &mut admitted).await?;
    assert_progress(&owner, &admitted, h, (Some(1), Some(1)), false).await?;
    assert_journal(&owner, &mut admitted, journal_index, [true, false]).await?;

    assert_eq!(
        use_coffin(&mut owner, &mut admitted, key).await?,
        UseDisposition::Committed
    );
    assert_progress(&owner, &admitted, h, (Some(3), Some(1)), true).await?;
    assert_journal(&owner, &mut admitted, journal_index, [true, true]).await?;
    assert_rewards(h, &BAG).await?;

    owner.clock_origin -= Duration::from_secs(120);
    assert_eq!(
        owner.logout_session(admitted).await,
        LogoutReply::Result(LogoutResult::Accepted)
    );
    let successor = super::full_world_support::relogin(h).await?;
    assert_ne!(successor, session);
    let current = store.current_session(successor).await?;
    let next = owner
        .current_quest_fence(successor)
        .await
        .map_err(debug)?
        .ok_or("successor fence")?;
    assert_eq!(next.character_id, fence.character_id);
    assert_eq!(
        next.character_lease_generation,
        fence.character_lease_generation + 1
    );
    let position = owner.read_admission_position(next).await.map_err(debug)?;
    assert!(matches!(position, AdmissionPosition::Stored(_)));
    let actor = {
        let mut runtime = owner.runtime.lock().await;
        let reservation = runtime.reserve_fresh_session(successor).map_err(debug)?;
        let actor = runtime.commit_fresh_session(reservation).map_err(debug)?;
        runtime
            .bind_attacker_lease(actor, successor, current.current_character_lease())
            .map_err(debug)?;
        owner
            .initialize_admitted_position(&mut runtime, actor, successor, &position)
            .await
            .map_err(debug)?;
        actor
    };
    assert!(owner.track_restored(successor, actor, &position, next));
    admitted = AdmittedSession {
        game_session_id: successor,
        runtime_actor: Some(actor),
        controller: Some(ControllerBinding {
            transport: current.current_transport().ok_or("successor controller")?,
            account_id: id(40),
        }),
        item_fence: Some(next.item_fence()),
        continuity: SessionContinuity {
            connection_generation: current.current_connection_generation().get(),
            selected_capabilities: admitted.continuity.selected_capabilities,
            ..SessionContinuity::FRESH
        },
        ..admitted
    };
    owner.admit_premium(id(40), successor);
    owner.admit_progression_session(&mut admitted).await;
    owner.admit_quest_session(&admitted).await;
    deps.initialize_player(&owner, actor, successor).await;
    assert_progress(&owner, &admitted, h, (Some(3), Some(1)), true).await?;
    assert_journal(&owner, &mut admitted, journal_index, [true, true]).await?;
    assert_rewards(h, &BAG).await?;
    assert_eq!(
        use_coffin(&mut owner, &mut admitted, key).await?,
        UseDisposition::NothingToUse
    );
    assert_rewards(h, &BAG).await
}

async fn defeat_braindeath(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
) -> TestResult {
    owner
        .refresh_quest_session(admitted.game_session_id, false)
        .await;
    let target = owner
        .quest_guardian_for_test(GUARDIAN)
        .await
        .ok_or("the objective did not spawn a native Braindeath")?;
    let entity = {
        let runtime = owner.runtime.lock().await;
        let snapshot = runtime.companion_snapshot(target).map_err(debug)?;
        assert_eq!(snapshot.health, snapshot.maximum_health);
        let row = runtime
            .visible_entities()
            .creatures
            .into_iter()
            .find(|row| row.actor == target)
            .ok_or("visible Braindeath")?;
        EntityRef {
            identity: target.placement_identity(),
            generation: row.generation,
        }
    };
    let reply = wire(
        owner,
        admitted,
        admitted.continuity.next_command_id,
        COMMAND_TYPE_ATTACK_TARGET_INTENT,
        encode_attack_target_intent(Some(&entity)).map_err(debug)?,
    )
    .await?;
    assert_eq!(
        reply,
        encode_attack_intent_result(AttackIntentDisposition::Ok)
    );
    let actor = admitted.runtime_actor.ok_or("hunter actor")?;
    let session = admitted.game_session_id;
    {
        // Use a high-level combat fixture so a full-health Braindeath falls in
        // a bounded number of ordinary swings with the native armor rules.
        let runtime = owner.runtime.lock().await;
        owner
            .states
            .spell_states
            .lock()
            .await
            .get_mut(&runtime, actor, session)
            .ok_or("hunter stats")?
            .facts
            .level = 10_000;
    }
    assert!(owner.refresh_source_party_presence(actor, session).await);
    for _ in 0..128 {
        owner.clock_origin -= Duration::from_secs(2);
        owner.refresh_attack_weapon(actor, session).await;
        owner.drain_auto_attacks().await;
        if owner
            .runtime
            .lock()
            .await
            .live_creature_health(target)
            .is_none()
        {
            super::qengine_kill_stories_fixtures::drain_deaths(owner, admitted, &[]).await?;
            return Ok(());
        }
    }
    Err("wire attacks failed to defeat the full-health Braindeath".into())
}

async fn use_coffin(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    key: u64,
) -> TestResult<UseDisposition> {
    let map = owner.bundle_map().ok_or("Beregar map")?;
    let mut placement = map.overlay.base().digest().to_vec();
    placement.extend_from_slice(&key.to_be_bytes());
    let target = WorldObjectTarget {
        placement,
        expected_revision: map.facts.object_revision(key),
    };
    super::annihilator_route_fixtures::use_target(owner, admitted, &target).await
}

async fn assert_progress(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &AdmittedSession,
    h: &Harness,
    tracks: (Option<i64>, Option<i64>),
    complete: bool,
) -> TestResult {
    let fence = owner
        .current_quest_fence(admitted.game_session_id)
        .await
        .map_err(debug)?
        .ok_or("current quest fence")?;
    let state = h
        .root
        .read_character_quest_state(owner.character, fence.character_id)
        .await
        .map_err(debug)?;
    assert_eq!(
        (
            state.tracks().get(STAGE).copied(),
            state.tracks().get(KILLS).copied()
        ),
        tracks
    );
    assert_eq!(
        state.states().get(QUEST).is_some_and(|row| row.completed),
        complete
    );
    Ok(())
}

async fn assert_unlisted(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    index: u32,
) -> TestResult {
    let payload = encode_quest_log_query(&QuestLogQuery::ListOnly).map_err(debug)?;
    let reply = wire(
        owner,
        admitted,
        admitted.continuity.next_command_id,
        COMMAND_TYPE_QUEST_LOG_QUERY,
        payload,
    )
    .await?;
    let Some(QuestLogView::List(entries)) = decode_quest_log(&reply).map_err(debug)?.view else {
        return Err("quest log list missing".into());
    };
    assert!(entries.iter().all(|entry| entry.quest_index != index));
    Ok(())
}

async fn assert_journal(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    index: u32,
    done: [bool; 2],
) -> TestResult {
    use oteryn_protocol_oteryn::{
        ClientCommandValue, MessageType, decode_state_delta, decode_wire_envelope,
        encode_client_command,
    };
    // Observe the live protocol rate window before issuing the next query.
    let deadline = tokio::time::Instant::now() + QUEST_LOG_QUERY_WINDOW;
    loop {
        let now = tokio::time::Instant::now();
        let mut queries = admitted.continuity.quest_log.queries;
        if queries.admit(now) {
            break;
        }
        if now >= deadline {
            return Err("quest log query window did not reopen".into());
        }
        tokio::task::yield_now().await;
    }
    let payload =
        encode_quest_log_query(&QuestLogQuery::Quest { quest_index: index }).map_err(debug)?;
    let command = encode_client_command(
        admitted.continuity.connection_generation,
        &ClientCommandValue {
            command_id: admitted.continuity.next_command_id,
            command_type: COMMAND_TYPE_QUEST_LOG_QUERY,
            payload: &payload,
        },
    )
    .map_err(debug)?;
    let mut input = u32::try_from(command.len())?.to_be_bytes().to_vec();
    input.extend(command);
    use crate::gameplay_transport::connection::{ConnectionEnd, IDLE_LIVENESS, serve_admitted};
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let (mut server, mut client) = tokio::io::duplex(1 << 20);
    client.write_all(&input).await?;
    client.shutdown().await?;
    let end = serve_admitted(&mut server, *admitted, owner, IDLE_LIVENESS).await;
    let ConnectionEnd::AdmittedThenDisconnected(next) = end else {
        return Err(format!("quest log connection: {end:?}").into());
    };
    *admitted = next;
    drop(server);
    let mut output = Vec::new();
    client.read_to_end(&mut output).await?;
    let mut frames = output.as_slice();
    while !frames.is_empty() {
        let frame = crate::gameplay_transport::tcp_tls::read_frame(&mut frames).await?;
        let envelope = decode_wire_envelope(&frame).map_err(debug)?;
        if envelope.message_type() == MessageType::StateDelta {
            let delta = decode_state_delta(envelope.payload()).map_err(debug)?;
            if delta.domain_id == 16
                && let Some(QuestLogView::Line(line)) =
                    decode_quest_log(delta.payload).map_err(debug)?.view
            {
                assert_eq!(line.quest_index, index);
                assert_eq!(line.completed, done[1]);
                assert_eq!(
                    line.missions
                        .iter()
                        .map(|mission| mission.done)
                        .collect::<Vec<_>>(),
                    done
                );
                assert!(line.missions.iter().all(|mission| !mission.text.is_empty()));
                return Ok(());
            }
        }
    }
    Err("Braindeath quest log line missing from LOG response".into())
}

async fn assert_rewards(h: &Harness, expected: &[(&str, &str, i64)]) -> TestResult {
    let inventory: Vec<(String, String, i64)> = sqlx::query_as(
        "WITH carried AS (
             SELECT i.item_instance_id, i.definition_production_key, i.quantity
             FROM game_item_container_entries e JOIN game_item_instances i USING (item_instance_id)
             WHERE e.character_id=encode($1,'hex')::uuid AND i.lifecycle=1
         )
         SELECT '', definition_production_key, quantity::bigint FROM carried
         UNION ALL
         SELECT p.definition_production_key, i.definition_production_key, i.quantity::bigint
         FROM carried p JOIN game_item_nested_entries e ON e.parent_item_instance_id=p.item_instance_id
         JOIN game_item_instances i ON i.item_instance_id=e.item_instance_id WHERE i.lifecycle=1
         ORDER BY 1, 2, 3",
    ).bind(id(41).as_slice()).fetch_all(&h.pool).await?;
    assert_eq!(
        inventory
            .iter()
            .map(|(parent, item, count)| (parent.as_str(), item.as_str(), *count))
            .collect::<Vec<_>>(),
        expected
    );
    let claims: Vec<(String, String, bool)> = sqlx::query_as(
        "SELECT c.claim_family, c.claim_production_key, r.transaction_id IS NOT NULL AND c.next_allowed_at IS NULL
         FROM game_reward_claims c LEFT JOIN game_reward_claim_mint_receipts r
           ON r.transaction_id=c.claimed_transaction_id AND r.character_id=c.character_id
          AND r.claim_family=c.claim_family AND r.claim_production_key=c.claim_production_key
         WHERE c.character_id=encode($1,'hex')::uuid",
    ).bind(id(41).as_slice()).fetch_all(&h.pool).await?;
    if expected.is_empty() {
        assert!(claims.is_empty(), "{claims:?}");
    } else {
        assert_eq!(claims, [("RewardClaim".into(), CLAIM.into(), true)]);
    }
    Ok(())
}

async fn load_to_threshold(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &AdmittedSession,
    h: &Harness,
    position: oteryn_gameplay_quests::quest::world_callbacks::Position,
) -> TestResult {
    use crate::gameplay_transport::item_ref_admission::generation_item_facts;
    use oteryn_gameplay_quests::quest::world_callbacks::Offering;
    let native = owner
        .active_generation
        .and_then(|g| g.native_gameplay())
        .ok_or("native")?;
    let weight = |key: &str| -> TestResult<u64> {
        let facts = generation_item_facts(
            native,
            &crate::durability::item_mint::TypedDefinitionRef {
                family: "Item".into(),
                production_key: key.into(),
                revision_ref: "definition-r1".into(),
            },
        )
        .map_err(debug)?;
        Ok(u64::from(facts.weight.ok_or("weight")?))
    };
    let fence = admitted.item_fence.ok_or("equipment fence")?;
    let (level, vocation): (i64, String) = sqlx::query_as("SELECT level,coalesce(vocation,'none') FROM game_character_progression_state LEFT JOIN game_character_build_state USING(character_id) WHERE character_id=encode($1,'hex')::uuid").bind(fence.character_id.as_bytes().as_slice()).fetch_one(&h.pool).await?;
    let capacity = oteryn_gameplay_items::item_capacity::project_global_capacity_centi_oz(
        u32::try_from(level)?,
        &vocation,
    )
    .map_err(debug)?;
    let mut reward = 0;
    for (_, item, quantity) in BAG {
        reward += weight(item)? * u64::try_from(quantity)?;
    }
    let mut budget = capacity - weight("oteryn:item.tibia.i2854")? - reward;
    let mut occurrence = 8000;
    for (item, limit) in [
        ("oteryn:item.tibia.i3357", 1),
        ("oteryn:item.tibia.i3352", 1),
        ("oteryn:item.tibia.i3035", 100),
        ("oteryn:item.tibia.i3031", 100),
    ] {
        let unit = weight(item)?;
        assert!(unit > 0);
        while budget >= unit {
            let count = (budget / unit).min(limit);
            super::quest_world_callbacks_fixtures::input_item(
                owner,
                fence,
                &Offering {
                    position,
                    item: item.into(),
                    count: u16::try_from(count)?,
                },
                occurrence,
                true,
            )
            .await?;
            budget -= unit * count;
            occurrence += 1;
        }
    }
    assert!(
        reward + budget < 8200,
        "bag fits below Crystal's 82 oz floor"
    );
    Ok(())
}
