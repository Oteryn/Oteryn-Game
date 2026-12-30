//! The authored permanent Chyllfroest summit route on the committed source map.

use std::sync::Arc;

use super::fixture::{Harness, debug, id};
use super::full_world_support::{position, relogin_request};
use super::questpc8_authored_programmes_fixtures::{object_target, use_target};
use super::{AdmittedSession, ComposedFreshAdmission, Dependencies, TestResult};
use crate::content::channel_content_pin::ChannelContentPin;
use crate::durability::fresh_admission::FreshAdmissionStore;
use crate::foundation::MovementLocalPosition;
use crate::foundation::fresh_admission_durability::FreshAdmissionCommitRequestV1;
use crate::gameplay_transport::capabilities::SelectedCapabilities;
use crate::gameplay_transport::connection::{
    ControllerBinding, FirstEntryOutcome, FreshAdmissionAuthority, LogoutReply, SessionContinuity,
};
use crate::gameplay_transport::last_position::AdmissionPosition;
use crate::gameplay_transport::quest_log::{QUEST_LOG_QUERY_WINDOW, QuestLogLines};
use crate::gameplay_transport::spell_premium_coordinator::{
    SpellPremiumCoordinator, purchase_fixture,
};
use crate::map::overlay::TilePos;
use oteryn_gameplay_quests::quest::{
    loader::load_embedded_quest_state,
    log::loader::load_embedded_quest_log,
    world_callbacks::{self, Position},
};
use oteryn_protocol_oteryn::logout::LogoutResult;
use oteryn_protocol_oteryn::quest_log::{
    COMMAND_TYPE_QUEST_LOG_QUERY, QuestLogQuery, QuestLogView, decode_quest_log,
    encode_quest_log_query,
};
use oteryn_protocol_oteryn::world_object::UseDisposition;
use oteryn_protocol_oteryn::world_spatial::StepDirection::{East, West};

const QUEST: &str = "oteryn:quest.tinder_box_quest_chyllfroest";
const TRACK: &str = "oteryn:quest-progress/chosen/tinder-box/stage";
const ASCENT: &str = "oteryn:quest-callback/authored-tinder-box";
const CLAIM: &str = "oteryn:quest-callback/authored-tinder-box-bones";
const REWARD: &str = "oteryn:item.tibia.i20357";

#[test]
fn tinder_box_full_journey() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    let started = std::time::Instant::now();
    let result = super::kill_reward_e2e_fixtures::scenario_thread::run_async(async |admin| {
        super::reset();
        let h =
            Harness::create_with_admission_seed(admin, "tinder_box_journey", false, false).await?;
        eprintln!("POSTGRES_DATABASE_STARTED tinder_box_full_journey");
        let result = play(&h).await;
        h.cleanup().await?;
        result
    });
    eprintln!(
        "POSTGRES_CASE_COMPLETED tinder_box_full_journey duration={:?} success={}",
        started.elapsed(),
        result.is_ok()
    );
    result
}

async fn play(h: &Harness) -> TestResult {
    h.root.set_test_quest_clock(1_775_001_600)?;
    let lowered = load_embedded_quest_state("content-1").map_err(debug)?;
    let callbacks = world_callbacks::load_for(lowered.catalogue())?;
    let selector = |key| {
        callbacks
            .iter()
            .find(|row| row.key == key && row.quest == QUEST)
            .map(|row| &row.selector)
            .ok_or("Tinder Box callback selector")
    };
    let tile = |Position { x, y, floor }| TilePos { x, y, floor };
    let summit = tile(selector(ASCENT)?.position.ok_or("summit step")?);
    let bones = selector(CLAIM)?;
    let bones_at = tile(bones.position.ok_or("summit bones")?);
    let bones_ordinal = u8::try_from(bones.ordinal.ok_or("summit bones ordinal")?)?;
    let start = TilePos {
        x: summit.x.checked_sub(1).ok_or("west approach")?,
        ..summit
    };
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
    let generation = controller.active().ok_or("active content")?;
    let native = generation.native_gameplay().ok_or("native gameplay")?;
    let world = super::source_world_crop::compiled_region(start, bones_at, start, native)?;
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
    let deps = Dependencies::with_content(
        pin,
        activation.qualified_room().clone(),
        native.spell_book().clone(),
    )?;
    let log = load_embedded_quest_log(&lowered)?.content;
    let journal_index = log
        .active()
        .quests()
        .iter()
        .position(|quest| quest.key == QUEST);
    assert!(journal_index.is_none_or(|index| !log.active().quests()[index].shown_in_quest_log));
    let mut owner = deps.owner(h, &authority);
    owner.active_generation = Some(generation);
    owner.movement_cells = (&cells).into();
    owner.quest_catalogue = Some(Arc::new(lowered.catalogue().clone()));
    owner.quest_log_content = Some(QuestLogLines::new(log).ok_or("quest log bounds")?);
    // The summit follows the season recorded by the World's current save.
    Box::pin(super::seasonal_callbacks_fixtures::seed(
        &mut owner,
        h,
        "tinder_box",
        true,
    ))
    .await?;

    let mut admitted = deps.admitted;
    admitted.continuity.selected_capabilities =
        SelectedCapabilities::select(owner.offered_capabilities(), &[4, 6, 13, 15, 16])
            .ok_or("journey capabilities")?;
    enter(&owner, &mut admitted, &request, false).await?;
    assert_at(&owner, &admitted, start).await?;
    let starter_inventory = inventory(h).await?;
    assert!(starter_inventory.iter().all(|(key, _)| key != REWARD));
    let mut rewarded_inventory = starter_inventory.clone();
    rewarded_inventory.push((REWARD.to_owned(), 1));
    rewarded_inventory.sort();
    let journal = |stage| Checkpoint {
        journal_index,
        stage,
    };
    journal(None).assert(&owner, &mut admitted, h).await?;

    super::annihilator_route_fixtures::step(&mut owner, &mut admitted, East).await?;
    assert_at(&owner, &admitted, summit).await?;
    journal(None).assert(&owner, &mut admitted, h).await?;
    claim(
        &mut owner,
        &mut admitted,
        (bones_at, bones_ordinal),
        UseDisposition::Rejected,
    )
    .await?;
    assert_eq!(inventory(h).await?, starter_inventory);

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
    owner.premium_coordinator = Some(&premium);
    owner.admit_premium(id(40), admitted.game_session_id);
    assert!(
        owner
            .session_premium_gate(admitted.game_session_id)
            .await
            .premium_current()
    );
    super::annihilator_route_fixtures::step(&mut owner, &mut admitted, West).await?;
    super::annihilator_route_fixtures::step(&mut owner, &mut admitted, East).await?;
    assert_at(&owner, &admitted, summit).await?;
    journal(Some(1)).assert(&owner, &mut admitted, h).await?;
    assert_eq!(inventory(h).await?, starter_inventory);

    claim(
        &mut owner,
        &mut admitted,
        (bones_at, bones_ordinal),
        UseDisposition::Committed,
    )
    .await?;
    journal(Some(3)).assert(&owner, &mut admitted, h).await?;
    assert_eq!(inventory(h).await?, rewarded_inventory);

    let store = FreshAdmissionStore::from_root(h.root.clone());
    let first = store
        .current_session(admitted.game_session_id)
        .await
        .map_err(debug)?;
    assert_eq!(
        owner.logout_session(admitted).await,
        LogoutReply::Result(LogoutResult::Accepted)
    );
    let (session, request) = relogin_request(h).await?;
    let current = store.current_session(session).await.map_err(debug)?;
    assert_ne!(session, admitted.game_session_id);
    assert_eq!(
        current.current_character_lease().generation(),
        first.current_character_lease().generation() + 1
    );
    let actor = {
        let mut runtime = owner.runtime.lock().await;
        let reservation = runtime.reserve_fresh_session(session).map_err(debug)?;
        runtime.commit_fresh_session(reservation).map_err(debug)?
    };
    let mut successor = AdmittedSession {
        game_session_id: session,
        runtime_actor: Some(actor),
        controller: Some(ControllerBinding {
            transport: current.current_transport().ok_or("successor transport")?,
            account_id: id(40),
        }),
        continuity: SessionContinuity {
            connection_generation: current.current_connection_generation().get(),
            selected_capabilities: admitted.continuity.selected_capabilities,
            ..SessionContinuity::FRESH
        },
        ..admitted
    };
    enter(&owner, &mut successor, &request, true).await?;
    assert_at(&owner, &successor, summit).await?;
    journal(Some(3)).assert(&owner, &mut successor, h).await?;
    assert_eq!(inventory(h).await?, rewarded_inventory);
    assert!(
        owner
            .session_premium_gate(successor.game_session_id)
            .await
            .premium_current()
    );
    claim(
        &mut owner,
        &mut successor,
        (bones_at, bones_ordinal),
        UseDisposition::Rejected,
    )
    .await?;
    journal(Some(3)).assert(&owner, &mut successor, h).await?;
    assert_eq!(inventory(h).await?, rewarded_inventory);
    // A player still at the summit after the season closes gets the
    // calendar refusal even after the cooldown has elapsed.
    owner
        .states
        .chat
        .admit(session, "Climber", owner.owner_now());
    h.root.advance_test_quest_clock(31 * 86_400)?;
    for _ in 0..2 {
        claim(
            &mut owner,
            &mut successor,
            (bones_at, bones_ordinal),
            UseDisposition::Rejected,
        )
        .await?;
        let messages = owner.states.chat.drain(session);
        assert!(messages.iter().any(|line| matches!(line,
            oteryn_protocol_oteryn::chat::ChatLine::Private { speaker_name, text }
            if speaker_name == "Game" && text == "This can only be used between 1st of April and 1st of May."
        )), "{messages:?}");
        assert_eq!(inventory(h).await?, rewarded_inventory);
    }
    journal(Some(3)).assert(&owner, &mut successor, h).await?;
    Ok(())
}

async fn enter(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    request: &FreshAdmissionCommitRequestV1,
    returning: bool,
) -> TestResult {
    let actor = admitted.runtime_actor.ok_or("admitted actor")?;
    let session = admitted.game_session_id;
    let transport = admitted.controller.ok_or("admitted controller")?.transport;
    let (outcome, item_fence, decided) =
        Box::pin(owner.initialize_first_entry(request, session, transport, actor)).await;
    assert_eq!(outcome, FirstEntryOutcome::Positioned);
    let decided = decided.ok_or("admission position")?;
    if returning {
        assert!(matches!(decided, AdmissionPosition::Stored(_)));
    } else {
        assert!(matches!(decided, AdmissionPosition::FirstLogin));
    }
    admitted.first_entry = outcome;
    admitted.item_fence = Some(item_fence.ok_or("admission item fence")?);
    let fence = owner
        .current_quest_fence(session)
        .await
        .map_err(|()| "admission fence")?
        .ok_or("current character")?;
    assert!(owner.track_restored(session, actor, &decided, fence));
    owner.admit_premium(id(40), session);
    owner.admit_progression_session(admitted).await;
    owner.admit_quest_session(admitted).await;
    Ok(())
}

async fn assert_at(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &AdmittedSession,
    cell: TilePos,
) -> TestResult {
    assert_eq!(
        position(owner, admitted.runtime_actor.ok_or("summit actor")?).await?,
        MovementLocalPosition {
            x: i32::from(cell.x),
            y: i32::from(cell.y),
            floor: -i16::from(cell.floor)
        }
    );
    Ok(())
}

async fn claim(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    (at, ordinal): (TilePos, u8),
    expected: UseDisposition,
) -> TestResult {
    let target = object_target(owner, at, ordinal)?;
    let command = admitted.continuity.next_command_id;
    assert_eq!(
        use_target(owner, admitted, command, &target).await?,
        expected
    );
    Ok(())
}

async fn inventory(h: &Harness) -> TestResult<Vec<(String, i64)>> {
    Ok(sqlx::query_as(
        "SELECT i.definition_production_key, i.quantity::bigint
         FROM game_item_container_entries e JOIN game_item_instances i USING (item_instance_id)
         WHERE e.character_id=encode($1,'hex')::uuid AND i.lifecycle=1
         ORDER BY i.definition_production_key, i.quantity",
    )
    .bind(id(41).as_slice())
    .fetch_all(&h.pool)
    .await?)
}

struct Checkpoint {
    journal_index: Option<usize>,
    stage: Option<i64>,
}

impl Checkpoint {
    async fn assert(
        self,
        owner: &ComposedFreshAdmission<'_, '_, '_>,
        admitted: &mut AdmittedSession,
        h: &Harness,
    ) -> TestResult {
        let character = owner
            .current_quest_fence(admitted.game_session_id)
            .await
            .map_err(|()| "quest fence")?
            .ok_or("current quest session")?
            .character_id;
        let state = h
            .root
            .read_character_quest_state(owner.character, character)
            .await
            .map_err(debug)?;
        assert_eq!(state.tracks().get(TRACK).copied(), self.stage);
        let completed = self.stage == Some(3);
        assert_eq!(
            state.states().get(QUEST).is_some_and(|row| row.completed),
            completed
        );
        let mut query_window = admitted.continuity.quest_log.queries;
        if !query_window.admit(tokio::time::Instant::now()) {
            tokio::time::pause();
            tokio::time::advance(QUEST_LOG_QUERY_WINDOW).await;
            tokio::time::resume();
        }
        // The source quest has no visible line even when completed.
        let command = admitted.continuity.next_command_id;
        let payload = encode_quest_log_query(&QuestLogQuery::ListOnly).map_err(debug)?;
        let reply = super::quest_world_callbacks_fixtures::wire(
            owner,
            admitted,
            command,
            COMMAND_TYPE_QUEST_LOG_QUERY,
            payload,
        )
        .await?;
        let Some(QuestLogView::List(entries)) = decode_quest_log(&reply).map_err(debug)?.view
        else {
            return Err("expected production quest log list".into());
        };
        assert!(self.journal_index.is_none_or(|index| {
            entries
                .iter()
                .all(|entry| entry.quest_index as usize != index)
        }));
        use sha2::{Digest, Sha256};
        let cycle_track = "oteryn:quest-progress/chosen/tinder-box/claimed-at";
        let claimed_at = state.tracks().get(cycle_track).copied();
        assert_eq!(claimed_at, completed.then_some(1_775_001_600));
        let cycle = serde_json::to_vec(&(CLAIM, cycle_track, 1_775_001_600_i64))?;
        let digest = Sha256::new()
            .chain_update(b"oteryn:quest-cycle:v1\0")
            .chain_update(character.as_bytes())
            .chain_update(cycle)
            .finalize();
        let consumed: Vec<bool> = sqlx::query_scalar(
            "SELECT EXISTS (SELECT 1 FROM game_reward_claim_mint_receipts r
                            WHERE r.transaction_id = c.claimed_transaction_id
                              AND r.character_id = c.character_id
                              AND r.claim_production_key = c.claim_production_key)
             FROM game_reward_claims c
             WHERE c.character_id=encode($1,'hex')::uuid AND c.claim_production_key=$2",
        )
        .bind(character.as_bytes().as_slice())
        .bind(format!(
            "oteryn:quest-cycle/{}",
            digest
                .iter()
                .map(|byte| format!("{byte:02x}"))
                .collect::<String>()
        ))
        .fetch_all(&h.pool)
        .await?;
        assert_eq!(
            consumed.as_slice(),
            if completed { &[true][..] } else { &[] }
        );
        Ok(())
    }
}
