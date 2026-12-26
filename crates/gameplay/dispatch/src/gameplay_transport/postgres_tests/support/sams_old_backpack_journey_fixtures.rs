use super::fixture::{Harness, debug, id, run};
use super::{AdmittedSession, ComposedFreshAdmission, Dependencies, TestResult};
use crate::durability::fresh_admission::FreshAdmissionStore;
use crate::foundation::ChannelContentPin;
use crate::gameplay_transport::capabilities::SelectedCapabilities;
use crate::gameplay_transport::connection::{
    ControllerBinding, FirstEntryOutcome, FreshAdmissionAuthority, LogoutReply, SessionContinuity,
};
use crate::gameplay_transport::last_position::AdmissionPosition;
use crate::gameplay_transport::quest_log::QuestLogLines;
use oteryn_gameplay_entities::content_adapters::NativeGameplayRuntimeExt;
use oteryn_gameplay_quests::quest::{
    loader::load_embedded_quest_state, log::loader::load_embedded_quest_log,
    reward_callbacks::load_for, world_callbacks::Position,
};
use oteryn_protocol_oteryn::logout::LogoutResult;
use oteryn_protocol_oteryn::npc_service::NpcIntentDisposition;
use oteryn_protocol_oteryn::quest_log::{
    COMMAND_TYPE_QUEST_LOG_QUERY, QuestLogQuery, QuestLogView, decode_quest_log,
    encode_quest_log_query,
};
use oteryn_protocol_oteryn::world_object::UseDisposition;
use oteryn_protocol_oteryn::world_spatial::StepDirection;
use std::{sync::Arc, time::Duration};

const QUEST: &str = "oteryn:quest.sam_s_old_backpack_quest";
const STAGE: &str = "oteryn:quest-progress/quest/u7_5/sams_old_backpack/sams_old_backpack_npc";
const DOOR: &str = "oteryn:quest-progress/quest/u7_5/sams_old_backpack/sams_old_backpack_door";
const BACKPACK: &str = "oteryn:item.tibia.i3244";
const ARMOR: &str = "oteryn:item.tibia.i3397";
const CHEST_CLAIM: &str = "oteryn:quest-callback/qd-sams-old-backpack-chest";

pub(super) fn journey() -> TestResult {
    run(async |admin| {
        let h =
            Harness::create_with_admission_seed(admin, "sams_old_backpack_journey", false, false)
                .await?;
        eprintln!("POSTGRES_CASE_STARTED sams_old_backpack_full_journey");
        let result = play(&h).await;
        h.cleanup().await?;
        result?;
        eprintln!("POSTGRES_CASE_COMPLETED sams_old_backpack_full_journey");
        Ok(())
    })
}

async fn play(h: &Harness) -> TestResult {
    let request = super::prepare_current_session(h).await?;
    let seal = h.recovery.seal_current().map_err(debug)?;
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let world_id = crate::foundation::WorldId::decode(&id(42)).map_err(debug)?;
    let (controller, activation) =
        super::death_ml_loss_composed_fixtures::production_generation_with_pin(
            world_id,
            "content-1",
        )?;
    let generation = controller.active().ok_or("production generation")?;
    let native = generation.native_gameplay().ok_or("native gameplay")?;
    let start = super::qd_world_fixtures::start(super::qd_world_fixtures::SAMS)?;
    let world = super::qd_world_fixtures::world(super::qd_world_fixtures::SAMS, native)?;
    let cells = world
        .movement_cells(activation.qualified_room().movement_cells())
        .map_err(debug)?;
    let entry = (
        i32::from(start.x),
        i32::from(start.y),
        -i16::from(start.floor),
    );
    let frame = world.frame_binding_digest(world_id);
    let map = world.map_revision_digest();
    let room = activation
        .qualified_room()
        .bundle_view(
            cells.clone(),
            frame,
            map,
            crate::content::NativeEntryStart {
                x: entry.0,
                y: entry.1,
                floor: entry.2,
            },
        )
        .ok_or("Dwarven mines movement room")?;
    let pin = ChannelContentPin::from_activation(
        world_id,
        1,
        generation.identity().server_artifact_digest(),
        generation.identity().client_artifact_digest(),
        frame,
        map,
        entry,
    );
    let mut deps =
        Dependencies::with_content_and_capacity(pin, room.clone(), native.spell_book().clone(), 4)?;
    deps.combat_room = Some(room);
    let mut owner = deps.owner(h, &authority);
    owner.active_generation = Some(generation);
    owner.movement_cells = (&cells).into();
    owner.clock_origin = owner
        .clock_origin
        .checked_sub(Duration::from_secs(120))
        .ok_or("owner clock")?;
    let lowered = load_embedded_quest_state("content-1").map_err(debug)?;
    owner.quest_catalogue = Some(Arc::new(lowered.catalogue().clone()));
    let journal = load_embedded_quest_log(&lowered)?.content;
    let index = journal
        .active()
        .quests()
        .iter()
        .position(|quest| quest.key == QUEST && quest.shown_in_quest_log)
        .ok_or("Sam's Old Backpack journal line")?;
    let index = u32::try_from(index)?;
    owner.quest_log_content = Some(QuestLogLines::new(journal).ok_or("journal bounds")?);
    let mut admitted = deps.admitted;
    let session = admitted.game_session_id;
    let actor = deps.actor;
    let store = FreshAdmissionStore::from_root(h.root.clone());
    let current = store.current_session(session).await?;
    {
        let mut runtime = deps.runtime.lock().await;
        runtime
            .initialize_first_entry_position(actor)
            .map_err(debug)?;
        runtime
            .bind_attacker_lease(actor, session, current.current_character_lease())
            .map_err(debug)?;
    }
    admitted.first_entry = FirstEntryOutcome::Positioned;
    let fence = owner
        .current_quest_fence(session)
        .await
        .map_err(debug)?
        .ok_or("admission fence")?;
    admitted.item_fence = Some(fence.item_fence());
    sqlx::query("INSERT INTO game_control_scope_grants VALUES (session_user, encode($1,'hex')::uuid, encode($2,'hex')::uuid, 4)")
        .bind(id(42).as_slice()).bind(id(43).as_slice()).execute(&h.pool).await?;
    sqlx::query("SELECT game_content_record_activation(encode($1,'hex')::uuid, encode($2,'hex')::uuid, 1, NULL, $3, $4, $5)")
        .bind(id(42).as_slice()).bind(id(43).as_slice()).bind(generation.identity().server_artifact_digest().as_slice())
        .bind(generation.identity().client_artifact_digest().as_slice()).bind(frame.as_slice()).execute(&h.pool).await?;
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
    deps.initialize(&owner).await;
    owner.admit_progression_session(&mut admitted).await;
    owner.admit_quest_session(&admitted).await;
    assert!(owner.track_restored(session, actor, &AdmissionPosition::FirstLogin, fence));
    admitted.continuity.selected_capabilities =
        SelectedCapabilities::select(owner.offered_capabilities(), &[4, 6, 11, 13, 15, 16, 18])
            .ok_or("quest capabilities")?;
    let plain = admitted.continuity.selected_capabilities;
    let callbacks = load_for(lowered.catalogue()).map_err(debug)?;
    let sam = callbacks
        .iter()
        .find(|row| row.key == "oteryn:quest-reward/sam-backpack")
        .ok_or("Sam hand-in")?;
    let kroox = callbacks
        .iter()
        .find(|row| row.key == "oteryn:quest-reward/qd-sams-old-backpack-kroox")
        .ok_or("Kroox permission")?;
    let chest = super::qd_world_fixtures::callback(super::qd_world_fixtures::SAMS)?;
    let chest_position = chest.selector.position.ok_or("source chest position")?;
    // The authored mine entrance is one tile south of the approach and one
    // tile north of the chest. The qd crop verifies the exact native door.
    let gate = Position {
        y: start.y + 1,
        ..start
    };
    let [sam_contact, kroox_contact] = super::classic_quests_fixtures::install_positions(
        &owner,
        &admitted,
        [&sam.npc, &kroox.npc],
        [
            Position {
                x: 32454,
                y: 31965,
                floor: -14,
            },
            Position {
                x: 32456,
                y: 31965,
                floor: -14,
            },
        ],
    )
    .await?;
    super::qd_world_fixtures::select_talk_capabilities(&owner, &mut admitted, &[3, 6])?;
    let talk = super::qengine_rewards_fixtures::wire_conversation;
    let use_at = super::qd_world_fixtures::use_at;

    assert_eq!(snapshot(h).await?, (0, 0, false, 0, 0, 0, 0));
    assert_journal(&mut owner, &mut admitted, index, 0).await?;
    assert_eq!(
        talk(
            &mut owner,
            &mut admitted,
            kroox_contact,
            kroox,
            false,
            vec!["hi", "sam sent me"]
        )
        .await?
        .0,
        NpcIntentDisposition::Rejected,
    );
    assert_ne!(
        use_at(&mut owner, &mut admitted, gate, plain).await?,
        UseDisposition::Committed
    );
    let requirements = lowered
        .catalogue()
        .authored_bindings()
        .and_then(|bindings| {
            bindings
                .quests
                .iter()
                .find(|binding| binding.quest == QUEST)
        })
        .and_then(|binding| binding.admission.as_ref())
        .ok_or("Sam's quest admission")?;
    assert!(!requirements.premium);
    assert!(requirements.prerequisites.is_empty());
    let required = requirements.minimum_level;
    super::questpc6_fibula_route_fixtures::level(
        &owner,
        &mut admitted,
        required.checked_sub(1).ok_or("level requirement")?,
    )
    .await?;
    let (_, build) =
        super::character_build_fixtures::initialize_build(&owner, session, "knight", 220).await?;
    super::annihilator_combat::prepare_supplies(&owner, &admitted, &build, false).await?;
    owner.states.level_refresh.mark([fence.character_id]);
    Box::pin(owner.refresh_level_up_vitals(actor, session)).await;

    // The source Orc is staged in the mine crop alongside the two contacts.
    // Its health, attacks, corpse and items are resolved by the production owners.
    let raids = oteryn_gameplay_encounter_rules::raid::RaidCatalogue::embedded().map_err(debug)?;
    let raid_key =
        oteryn_gameplay_content::content::ProductionKey::new("raid:venore.orcsambackpack")
            .map_err(debug)?;
    let raid = raids.get(&raid_key).ok_or("Sam's backpack raid")?;
    let selected = raid
        .select(generation.identity().server_artifact_digest(), id(91))
        .map_err(debug)?;
    let [spawn] = selected
        .definition
        .waves
        .first()
        .ok_or("backpack raid wave")?
        .entries
        .as_slice()
    else {
        return Err("expected the one loot-bearing orc".into());
    };
    assert_eq!(spawn.count, 1);
    hunt_backpack(&mut owner, &mut admitted, h, spawn.creature.as_str(), start).await?;
    assert_eq!(snapshot(h).await?, (0, 0, false, 1, 0, 0, 0));
    assert_journal(&mut owner, &mut admitted, index, 0).await?;
    assert_eq!(
        talk(
            &mut owner,
            &mut admitted,
            sam_contact,
            sam,
            false,
            vec!["hi", "backpack", "yes", "yes"]
        )
        .await?
        .0,
        NpcIntentDisposition::Rejected,
        "Sam refuses the carried backpack below the quest's minimum level",
    );
    assert_eq!(snapshot(h).await?, (0, 0, false, 1, 0, 0, 0));
    super::questpc6_fibula_route_fixtures::level(&owner, &mut admitted, required).await?;
    owner.refresh_quest_session(session, false).await;
    assert_eq!(
        talk(
            &mut owner,
            &mut admitted,
            sam_contact,
            sam,
            false,
            vec!["hi", "backpack", "yes", "yes"]
        )
        .await?
        .0,
        NpcIntentDisposition::Ok,
    );
    assert_eq!(snapshot(h).await?, (1, 0, false, 0, 0, 0, 1));
    assert_journal(&mut owner, &mut admitted, index, 1).await?;
    assert_eq!(
        talk(
            &mut owner,
            &mut admitted,
            kroox_contact,
            kroox,
            false,
            vec!["hi", "sam sent me"]
        )
        .await?
        .0,
        NpcIntentDisposition::Ok,
    );
    assert_eq!(snapshot(h).await?, (2, 1, false, 0, 0, 0, 1));
    assert_journal(&mut owner, &mut admitted, index, 2).await?;
    assert_eq!(
        use_at(&mut owner, &mut admitted, gate, plain).await?,
        UseDisposition::Committed
    );
    let caps = std::mem::replace(&mut admitted.continuity.selected_capabilities, plain);
    super::annihilator_route_fixtures::step(&mut owner, &mut admitted, StepDirection::South)
        .await?;
    admitted.continuity.selected_capabilities = caps;
    assert_eq!(
        use_at(&mut owner, &mut admitted, chest_position, plain).await?,
        UseDisposition::Committed
    );
    let earned = (3, 1, true, 0, 1, 1, 1);
    assert_eq!(snapshot(h).await?, earned);
    assert_journal(&mut owner, &mut admitted, index, 3).await?;

    // The reward alcove is a no-logout zone. Reopen the quest door from
    // inside and return to the source approach before releasing this session.
    assert_eq!(
        use_at(&mut owner, &mut admitted, gate, plain).await?,
        UseDisposition::Committed
    );
    let caps = std::mem::replace(&mut admitted.continuity.selected_capabilities, plain);
    super::annihilator_route_fixtures::step(&mut owner, &mut admitted, StepDirection::North)
        .await?;
    admitted.continuity.selected_capabilities = caps;

    let mut successor = reconnect(&mut owner, &deps, h, admitted).await?;
    let actor = successor.runtime_actor.ok_or("successor actor")?;
    let position = super::full_world_support::position(&owner, actor).await?;
    assert_eq!(
        position,
        super::quest_world_callbacks_fixtures::local(start)
    );
    assert_eq!(snapshot(h).await?, earned);
    assert_journal(&mut owner, &mut successor, index, 3).await?;
    assert_eq!(
        use_at(&mut owner, &mut successor, gate, plain).await?,
        UseDisposition::Committed,
        "the successor can still exercise Kroox's permission"
    );
    let position = super::full_world_support::position(&owner, actor).await?;
    assert_eq!(position, super::quest_world_callbacks_fixtures::local(gate));
    assert_eq!(
        use_at(&mut owner, &mut successor, chest_position, plain).await?,
        UseDisposition::Rejected
    );
    assert_eq!(snapshot(h).await?, earned);
    Ok(())
}

async fn snapshot(h: &Harness) -> TestResult<(i64, i64, bool, i64, i64, i64, i64)> {
    Ok(sqlx::query_as(
        "SELECT
         coalesce((SELECT value FROM game_character_quest_tracks WHERE track_key=$1),0),
         coalesce((SELECT value FROM game_character_quest_tracks WHERE track_key=$2),0),
         EXISTS(SELECT 1 FROM game_character_quest_states WHERE quest_key=$3 AND completed_character_revision IS NOT NULL),
         (SELECT coalesce(sum(quantity),0)::bigint FROM game_item_instances WHERE definition_production_key=$4 AND lifecycle=1),
         (SELECT coalesce(sum(i.quantity),0)::bigint FROM game_item_container_entries e JOIN game_item_instances i USING(item_instance_id)
          WHERE i.definition_production_key=$5 AND i.lifecycle=1),
         (SELECT count(*) FROM game_reward_claims AS claim
          JOIN game_reward_claim_mint_receipts AS mint
            ON mint.transaction_id=claim.claimed_transaction_id
            AND mint.character_id=claim.character_id
            AND mint.claim_production_key=claim.claim_production_key
          JOIN game_item_container_entries AS carried
            ON carried.item_instance_id=mint.item_instance_id
            AND carried.character_id=claim.character_id
          WHERE claim.claim_family='RewardClaim' AND claim.claim_production_key=$6
            AND mint.quantity=1),
         (SELECT count(*) FROM game_account_achievements WHERE achievement_key='oteryn:achievement/backpack_tourist')",
    ).bind(STAGE).bind(DOOR).bind(QUEST).bind(BACKPACK).bind(ARMOR).bind(CHEST_CLAIM).fetch_one(&h.pool).await?)
}

async fn assert_journal(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    index: u32,
    stage: i64,
) -> TestResult {
    use crate::gameplay_transport::quest_log::QUEST_LOG_QUERY_WINDOW;
    tokio::time::timeout(QUEST_LOG_QUERY_WINDOW * 2, async {
        let mut poll = tokio::time::interval(Duration::from_millis(20));
        loop {
            let mut queries = admitted.continuity.quest_log.queries;
            if queries.admit(tokio::time::Instant::now()) {
                break;
            }
            poll.tick().await;
        }
    })
    .await
    .map_err(|_| "quest log query window did not reopen")?;
    let sequence = admitted.continuity.next_command_id;
    if stage == 0 {
        let wire = super::quest_world_callbacks_fixtures::wire(
            owner,
            admitted,
            sequence,
            COMMAND_TYPE_QUEST_LOG_QUERY,
            encode_quest_log_query(&QuestLogQuery::ListOnly).map_err(debug)?,
        )
        .await?;
        let Some(QuestLogView::List(entries)) = decode_quest_log(&wire).map_err(debug)?.view else {
            return Err("expected a production quest log list".into());
        };
        assert!(entries.iter().all(|row| row.quest_index != index));
        return Ok(());
    }
    use oteryn_protocol_oteryn::{
        ClientCommandValue, CommandStatus, MessageType, decode_command_result, decode_state_delta,
        decode_wire_envelope, encode_client_command,
    };
    let payload =
        encode_quest_log_query(&QuestLogQuery::Quest { quest_index: index }).map_err(debug)?;
    let frame = encode_client_command(
        admitted.continuity.connection_generation,
        &ClientCommandValue {
            command_id: sequence,
            command_type: COMMAND_TYPE_QUEST_LOG_QUERY,
            payload: &payload,
        },
    )
    .map_err(debug)?;
    let mut input = u32::try_from(frame.len())?.to_be_bytes().to_vec();
    input.extend(frame);
    use crate::gameplay_transport::connection::{ConnectionEnd, IDLE_LIVENESS, serve_admitted};
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let (mut server, mut client) = tokio::io::duplex(1 << 20);
    client.write_all(&input).await?;
    client.shutdown().await?;
    let end = serve_admitted(&mut server, *admitted, owner, IDLE_LIVENESS).await;
    let ConnectionEnd::AdmittedThenDisconnected(next) = end else {
        return Err(format!("quest log connection ended: {end:?}").into());
    };
    *admitted = next;
    drop(server);
    let mut output = Vec::new();
    client.read_to_end(&mut output).await?;
    let mut frames = output.as_slice();
    let mut line = None;
    while !frames.is_empty() {
        let frame = crate::gameplay_transport::tcp_tls::read_frame(&mut frames).await?;
        let envelope = decode_wire_envelope(&frame).map_err(debug)?;
        if envelope.message_type() == MessageType::CommandResult {
            let result = decode_command_result(envelope.payload()).map_err(debug)?;
            assert_eq!(result.command_id, sequence);
            assert_eq!(
                result.status,
                CommandStatus::Accepted,
                "Sam's journal at stage {stage}"
            );
        } else if envelope.message_type() == MessageType::StateDelta {
            let delta = decode_state_delta(envelope.payload()).map_err(debug)?;
            if delta.domain_id == 16
                && let Some(QuestLogView::Line(projected)) =
                    decode_quest_log(delta.payload).map_err(debug)?.view
            {
                line = Some(projected);
            }
        }
    }
    let line = line.ok_or_else(|| format!("Sam's quest log line missing at stage {stage}"))?;
    assert_eq!(line.quest_index, index);
    assert_eq!(line.completed, stage == 3);
    let [mission] = line.missions.as_slice() else {
        return Err("expected exactly one Dwarven Armor mission".into());
    };
    assert_eq!(mission.name, "Dwarven Armor Quest");
    assert_eq!(mission.done, stage == 3);
    let expected = match stage {
        1 => "b58ccab94c1b1ceadf5dec092df04bf2598ec7da09e53faebfefb336555a9dd1",
        2 => "aac3ee00c8f6983c72542922136fff2e7d947c7e7a33ac4f43bc83ca662944fa",
        3 => "d6f1c25dcc3ba305dc9a050260aa7f1aedeb61f6cb2d6f4613477de95d95733b",
        _ => return Err("unexpected Dwarven Armor mission stage".into()),
    };
    use sha2::{Digest, Sha256};
    assert_eq!(
        oteryn_world_bundle::npc::hex(&Sha256::digest(mission.text.as_bytes())),
        expected,
        "source journal text at stage {stage}"
    );
    Ok(())
}

async fn reconnect(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    deps: &Dependencies,
    h: &Harness,
    previous: AdmittedSession,
) -> TestResult<AdmittedSession> {
    let combat = owner
        .combat_lock_fact(
            previous.runtime_actor.ok_or("outgoing actor")?,
            previous.game_session_id,
        )
        .await;
    if let Some(deadline) = combat.pve_in_fight_until {
        let remaining = deadline
            .get()
            .checked_sub(combat.sampled_at().get())
            .ok_or("combat deadline precedes its sample")?;
        owner.clock_origin = owner
            .clock_origin
            .checked_sub(Duration::from_micros(remaining))
            .ok_or("combat deadline clock")?;
    }
    assert_eq!(
        owner.logout_session(previous).await,
        LogoutReply::Result(LogoutResult::Accepted)
    );
    let session = super::full_world_support::relogin(h).await?;
    assert_ne!(session, previous.game_session_id);
    assert!(
        owner
            .current_quest_fence(previous.game_session_id)
            .await
            .map_err(debug)?
            .is_none()
    );
    let current = FreshAdmissionStore::from_root(h.root.clone())
        .current_session(session)
        .await?;
    let prior_fence = previous.item_fence.ok_or("old item fence")?;
    let fence = owner
        .current_quest_fence(session)
        .await
        .map_err(debug)?
        .ok_or("relog fence")?;
    assert_eq!(
        fence.character_lease_generation,
        prior_fence.character_lease_generation + 1
    );
    let position = owner.read_admission_position(fence).await.map_err(debug)?;
    assert!(matches!(position, AdmissionPosition::Stored(_)));
    let actor = {
        let mut runtime = owner.runtime.lock().await;
        let reservation = runtime.reserve_fresh_session(session).map_err(debug)?;
        let actor = runtime.commit_fresh_session(reservation).map_err(debug)?;
        runtime
            .bind_attacker_lease(actor, session, current.current_character_lease())
            .map_err(debug)?;
        owner
            .initialize_admitted_position(&mut runtime, actor, session, &position)
            .await
            .map_err(debug)?;
        actor
    };
    assert!(owner.track_restored(session, actor, &position, fence));
    let mut successor = AdmittedSession {
        game_session_id: session,
        runtime_actor: Some(actor),
        item_fence: Some(fence.item_fence()),
        controller: Some(ControllerBinding {
            transport: current.current_transport().ok_or("successor controller")?,
            account_id: id(40),
        }),
        continuity: SessionContinuity {
            connection_generation: current.current_connection_generation().get(),
            selected_capabilities: previous.continuity.selected_capabilities,
            ..SessionContinuity::FRESH
        },
        ..previous
    };
    deps.initialize_player(owner, actor, session).await;
    owner.admit_progression_session(&mut successor).await;
    owner.admit_quest_session(&successor).await;
    Ok(successor)
}

async fn hunt_backpack(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    h: &Harness,
    creature: &str,
    start: Position,
) -> TestResult {
    use super::annihilator_combat::command;
    use super::creature_push_fixtures::{reference, spawn};
    use super::quest_world_callbacks_fixtures::{local, wire};
    use oteryn_protocol_oteryn::attack::*;
    use oteryn_protocol_oteryn::quick_loot::*;

    let plain = admitted.continuity.selected_capabilities;
    admitted.continuity.selected_capabilities = SelectedCapabilities::select(
        owner.offered_capabilities(),
        &[4, 6, 12, 14, CAPABILITY_ATTACK_V1, 98, 179, 180],
    )
    .ok_or("combat and quick loot capabilities")?;
    let player = admitted.runtime_actor.ok_or("hunter")?;
    let session = admitted.game_session_id;
    let native = owner
        .active_generation
        .and_then(|active| active.native_gameplay())
        .ok_or("native gameplay")?;
    native
        .install_companion_policies(&mut *owner.runtime.lock().await)
        .map_err(debug)?;
    let target = spawn(
        owner,
        creature,
        local(Position {
            x: start.x - 1,
            ..start
        }),
    )
    .await?;
    let entity = reference(owner, target).await?;
    command(
        owner,
        admitted,
        COMMAND_TYPE_FIGHT_MODES_INTENT,
        encode_fight_modes_intent(&FightModes {
            fight_mode: FightMode::Offensive,
            ..FightModes::DEFAULT
        }),
    )
    .await?;
    command(
        owner,
        admitted,
        COMMAND_TYPE_ATTACK_TARGET_INTENT,
        encode_attack_target_intent(Some(&entity)).map_err(debug)?,
    )
    .await?;
    for _ in 0..64 {
        owner.refresh_attack_weapon(player, session).await;
        owner.drain_auto_attacks().await;
        if !owner.runtime.lock().await.contains_live_creature(target) {
            break;
        }
        owner.clock_origin = owner
            .clock_origin
            .checked_sub(Duration::from_secs(2))
            .ok_or("attack clock")?;
    }
    assert!(
        !owner.runtime.lock().await.contains_live_creature(target),
        "ATTACK must defeat the source Orc"
    );
    assert!(
        owner
            .states
            .attack
            .lock()
            .await
            .kills()
            .has_session(session)
    );
    assert_eq!(
        owner.drain_kill_rewards(session).await,
        crate::gameplay_transport::kill_reward::DrainOutcome::Drained
    );
    let corpse = owner
        .runtime
        .lock()
        .await
        .visible_corpses()
        .into_iter()
        .find(|corpse| corpse.identity == target.corpse_identity())
        .ok_or("Orc corpse")?;
    let (item_id, count): (sqlx::types::Uuid, i64) = sqlx::query_as(
        "SELECT i.item_instance_id,i.quantity::bigint FROM game_item_corpse_container_entries e
         JOIN game_item_instances i USING(item_instance_id)
         WHERE e.parent_item_instance_id=encode($1,'hex')::uuid AND i.definition_production_key=$2",
    )
    .bind(corpse.item.item_instance_id.as_slice())
    .bind(BACKPACK)
    .fetch_one(&h.pool)
    .await?;
    assert_eq!(count, 1);
    let payload = encode_quick_loot_request(&QuickLootRequest {
        action: QuickLootAction::Click,
        corpse: Some(corpse.identity),
        category: None,
        recipient: None,
        recipient_id: None,
        fallback_to_main: false,
        filter_mode: None,
        filter_definition_ref: None,
    })
    .map_err(debug)?;
    let sequence = admitted.continuity.next_command_id;
    let reply = wire(owner, admitted, sequence, COMMAND_TYPE_QUICK_LOOT, payload).await?;
    let moved = decode_quick_loot_result(&reply).map_err(debug)?;
    assert!(moved.items.iter().any(|item| item.accepted));
    let carried: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM game_item_container_entries WHERE item_instance_id=$1
           AND character_id=encode($2,'hex')::uuid)
         AND NOT EXISTS(SELECT 1 FROM game_item_corpse_container_entries WHERE item_instance_id=$1)",
    ).bind(item_id).bind(id(41).as_slice()).fetch_one(&h.pool).await?;
    assert!(
        carried,
        "Quick Loot moves the source backpack into the player's custody"
    );
    admitted.continuity.selected_capabilities = plain;
    Ok(())
}
