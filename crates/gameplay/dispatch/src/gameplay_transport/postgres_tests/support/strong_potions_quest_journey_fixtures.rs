use super::fixture::{Harness, debug, id};
use super::{AdmittedSession, ComposedFreshAdmission, Dependencies, TestResult};
use crate::durability::{
    fresh_admission::FreshAdmissionStore, item_mint::TypedDefinitionRef,
    starter_grant::StarterTemplate,
};
use crate::foundation::{ChannelContentPin, MovementLocalPosition};
use crate::gameplay_transport::{
    capabilities::SelectedCapabilities,
    connection::{
        ControllerBinding, FirstEntryOutcome, FreshAdmissionAuthority, LogoutReply,
        SessionContinuity,
    },
    item_ref_admission::NativeItemWeights,
    last_position::AdmissionPosition,
    quest_log::QuestLogLines,
    spell_premium_coordinator::{SpellPremiumCoordinator, purchase_fixture},
};
use crate::map::{
    overlay::TilePos,
    view::{MapFacts, placement_key},
};
use oteryn_gameplay_quests::quest::{
    loader::load_embedded_quest_state, log::loader::load_embedded_quest_log,
};
use oteryn_protocol_oteryn::{
    logout::LogoutResult,
    quest_log::{
        COMMAND_TYPE_QUEST_LOG_QUERY, QuestLogQuery, QuestLogView, decode_quest_log,
        encode_quest_log_query,
    },
    world_object::{UseDisposition, WorldObjectTarget},
    world_spatial::StepDirection::{self, East, South, West},
};
use std::sync::Arc;

const QUEST: &str = "oteryn:quest.strong_potions_quest";
const TRACK: &str = "oteryn:quest-progress/authored/strong-potions/stage";
const CLAIM_MARKER: &str = "oteryn:quest-progress/quest/u8_1/strong_potions/reward/claimed";
pub(super) const CLAIM: &str = "oteryn:reward-claim.quest.u8_1.strong_potions.reward";
const START: TilePos = tile(33155, 31599, -14);
const LANDING: TilePos = tile(33154, 31600, -15);
const CHEST: TilePos = tile(33163, 31603, -15);

const fn tile(x: u16, y: u16, floor: i8) -> TilePos {
    TilePos { x, y, floor }
}

pub(super) async fn journey(admin: String) -> TestResult {
    let h =
        Harness::create_with_admission_seed(admin, "strong_potions_journey", false, false).await?;
    let result = play(&h).await;
    h.cleanup().await?;
    result
}

pub(super) fn source_world(
    native: &crate::content::native_gameplay::NativeGameplayState,
) -> TestResult<crate::map::boot::BundleWorld> {
    super::source_world_crop::compiled_region(
        tile(33153, 31598, -15),
        tile(33165, 31604, -14),
        START,
        native,
    )
}

pub(super) async fn discover(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    h: &Harness,
) -> TestResult {
    walk(owner, admitted, &[West]).await?;
    walk_to_discovery_approach(owner, admitted).await?;
    walk(owner, admitted, &[West]).await?;
    assert_eq!(
        super::m39_bone_journey_fixtures::stage(h, TRACK).await?,
        Some(2)
    );
    Ok(())
}

async fn walk_to_discovery_approach(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
) -> TestResult {
    walk(owner, admitted, &[East; 8]).await?;
    walk(owner, admitted, &[South, East, South]).await
}

async fn play(h: &Harness) -> TestResult {
    let world_id = super::fence(1)?.runtime_scope.world_id();
    let (controller, activation) =
        super::death_ml_loss_composed_fixtures::production_generation_with_pin(
            world_id,
            "content-1",
        )?;
    let generation = controller.active().ok_or("production content generation")?;
    let native = generation.native_gameplay().ok_or("native gameplay")?;
    let world = source_world(native)?;
    let cells = world
        .movement_cells(activation.qualified_room().movement_cells())
        .map_err(debug)?;
    let frame = activation.frame_binding().digest();
    let pin = ChannelContentPin::from_activation(
        world_id,
        1,
        generation.identity().server_artifact_digest(),
        generation.identity().client_artifact_digest(),
        frame,
        world.map_revision_digest(),
        (
            i32::from(START.x),
            i32::from(START.y),
            -i16::from(START.floor),
        ),
    );
    let deps = Dependencies::with_content_and_capacity(
        pin,
        activation.qualified_room().clone(),
        crate::spell::cast::v1_spell_book().map_err(debug)?,
        2,
    )?;
    super::tutorial_vitals_fixture::publish_native_activation(h, &activation).await?;
    let fresh = super::prepare_current_session(h).await?;
    let seal = h.recovery.seal_current().map_err(debug)?;
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let source = load_embedded_quest_state("content-1").map_err(debug)?;
    let journal = load_embedded_quest_log(&source)?.content;
    let log_index = journal
        .active()
        .quests()
        .iter()
        .position(|row| row.key == QUEST);
    assert!(log_index.is_none_or(|index| !journal.active().quests()[index].shown_in_quest_log));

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
    use crate::gameplay_transport::spell_premium_coordinator::{
        RegisteredPremiumClock, clock_registration,
    };
    use std::sync::atomic::{AtomicUsize, Ordering};

    struct LapsingClock {
        current: Arc<dyn RegisteredPremiumClock>,
        reads: AtomicUsize,
    }
    impl clock_registration::Registered for LapsingClock {}
    impl RegisteredPremiumClock for LapsingClock {
        fn read_current_window(&self) -> Option<crate::premium::TrustedNow> {
            if self.reads.fetch_add(1, Ordering::Relaxed) == 0 {
                self.current.read_current_window()
            } else {
                None
            }
        }
    }

    let (consumer, clock, activation, _) = purchase_fixture::current(id(40));
    let clock = Arc::new(LapsingClock {
        current: clock,
        reads: AtomicUsize::new(0),
    });
    let lapsing = SpellPremiumCoordinator::new(
        consumer,
        Some(clock.clone()),
        Some(activation),
        Some(h.root.clone()),
    );
    let mut owner = deps.owner(h, &authority);
    owner.active_generation = Some(generation);
    owner.movement_cells = (&cells).into();
    owner.quest_catalogue = Some(Arc::new(source.catalogue().clone()));
    owner.quest_log_content = Some(QuestLogLines::new(journal).ok_or("quest log bounds")?);
    owner.premium_coordinator = Some(&premium);
    let mut admitted = deps.admitted;
    admitted.first_entry = FirstEntryOutcome::Positioned;
    admitted.continuity.selected_capabilities =
        SelectedCapabilities::select(owner.offered_capabilities(), &[4, 6, 13, 15, 16])
            .ok_or("journey capabilities")?;
    let session = admitted.game_session_id;
    let current = FreshAdmissionStore::from_root(h.root.clone())
        .current_session(session)
        .await?;
    let fence = owner
        .current_quest_fence(session)
        .await
        .map_err(debug)?
        .ok_or("fresh character fence")?;
    admitted.item_fence = Some(fence.item_fence());
    {
        let mut runtime = owner.runtime.lock().await;
        runtime
            .initialize_first_entry_position(deps.actor)
            .map_err(debug)?;
        runtime
            .bind_attacker_lease(deps.actor, session, current.current_character_lease())
            .map_err(debug)?;
    }
    h.root
        .initialize_admission_equipment(
            &authority,
            &h.node,
            &fence.item_fence(),
            generation.identity().server_artifact_digest(),
            fresh.operation(),
        )
        .await
        .map_err(debug)?;
    h.root
        .grant_starter_items(
            &authority,
            &h.node,
            &fence.item_fence(),
            &NativeItemWeights(native),
            &StarterTemplate {
                definition: TypedDefinitionRef {
                    family: "Item".into(),
                    production_key: "oteryn:item.tibia.i2854".into(),
                    revision_ref: "definition-r1".into(),
                },
                ..StarterTemplate::main()
            },
        )
        .await
        .map_err(debug)?;
    assert!(owner.track_restored(session, deps.actor, &AdmissionPosition::FirstLogin, fence));
    owner.admit_premium(id(40), session);
    owner.admit_progression_session(&mut admitted).await;
    owner.admit_quest_session(&admitted).await;
    deps.initialize(&owner).await;

    checkpoint(&owner, &mut admitted, h, log_index, 0).await?;
    owner.premium_coordinator = None;
    walk(&mut owner, &mut admitted, &[West]).await?;
    assert_eq!(position(&owner, admitted).await?, local(START));
    checkpoint(&owner, &mut admitted, h, log_index, 0).await?;

    owner.premium_coordinator = Some(&premium);
    assert!(owner.session_premium_gate(session).await.premium_current());
    walk(&mut owner, &mut admitted, &[West]).await?;
    assert_eq!(position(&owner, admitted).await?, local(LANDING));
    checkpoint(&owner, &mut admitted, h, log_index, 1).await?;
    walk_to_discovery_approach(&mut owner, &mut admitted).await?;
    assert_eq!(
        position(&owner, admitted).await?,
        local(tile(33163, 31602, -15))
    );
    checkpoint(&owner, &mut admitted, h, log_index, 1).await?;

    let map = owner.bundle_map().ok_or("bundle map")?;
    let key = placement_key(CHEST, 1).ok_or("source chest placement")?;
    let mut placement = map.overlay.base().digest().to_vec();
    placement.extend(key.to_be_bytes());
    let chest = WorldObjectTarget {
        placement,
        expected_revision: map.facts.object_revision(key),
    };
    assert_eq!(
        super::annihilator_route_fixtures::use_target(&mut owner, &mut admitted, &chest).await?,
        UseDisposition::Rejected
    );
    checkpoint(&owner, &mut admitted, h, log_index, 1).await?;

    walk(&mut owner, &mut admitted, &[West]).await?;
    assert_eq!(
        position(&owner, admitted).await?,
        local(tile(33162, 31602, -15))
    );
    checkpoint(&owner, &mut admitted, h, log_index, 2).await?;
    owner.premium_coordinator = None;
    assert_eq!(
        super::annihilator_route_fixtures::use_target(&mut owner, &mut admitted, &chest).await?,
        UseDisposition::Rejected
    );
    checkpoint(&owner, &mut admitted, h, log_index, 2).await?;
    owner.premium_coordinator = Some(&lapsing);
    owner.clock_origin = owner
        .clock_origin
        .checked_sub(std::time::Duration::from_secs(2))
        .ok_or("clock")?;
    assert_premium_lapse_leaves_no_reservation(&owner, &admitted, h, &chest).await?;
    assert!(clock.reads.load(Ordering::Relaxed) >= 2);
    owner.premium_coordinator = Some(&premium);
    assert_eq!(
        super::annihilator_route_fixtures::use_target(&mut owner, &mut admitted, &chest).await?,
        UseDisposition::Committed
    );
    checkpoint(&owner, &mut admitted, h, log_index, 3).await?;

    let mut successor = reconnect(&owner, admitted, h).await?;
    let actor = successor.runtime_actor.ok_or("successor actor")?;
    deps.initialize_player(&owner, actor, successor.game_session_id)
        .await;
    assert_eq!(
        position(&owner, successor).await?,
        local(tile(33162, 31602, -15))
    );
    checkpoint(&owner, &mut successor, h, log_index, 3).await?;
    assert_eq!(
        super::annihilator_route_fixtures::use_target(&mut owner, &mut successor, &chest).await?,
        UseDisposition::NothingToUse
    );
    checkpoint(&owner, &mut successor, h, log_index, 3).await
}

async fn assert_premium_lapse_leaves_no_reservation(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &AdmittedSession,
    h: &Harness,
    chest: &WorldObjectTarget,
) -> TestResult {
    use crate::gameplay_transport::connection::UseCommand;
    let map = owner.bundle_map().ok_or("bundle map")?;
    let outcome = owner
        .use_bundle_chest(
            admitted.runtime_actor.ok_or("actor")?,
            UseCommand {
                game_session_id: admitted.game_session_id,
                command_id: 9_001,
                item_fence: admitted.item_fence,
            },
            map,
            chest,
        )
        .await
        .ok_or("Strong Potions bundle owner")?;
    assert_eq!(outcome.disposition, UseDisposition::Rejected);
    let reservations: i64 =
        sqlx::query_scalar("SELECT count(*) FROM game_reward_claim_mint_reservations")
            .fetch_one(&h.pool)
            .await?;
    assert_eq!(
        reservations, 0,
        "Premium lapse must leave the claim available"
    );
    Ok(())
}

fn local(tile: TilePos) -> MovementLocalPosition {
    MovementLocalPosition {
        x: i32::from(tile.x),
        y: i32::from(tile.y),
        floor: -i16::from(tile.floor),
    }
}

async fn position(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
) -> TestResult<MovementLocalPosition> {
    Ok(owner
        .runtime
        .lock()
        .await
        .read_actor_position(admitted.runtime_actor.ok_or("actor")?)
        .map_err(debug)?
        .position())
}

async fn walk(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    steps: &[StepDirection],
) -> TestResult {
    for &step in steps {
        super::annihilator_route_fixtures::step(owner, admitted, step).await?;
    }
    Ok(())
}

async fn checkpoint(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    h: &Harness,
    log_index: Option<usize>,
    stage: i64,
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
        state.tracks().get(TRACK).copied(),
        (stage > 0).then_some(stage.min(2)),
        "Hero Cave stage {stage}"
    );
    assert_eq!(
        state.states().get(QUEST).is_some_and(|row| row.completed),
        stage == 3
    );
    super::reward_journey_fixtures::wait_for_journal_query(admitted).await?;
    let command = admitted.continuity.next_command_id;
    let reply = super::quest_world_callbacks_fixtures::wire(
        owner,
        admitted,
        command,
        COMMAND_TYPE_QUEST_LOG_QUERY,
        encode_quest_log_query(&QuestLogQuery::ListOnly).map_err(debug)?,
    )
    .await?;
    let Some(QuestLogView::List(entries)) = decode_quest_log(&reply).map_err(debug)?.view else {
        return Err("quest log list reply absent".into());
    };
    assert!(log_index.is_none_or(|index| {
        entries
            .iter()
            .all(|entry| entry.quest_index as usize != index)
    }));

    let expected = stage == 3;
    assert_eq!(
        state.tracks().get(CLAIM_MARKER).copied(),
        expected.then_some(1)
    );

    let character = fence.character_id.as_bytes();
    let claims: Vec<String> = sqlx::query_scalar(
        "SELECT claim_production_key FROM game_reward_claims WHERE character_id=encode($1,'hex')::uuid",
    ).bind(character.as_slice()).fetch_all(&h.pool).await?;
    assert_eq!(
        claims,
        if expected {
            vec![CLAIM.to_owned()]
        } else {
            Vec::new()
        }
    );
    let roots: Vec<(String, i64)> = sqlx::query_as(
        "SELECT definition_production_key, quantity::bigint FROM game_item_container_entries
         JOIN game_item_instances USING (item_instance_id) WHERE character_id=encode($1,'hex')::uuid",
    ).bind(character.as_slice()).fetch_all(&h.pool).await?;
    assert_eq!(
        roots,
        if expected {
            vec![("oteryn:item.tibia.i2857".into(), 1)]
        } else {
            Vec::new()
        }
    );
    let contents: Vec<(String, i64)> = sqlx::query_as(
        "SELECT child.definition_production_key, child.quantity::bigint
         FROM game_item_container_entries e
         JOIN game_item_nested_entries n ON n.parent_item_instance_id=e.item_instance_id
         JOIN game_item_instances child ON child.item_instance_id=n.item_instance_id
         WHERE e.character_id=encode($1,'hex')::uuid",
    )
    .bind(character.as_slice())
    .fetch_all(&h.pool)
    .await?;
    assert_eq!(
        contents,
        if expected {
            vec![("oteryn:item.tibia.i237".into(), 5)]
        } else {
            Vec::new()
        }
    );
    let obligations: Vec<String> = sqlx::query_scalar(
        "SELECT state FROM game_character_quest_obligations WHERE character_id=encode($1,'hex')::uuid",
    ).bind(character.as_slice()).fetch_all(&h.pool).await?;
    assert_eq!(
        obligations,
        if expected {
            vec!["CONSUMED".to_owned()]
        } else {
            Vec::new()
        }
    );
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
        .map_err(debug)?
        .ok_or("predecessor fence")?;
    assert_eq!(
        owner.logout_session(old).await,
        LogoutReply::Result(LogoutResult::Accepted)
    );
    let session = super::full_world_support::relogin(h).await?;
    assert_ne!(session, old.game_session_id);
    let current = FreshAdmissionStore::from_root(h.root.clone())
        .current_session(session)
        .await?;
    let fence = owner
        .current_quest_fence(session)
        .await
        .map_err(debug)?
        .ok_or("successor fence")?;
    assert_eq!(fence.character_id, prior.character_id);
    assert_eq!(
        fence.character_lease_generation,
        prior.character_lease_generation + 1
    );
    let decided = owner.read_admission_position(fence).await.map_err(debug)?;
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
