//! #3760 6g: an authored Collect is decided by the transaction of its committed custody change
//! and paid as a durable owed row under the payout fence.
use super::fixture::{Harness, debug, id, run};
use super::quest_collect_owed_fixtures::{
    self as owed, KEY, TRACK, collection_identity, gameplay_fence, mint_key, move_item, outcome,
    outcome_count, receipts, seed_owed, track,
};
use super::{
    AdmittedSession, ComposedFreshAdmission, Dependencies, TestResult, prepare_current_session,
};
use crate::content::native_gameplay::test_support::activated_with_loot_tables;
use crate::durability::character_progression::CharacterProgressionError;
use crate::durability::fresh_admission::FreshAdmissionStore;
use crate::durability::item_transfer::CurrentCharacterItemFence;
use crate::durability::quest_state::QuestTransitionOutcome;
use crate::foundation::{
    ChannelContentPin, CommandId, CommandRef, ExactActorRef, GameSessionId, WorldId,
};
use crate::gameplay_transport::connection::{FirstEntryOutcome, UseCommand};
use crate::gameplay_transport::item_fence_of;
use crate::gameplay_transport::item_move::{LoopMoveResult, LoopTarget};
use crate::gameplay_transport::spell_premium_coordinator::{
    SpellPremiumCoordinator, purchase_fixture,
};
use oteryn_gameplay_quests::quest::QuestRefusal;
use oteryn_gameplay_quests::quest::authored_bindings::Trigger;
use oteryn_gameplay_quests::quest::loader::load_embedded_quest_state;
use oteryn_gameplay_quests::quest::world_callbacks::{self, Offering, Position};
use oteryn_protocol_oteryn::item_view::WorldTilePosition;
use std::sync::Arc;
use std::time::{Duration, Instant};

const SWAMP_FEVER: &str = "oteryn:quest.swamp_fever_world_change";
const OTTOKAR: &str = "oteryn:npc.ottokar";
const RETIRED_KEY: &str = "oteryn:quest-collection/m01c/retired-key";

#[derive(Clone, Copy)]
enum Case {
    Pickup,
    NoProgression,
    DropReceiptIgnored,
    RecoveredDrop,
    RecoveredModernPickup,
    RecoveredInbox,
    ContendedModernInbox,
    ContendedExactMailReplay,
    ReplayedInbox,
    ContainerPickup,
    AdditionalMintOutput,

    Successor,
    UnknownKey,
    LiveTail,
    Gates,
    OccurrenceControl,
    OccurrenceStale,
    Deadline,
    DefinitionChanged,
}

impl Case {
    const fn tag(self) -> &'static str {
        match self {
            Self::Pickup => "qco_pickup",
            Self::NoProgression => "qco_no_progression",
            Self::DropReceiptIgnored => "qco_drop_ignored",
            Self::RecoveredDrop => "qco_recovered_drop",
            Self::RecoveredModernPickup => "qco_recovered_modern",
            Self::RecoveredInbox => "qco_recovered_inbox",
            Self::ContendedModernInbox => "qco_contended_inbox",
            Self::ContendedExactMailReplay => "qco_exact_mail_replay",
            Self::ReplayedInbox => "qco_replayed_inbox",
            Self::ContainerPickup => "qco_container",
            Self::AdditionalMintOutput => "qco_extra_mint",
            Self::Successor => "qco_successor",
            Self::UnknownKey => "qco_unknown_key",
            Self::LiveTail => "qco_live_tail",
            Self::Gates => "qco_gates",
            Self::OccurrenceControl => "qco_occurrence_control",
            Self::OccurrenceStale => "qco_occurrence_stale",
            Self::Deadline => "qco_deadline",
            Self::DefinitionChanged => "qco_definition_changed",
        }
    }

    /// Swamp Fever's save-scoped Collect, opened by Ottokar; every other case uses M01c.
    const fn swamp(self) -> bool {
        matches!(self, Self::OccurrenceControl | Self::OccurrenceStale)
    }
}

/// The positioned actor and the fixture cells around it.
struct World {
    actor: ExactActorRef,
    start: Position,
    ottokar: Position,
}

#[test]
fn owed_collect_decided_after_pickup_custody_postgres() -> TestResult {
    scenario(Case::Pickup)
}

#[test]
fn character_without_progression_or_applicable_collect_takes_no_failing_probe_postgres(
) -> TestResult {
    scenario(Case::NoProgression)
}

#[test]
fn drop_receipt_does_not_count_an_already_carried_collect_postgres() -> TestResult {
    scenario(Case::DropReceiptIgnored)
}

#[test]
fn recovery_excludes_pre_3598_drop_receipts_postgres() -> TestResult {
    scenario(Case::RecoveredDrop)
}

#[test]
fn recovery_excludes_post_3598_pickup_receipts_postgres() -> TestResult {
    scenario(Case::RecoveredModernPickup)
}

#[test]
fn recovery_collects_pre_3598_inbox_withdrawal_postgres() -> TestResult {
    scenario(Case::RecoveredInbox)
}

#[test]
fn resume_replays_post_3598_inbox_withdrawal_under_root_lock_postgres() -> TestResult {
    scenario(Case::ContendedModernInbox)
}

#[test]
fn exact_mail_replays_post_3598_withdrawal_under_root_lock_postgres() -> TestResult {
    scenario(Case::ContendedExactMailReplay)
}

#[test]
fn replay_without_inbox_handle_collects_pre_3598_withdrawal_postgres() -> TestResult {
    scenario(Case::ReplayedInbox)
}

#[test]
fn container_pickup_collect_counts_carried_descendants_postgres() -> TestResult {
    scenario(Case::ContainerPickup)
}

#[test]
fn reward_mint_collect_counts_additional_backpack_outputs_postgres() -> TestResult {
    scenario(Case::AdditionalMintOutput)
}

#[test]
fn owed_collect_pays_under_successor_fence_postgres() -> TestResult {
    scenario(Case::Successor)
}

#[test]
fn owed_collect_unknown_key_lapse_is_fenced_postgres() -> TestResult {
    scenario(Case::UnknownKey)
}

#[test]
fn stale_foreground_collect_never_settles_under_successor_fence_postgres() -> TestResult {
    scenario(Case::UnknownKey)
}

#[test]
fn live_tail_never_pays_from_inventory_postgres() -> TestResult {
    scenario(Case::LiveTail)
}

#[test]
fn owed_collect_gate_classes_postgres() -> TestResult {
    scenario(Case::Gates)
}

#[test]
fn owed_collect_bound_to_origin_occurrence_postgres() -> TestResult {
    // Separate databases: a wrongly paid stale row cannot close the control's stage.
    scenario(Case::OccurrenceControl)?;
    scenario(Case::OccurrenceStale)
}

#[test]
fn owed_collect_deadline_survives_refresh_postgres() -> TestResult {
    scenario(Case::Deadline)
}

#[test]
fn unrelated_owed_contention_never_fails_a_committed_command_postgres() -> TestResult {
    scenario(Case::Deadline)
}

#[test]
fn owed_collect_definition_change_lapses_postgres() -> TestResult {
    scenario(Case::DefinitionChanged)
}

fn scenario(case: Case) -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run(case.tag(), move || {
        run(async move |admin| execute(admin, case).await)
    })
}

async fn execute(admin: String, case: Case) -> TestResult {
    let h = Harness::create_with_admission_seed(admin, case.tag(), true, false).await?;
    let recovery = if matches!(case, Case::ContendedModernInbox) {
        let source = super::house_transfer_fixtures::RecoverySource::start(&h).await?;
        super::house_transfer_fixtures::prepare_owned_session(&h).await?;
        Some(source)
    } else {
        prepare_current_session(&h).await?;
        None
    };
    let seal = h.recovery.seal_current().map_err(debug)?;
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let placement =
        super::npc_placement_fixtures::published(OTTOKAR)?.ok_or("Ottokar placement")?;
    let cell = &placement["cell"];
    let ottokar = Position {
        x: u16::try_from(cell["x"].as_u64().ok_or("placement x")?)?,
        y: u16::try_from(cell["y"].as_u64().ok_or("placement y")?)?,
        floor: -i8::try_from(cell["floor"].as_u64().ok_or("placement floor")?)?,
    };
    let start = Position {
        x: ottokar.x.checked_sub(1).ok_or("Ottokar approach x")?,
        ..ottokar
    };
    let world = WorldId::decode(&id(42)).map_err(debug)?;
    let (controller, pin) = activated_with_loot_tables(world, None);
    let room = crate::content::qualify_native_entry_room(world).map_err(debug)?;
    let geometry = world_callbacks::load()?
        .into_iter()
        .find(|callback| callback.key.ends_with("behemoth"))
        .ok_or("bundle geometry seed")?;
    let bundle = super::quest_world_callbacks_fixtures::world(&geometry, start)?;
    let cells = bundle
        .movement_cells(room.movement_cells())
        .map_err(debug)?;
    let channel_pin = ChannelContentPin::from_activation(
        world,
        pin.activation_sequence(),
        pin.identity().server_artifact_digest(),
        pin.identity().client_artifact_digest(),
        pin.frame_binding().digest(),
        bundle.map_revision_digest(),
        (
            i32::from(start.x),
            i32::from(start.y),
            -i16::from(start.floor),
        ),
    );
    let deps = Dependencies::with_content(
        channel_pin,
        room,
        crate::spell::cast::v1_spell_book().map_err(debug)?,
    )?;
    // The coordinator outlives the owner; the gate case starts as a free account.
    let premium = if matches!(case, Case::Gates) {
        let (consumer, clock, activation, _) = purchase_fixture::current(id(40));
        h.root
            .latch_premium_activation(
                &activation.activation_id,
                activation.switch_over_us,
                activation.switch_over_us + 60_000_000,
            )
            .await?;
        Some(SpellPremiumCoordinator::new(
            consumer,
            Some(clock),
            Some(activation),
            Some(h.root.clone()),
        ))
    } else {
        None
    };
    let mut owner = deps.owner(&h, &authority);
    if let Some(recovery) = &recovery {
        owner.evidence = &recovery.evidence;
    }
    owner.active_generation = controller.active();
    owner.movement_cells = (&cells).into();
    sqlx::query("INSERT INTO game_control_scope_grants VALUES(session_user,encode($1,'hex')::uuid,encode($2,'hex')::uuid,4)")
        .bind(owner.world_id.as_bytes().as_slice())
        .bind(owner.channel_id.as_bytes().as_slice())
        .execute(&h.pool)
        .await?;
    sqlx::query("SELECT game_content_record_activation(encode($1,'hex')::uuid,encode($2,'hex')::uuid,$3::numeric,NULL,$4,$5,$6)")
        .bind(owner.world_id.as_bytes().as_slice())
        .bind(owner.channel_id.as_bytes().as_slice())
        .bind(i64::try_from(pin.activation_sequence())?)
        .bind(pin.identity().server_artifact_digest().as_slice())
        .bind(pin.identity().client_artifact_digest().as_slice())
        .bind(pin.frame_binding().digest().as_slice())
        .execute(&h.pool)
        .await?;
    let mut admitted = deps.admitted;
    let current = FreshAdmissionStore::from_root(h.root.clone())
        .current_session(admitted.game_session_id)
        .await?;
    {
        let mut runtime = owner.runtime.lock().await;
        runtime
            .bind_attacker_lease(
                deps.actor,
                admitted.game_session_id,
                current.current_character_lease(),
            )
            .map_err(debug)?;
        runtime
            .initialize_first_entry_position(deps.actor)
            .map_err(debug)?;
    }
    admitted.first_entry = FirstEntryOutcome::Positioned;
    admitted.item_fence = Some(item_fence_of(current).ok_or("item fence")?);
    owner.quest_catalogue = Some(if case.swamp() {
        Arc::new(
            load_embedded_quest_state("content-1")
                .map_err(debug)?
                .catalogue()
                .clone(),
        )
    } else if matches!(case, Case::AdditionalMintOutput) {
        owed::extra_output_catalogue()?
    } else {
        owed::m01c_catalogue(None)?
    });
    deps.initialize(&owner).await;
    if case.swamp() {
        for epoch in [1_i64, 2] {
            sqlx::query(
                "INSERT INTO game_world_reset_epochs(world_id,reset_epoch,target_digest,map_revision,server_digest,client_digest,frame_digest,calendar,calendar_revision,activated_at,reset_month)
                 VALUES(encode($1,'hex')::uuid,$2,$3,'map-1',$3,$3,$3,'TIBIA_SERVER_SAVE_BERLIN_06',1,'2031-06-13T12:00:00Z','2031-06')",
            )
            .bind(owner.world_id.as_bytes().as_slice())
            .bind(epoch)
            .bind([7_u8; 32].as_slice())
            .execute(&h.pool)
            .await?;
            sqlx::query(
                "INSERT INTO game_world_event_epochs(world_id,reset_epoch,active,announcement,seasonal_calendar_revision,seasonal_event_keys)
                 VALUES(encode($1,'hex')::uuid,$2,false,'',1,'{}')",
            )
            .bind(owner.world_id.as_bytes().as_slice())
            .bind(epoch)
            .execute(&h.pool)
            .await?;
        }
        sqlx::query("INSERT INTO game_world_reset_active VALUES(encode($1,'hex')::uuid,1)")
            .bind(owner.world_id.as_bytes().as_slice())
            .execute(&h.pool)
            .await?;
    }
    owner.admit_quest_session(&admitted).await;
    super::item_look_fixtures::seed_main_backpack(&h, &[]).await?;
    let world = World {
        actor: deps.actor,
        start,
        ottokar,
    };
    match case {
        Case::Pickup => Box::pin(pickup(&owner, &admitted, &h, &world)).await?,
        Case::NoProgression => {
            Box::pin(no_progression(&owner, &admitted, &h, &world)).await?;
        }
        Case::DropReceiptIgnored => {
            Box::pin(drop_receipt_ignored(&owner, &admitted, &h, &world)).await?;
        }
        Case::RecoveredDrop | Case::RecoveredModernPickup => {
            Box::pin(ineligible_recovery(&mut owner, admitted, &h, &world, case)).await?;
        }
        Case::RecoveredInbox | Case::ContendedModernInbox | Case::ContendedExactMailReplay
        | Case::ReplayedInbox => {
            Box::pin(inbox_recovery(&owner, admitted, &h, case)).await?;
        }
        Case::ContainerPickup | Case::AdditionalMintOutput => {
            Box::pin(multi_item_collect(&owner, &admitted, &h, &world, case)).await?;
        }
        Case::Successor => Box::pin(successor(&owner, &admitted, &h)).await?,
        Case::UnknownKey => Box::pin(unknown_key(&owner, &admitted, &h)).await?,
        Case::LiveTail => Box::pin(live_tail(&owner, &admitted, &h, &world)).await?,
        Case::Gates => {
            let premium = premium.as_ref().ok_or("premium coordinator")?;
            Box::pin(gates(&mut owner, &admitted, &h, &world, premium)).await?;
        }
        Case::OccurrenceControl => {
            Box::pin(occurrence(&mut owner, &admitted, &h, &world, 2)).await?;
        }
        Case::OccurrenceStale => {
            Box::pin(occurrence(&mut owner, &admitted, &h, &world, 1)).await?;
        }
        Case::Deadline => Box::pin(deadline(&owner, &admitted, &h)).await?,
        Case::DefinitionChanged => Box::pin(definition_changed(&owner, &admitted, &h)).await?,
    }
    drop(seal);
    h.cleanup().await
}

/// The actor's own Ground cell (the loop owner's internal, negative floor), which a drop always
/// reaches.
fn own_tile(start: Position) -> WorldTilePosition {
    WorldTilePosition {
        x: i32::from(start.x),
        y: i32::from(start.y),
        floor: i16::from(start.floor),
    }
}

fn m01c_identity(owner: &ComposedFreshAdmission<'_, '_, '_>) -> TestResult<[u8; 32]> {
    collection_identity(owner.quest_catalogue.as_deref().ok_or("catalogue")?, KEY)
}

fn retry_at(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    session: GameSessionId,
) -> TestResult<Option<Instant>> {
    Ok(owner
        .states
        .quest_sessions
        .lock()
        .map_err(debug)?
        .get(&session)
        .ok_or("quest session")?
        .retry_at)
}

fn set_retry_at(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    session: GameSessionId,
    at: Option<Instant>,
) -> TestResult {
    owner
        .states
        .quest_sessions
        .lock()
        .map_err(debug)?
        .get_mut(&session)
        .ok_or("quest session")?
        .retry_at = at;
    Ok(())
}

/// Drop the key on the actor's tile, then pick it up again: two committed command 9 moves.
async fn drop_and_pick_up(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    world: &World,
    fence: CurrentCharacterItemFence,
    item: [u8; 16],
    drop_command: u64,
    pickup_command: u64,
) -> TestResult {
    let ground = own_tile(world.start);
    assert_eq!(
        move_item(
            owner,
            world.actor,
            fence,
            drop_command,
            item,
            LoopTarget::Ground(ground)
        )
        .await,
        LoopMoveResult::Committed,
        "drop the key on the actor's tile"
    );
    assert_eq!(
        move_item(
            owner,
            world.actor,
            fence,
            pickup_command,
            item,
            LoopTarget::MainBackpack
        )
        .await,
        LoopMoveResult::Committed,
        "pick the key up from the Ground"
    );
    Ok(())
}

/// T1: the pickup's own transaction decides the row; the composed tail pays it once.
async fn pickup(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &AdmittedSession,
    h: &Harness,
    world: &World,
) -> TestResult {
    let fence = admitted.item_fence.ok_or("item fence")?;
    let key = mint_key(owner, fence, 90990, 5010).await?;
    assert_eq!(
        gameplay_fence(owner, admitted.game_session_id).await?.item_fence(),
        fence,
        "reward mint preserves the admitted item fence"
    );
    assert_eq!(
        owed::key_number(h, key).await?,
        Some(5010),
        "the reward owner minted a genuine numbered key"
    );
    assert_eq!(
        outcome_count(h).await?,
        0,
        "a MINT outside the Collect probe decides nothing"
    );
    assert_eq!(
        move_item(
            owner,
            world.actor,
            fence,
            90995,
            key,
            LoopTarget::Ground(own_tile(world.start))
        )
        .await,
        LoopMoveResult::Committed
    );
    assert_eq!(
        outcome_count(h).await?,
        0,
        "a drop leaves nothing carried to decide"
    );
    assert_eq!(
        move_item(
            owner,
            world.actor,
            fence,
            91001,
            key,
            LoopTarget::MainBackpack
        )
        .await,
        LoopMoveResult::Committed
    );
    assert_eq!(
        outcome(h, 91001, KEY).await?,
        Some((2, None, 1)),
        "the pickup decided a loop-move row and the tail paid it"
    );
    assert_eq!(track(h, TRACK).await?, 1);
    assert_eq!(receipts(h, KEY, Some(91001)).await?, 1);
    assert_eq!(
        receipts(h, KEY, None).await?,
        1,
        "exactly one receipt, caused by the pickup"
    );
    Ok(())
}

async fn no_progression(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &AdmittedSession,
    h: &Harness,
    world: &World,
) -> TestResult {
    let fence = admitted.item_fence.ok_or("item fence")?;
    let item = mint_key(owner, fence, 91050, 5010).await?;
    let request = owed::reward_request(
        owner, fence, 91049, oteryn_gameplay_items::mail::STAMPED_PARCEL_KEY,
    )?;
    let parcel = owed::mint_bundle(owner, fence, request).await?;
    // Seed a legacy character without progression. Production progression rows
    // are immutable outside their own typed writers.
    let mut tx = h.pool.begin().await?;
    sqlx::query("SET LOCAL session_replication_role=replica")
        .execute(&mut *tx)
        .await?;
    let deleted = sqlx::query(
        "DELETE FROM game_character_progression_state WHERE character_id=encode($1,'hex')::uuid",
    )
    .bind(fence.character_id.as_bytes().as_slice())
    .execute(&mut *tx)
    .await?;
    assert_eq!(deleted.rows_affected(), 1);
    tx.commit().await?;
    assert_eq!(
        move_item(
            owner, world.actor, fence, 91051, item,
            LoopTarget::Container(crate::gameplay_transport::item_view::ItemKey::Instance(parcel)),
        ).await,
        LoopMoveResult::Committed,
        "an eligible move within carried inventory reaches Collect without a progression row",
    );
    assert_eq!(
        move_item(owner, world.actor, fence, 91052, item, LoopTarget::Ground(own_tile(world.start))).await,
        LoopMoveResult::Committed,
        "an inapplicable item move does not depend on a progression row",
    );
    assert_eq!(outcome_count(h).await?, 0);
    Ok(())
}

/// A drop receipt is not an acquisition event.  An already-carried matching
/// item must not let dropping a second item complete Collect.
async fn drop_receipt_ignored(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &AdmittedSession,
    h: &Harness,
    world: &World,
) -> TestResult {
    let fence = admitted.item_fence.ok_or("item fence")?;
    let carried = mint_key(owner, fence, 91100, 5010).await?;
    let dropped = mint_key(owner, fence, 91101, 5011).await?;
    assert_eq!(owed::key_number(h, carried).await?, Some(5010));
    assert_eq!(
        move_item(
            owner,
            world.actor,
            fence,
            91102,
            dropped,
            LoopTarget::Ground(own_tile(world.start)),
        )
        .await,
        LoopMoveResult::Committed
    );
    assert_eq!(
        outcome(h, 91102, KEY).await?,
        None,
        "dropping an unrelated item cannot collect an item already carried"
    );
    assert_eq!(track(h, TRACK).await?, 0);
    Ok(())
}

/// T2: a row decided under an earlier GameSession pays under the current fence and keeps its
/// origin cause; the legacy path still refuses that foreign command.
async fn successor(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &AdmittedSession,
    h: &Harness,
) -> TestResult {
    let fence = gameplay_fence(owner, admitted.game_session_id).await?;
    // The predecessor GameSession is represented by its CommandRef alone: payout reads only the
    // durable row, never the origin session's state.
    let predecessor = GameSessionId::decode(&id(51)).map_err(debug)?;
    assert_ne!(predecessor, admitted.game_session_id);
    seed_owed(
        h,
        fence.character_id.as_bytes(),
        predecessor,
        92001,
        KEY,
        m01c_identity(owner)?,
        None,
    )
    .await?;
    owner.admit_quest_session(admitted).await;
    assert_eq!(outcome(h, 92001, KEY).await?, Some((2, None, 1)));
    assert_eq!(track(h, TRACK).await?, 1);
    assert_eq!(
        owed::receipts_of_cause(h, KEY, predecessor, 92001).await?,
        1,
        "the receipt keeps the origin GameSession as its cause"
    );
    let legacy = owed::legacy_commit(
        owner,
        admitted.game_session_id,
        CommandRef::new(predecessor, CommandId::new(92001).map_err(debug)?),
        KEY,
    )
    .await?;
    assert!(
        matches!(legacy, Err(CharacterProgressionError::AuthorityRejected)),
        "a replaced session's command stays refused outside the owed path: {legacy:?}"
    );
    Ok(())
}

/// T3: a row whose key left the catalogue lapses only under the current fence.
async fn unknown_key(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &AdmittedSession,
    h: &Harness,
) -> TestResult {
    let session = admitted.game_session_id;
    let stale = gameplay_fence(owner, session).await?;
    seed_owed(
        h,
        stale.character_id.as_bytes(),
        session,
        94001,
        RETIRED_KEY,
        [0x11; 32],
        None,
    )
    .await?;
    sqlx::query(
        "UPDATE game_durability_reconnect_sessions SET current_generation=current_generation+1",
    )
    .execute(&h.pool)
    .await?;
    let current = gameplay_fence(owner, session).await?;
    let origin = CommandRef::new(session, CommandId::new(94001).map_err(debug)?);
    assert!(
        crate::gameplay_transport::quest_collections::after_move(
            owner,
            admitted.runtime_actor.ok_or("runtime actor")?,
            UseCommand {
                game_session_id: session,
                command_id: 94001,
                item_fence: Some(stale.item_fence()),
            },
        )
        .await,
        "a stale foreground tail is acknowledged without borrowing successor authority"
    );
    assert_eq!(
        outcome(h, 94001, RETIRED_KEY).await?,
        Some((1, None, 1)),
        "the stale foreground fence leaves the row owed"
    );
    let first = owed::pay(owner, stale, origin, RETIRED_KEY).await?;
    assert!(
        matches!(first, Err(CharacterProgressionError::AuthorityRejected)),
        "a superseded generation is refused by the fence, before any lapse: {first:?}"
    );
    assert_eq!(
        outcome(h, 94001, RETIRED_KEY).await?,
        Some((1, None, 1)),
        "a stale owner leaves the row owed"
    );
    let second = owed::pay(owner, current, origin, RETIRED_KEY).await?;
    assert_eq!(
        outcome(h, 94001, RETIRED_KEY).await?,
        Some((3, Some("UNKNOWN_KEY".to_owned()), 1)),
        "the current owner lapses a key the catalogue no longer has: {second:?}"
    );
    assert_eq!(receipts(h, RETIRED_KEY, None).await?, 0);
    Ok(())
}

/// T4: a legal key and a qualifying committed transfer without an owed row pay nothing.
async fn live_tail(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &AdmittedSession,
    h: &Harness,
    world: &World,
) -> TestResult {
    let session = admitted.game_session_id;
    let fence = admitted.item_fence.ok_or("item fence")?;
    let key = mint_key(owner, fence, 93000, 5010).await?;
    assert_eq!(owed::key_number(h, key).await?, Some(5010));
    super::quest_world_callbacks_fixtures::input_item_with_transfer_ordinal(
        owner,
        fence,
        &Offering {
            position: world.ottokar,
            item: "oteryn:item.tibia.i3031".into(),
            count: 1,
        },
        930,
        true,
        93001,
    )
    .await?;
    assert_eq!(outcome_count(h).await?, 0, "no origin decided a row");
    assert!(
        crate::gameplay_transport::quest_collections::after_move(
            owner,
            world.actor,
            UseCommand {
                game_session_id: session,
                command_id: 93001,
                item_fence: Some(fence),
            },
        )
        .await,
        "the tail settles nothing and completes"
    );
    assert_eq!(track(h, TRACK).await?, 0);
    assert_eq!(receipts(h, KEY, None).await?, 0);
    let legacy = owed::legacy_commit(
        owner,
        session,
        CommandRef::new(session, CommandId::new(93001).map_err(debug)?),
        KEY,
    )
    .await?;
    assert!(
        matches!(
            legacy,
            Ok(QuestTransitionOutcome::Refused(QuestRefusal::StageMismatch))
        ),
        "inventory alone is never Collect proof: {legacy:?}"
    );
    assert_eq!(receipts(h, KEY, None).await?, 0);
    Ok(())
}

/// T5: origin gates (level, prerequisite) decide no row; a payout gate (Premium) lapses it.
async fn gates<'a>(
    owner: &mut ComposedFreshAdmission<'a, '_, '_>,
    admitted: &AdmittedSession,
    h: &Harness,
    world: &World,
    premium: &'a SpellPremiumCoordinator,
) -> TestResult {
    let session = admitted.game_session_id;
    let fence = admitted.item_fence.ok_or("item fence")?;
    let key = mint_key(owner, fence, 95000, 5010).await?;

    owner.quest_catalogue = Some(owed::m01c_catalogue(Some(
        serde_json::json!({"minimum_level": 999}),
    ))?);
    owner.refresh_quest_session(session, false).await;
    drop_and_pick_up(owner, world, fence, key, 95001, 95002).await?;
    assert_eq!(
        outcome(h, 95002, KEY).await?,
        None,
        "an unmet level decides no row"
    );
    assert_eq!(receipts(h, KEY, None).await?, 0);

    owner.quest_catalogue = Some(owed::m01c_catalogue(Some(serde_json::json!({
        "minimum_level": 1,
        "prerequisites": [{
            "requirement": "fixture: an uncompleted prerequisite quest",
            "quest": "oteryn:quest.m01c_owed_prerequisite"
        }]
    })))?);
    owner.refresh_quest_session(session, false).await;
    drop_and_pick_up(owner, world, fence, key, 95003, 95004).await?;
    assert_eq!(
        outcome(h, 95004, KEY).await?,
        None,
        "an unmet prerequisite decides no row"
    );
    assert_eq!(receipts(h, KEY, None).await?, 0);

    owner.quest_catalogue = Some(owed::m01c_catalogue(Some(
        serde_json::json!({"minimum_level": 1, "premium": true}),
    ))?);
    owner.refresh_quest_session(session, false).await;
    assert!(
        owner.premium_coordinator.is_none(),
        "the gate case starts as a free account"
    );
    drop_and_pick_up(owner, world, fence, key, 95005, 95006).await?;
    assert_eq!(
        outcome(h, 95006, KEY).await?,
        Some((3, Some("STAGE_MISMATCH".to_owned()), 1)),
        "a refused payout gate lapses the row"
    );
    assert_eq!(receipts(h, KEY, None).await?, 0);
    owner.premium_coordinator = Some(premium);
    owner.admit_quest_session(admitted).await;
    assert_eq!(
        outcome(h, 95006, KEY).await?,
        Some((3, Some("STAGE_MISMATCH".to_owned()), 1)),
        "later Premium cannot revive a lapsed row"
    );
    assert_eq!(receipts(h, KEY, None).await?, 0);
    assert_eq!(track(h, TRACK).await?, 0);
    // Control: the Premium account really pays a row it owes.
    let gameplay = gameplay_fence(owner, session).await?;
    seed_owed(
        h,
        gameplay.character_id.as_bytes(),
        session,
        95007,
        KEY,
        m01c_identity(owner)?,
        None,
    )
    .await?;
    owner.admit_quest_session(admitted).await;
    assert_eq!(
        outcome(h, 95007, KEY).await?,
        Some((2, None, 1)),
        "a Premium account's owed row pays"
    );
    assert_eq!(receipts(h, KEY, Some(95007)).await?, 1);
    assert_eq!(track(h, TRACK).await?, 1);
    Ok(())
}

/// T6: a save-scoped row pays only into the occurrence that decided it. `origin_epoch` 2 is the
/// control (the current save), 1 the previous save.
async fn occurrence(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &AdmittedSession,
    h: &Harness,
    world: &World,
    origin_epoch: i64,
) -> TestResult {
    let session = admitted.game_session_id;
    let [ottokar] = super::classic_quests_fixtures::install_positions(
        owner,
        admitted,
        [OTTOKAR],
        [world.ottokar],
    )
    .await?;
    sqlx::query(
        "UPDATE game_world_reset_active SET reset_epoch=2 WHERE world_id=encode($1,'hex')::uuid",
    )
    .bind(owner.world_id.as_bytes().as_slice())
    .execute(&h.pool)
    .await?;
    owner.refresh_quest_session(session, false).await;
    super::classic_quests_fixtures::talk(owner, admitted, ottokar, 96001, "hi").await?;
    let reply =
        super::classic_quests_fixtures::talk(owner, admitted, ottokar, 96002, "swamp fever")
            .await?;
    assert!(
        reply.iter().any(|line| line.contains("medicine pouches")),
        "Ottokar opens Swamp Fever in the current save: {reply:?}"
    );
    let catalogue = Arc::clone(owner.quest_catalogue.as_ref().ok_or("catalogue")?);
    let binding = catalogue
        .authored_bindings()
        .ok_or("authored bindings")?
        .quests
        .iter()
        .find(|binding| binding.quest == SWAMP_FEVER)
        .ok_or("Swamp Fever binding")?;
    let Some(stage) = binding.stages.iter().find(|stage| stage.key == "s2") else {
        return Err("expected the Medicine Pouch collection slice".into());
    };
    let Trigger::Collect { collection } = &stage.trigger else {
        return Err("expected a native collection stage".into());
    };
    let progress = || async {
        sqlx::query_scalar::<_, i64>(
            "SELECT count(*) FROM game_character_event_quest_progress
             WHERE quest_key=$1 AND transition_key=$2 AND reset_epoch=2",
        )
        .bind(SWAMP_FEVER)
        .bind(&collection.key)
        .fetch_one(&h.pool)
        .await
    };
    assert_eq!(progress().await?, 0, "nothing collected in this save yet");
    let before = owed::tracks(h).await?;
    let fence = gameplay_fence(owner, session).await?;
    seed_owed(
        h,
        fence.character_id.as_bytes(),
        session,
        96003,
        &collection.key,
        collection.definition_identity()?,
        Some((owner.world_id.as_bytes().as_slice(), origin_epoch)),
    )
    .await?;
    owner.admit_quest_session(admitted).await;
    if origin_epoch == 2 {
        assert_eq!(
            outcome(h, 96003, &collection.key).await?,
            Some((2, None, 1)),
            "a row of the current save pays"
        );
        assert_eq!(progress().await?, 1, "one projection into the current save");
    } else {
        assert_eq!(
            outcome(h, 96003, &collection.key).await?,
            Some((3, Some("STAGE_MISMATCH".to_owned()), 1)),
            "a row of an earlier save lapses"
        );
        assert_eq!(
            progress().await?,
            0,
            "no Collect projection into the current save"
        );
        assert_eq!(owed::tracks(h).await?, before, "tracks unchanged");
    }
    Ok(())
}

/// T7: a busy drain's deadline survives a concurrent refresh, and the cadence then drains.
async fn deadline(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &AdmittedSession,
    h: &Harness,
) -> TestResult {
    let session = admitted.game_session_id;
    let fence = gameplay_fence(owner, session).await?;
    seed_owed(
        h,
        fence.character_id.as_bytes(),
        session,
        97001,
        KEY,
        m01c_identity(owner)?,
        None,
    )
    .await?;
    set_retry_at(owner, session, None)?;
    // Pause a refresh after its fence read, drain against a held holder, then let the refresh
    // publish its result.
    let pause = crate::gameplay_transport::quest_admission::test_pause::install();
    let refresh = owner.refresh_quest_session(session, false);
    let contention = async {
        pause.reached.notified().await;
        let held =
            crate::gameplay_transport::fixture_checkout(owner.root.checkout_semantic_pass())
                .map_err(debug)?;
        let acknowledged = crate::gameplay_transport::quest_collections::after_move(
            owner,
            admitted.runtime_actor.ok_or("runtime actor")?,
            UseCommand {
                game_session_id: session,
                command_id: 97002,
                item_fence: admitted.item_fence,
            },
        )
        .await;
        let parked = crate::gameplay_transport::quest_collections::after_inventory_change(
            owner,
            UseCommand {
                game_session_id: session,
                command_id: 97001,
                item_fence: admitted.item_fence,
            },
            true,
        )
        .await;
        assert!(
            parked.is_err_and(|error| error.is_holder_unavailable()),
            "live replay must get the holder error so it can park"
        );
        let settled =
            crate::gameplay_transport::quest_collections::settle_owed_collects(owner, session)
                .await;
        let scheduled = retry_at(owner, session)?;
        held.run(|_, _| Box::pin(async { Ok(()) }))
            .await
            .map_err(debug)?;
        pause.resume.notify_one();
        Ok::<_, Box<dyn std::error::Error>>((acknowledged, settled, scheduled))
    };
    let ((), contended) = tokio::time::timeout(
        Duration::from_secs(30),
        super::fixture::join_two(refresh, contention),
    )
    .await?;
    let (acknowledged, settled, scheduled) = contended?;
    assert!(
        acknowledged,
        "older owed contention cannot fail a committed command's tail"
    );
    assert!(!settled, "a busy holder keeps the row owed");
    assert!(scheduled.is_some(), "the busy drain schedules a retry");
    // The refresh may only bring the deadline forward (its guardian retry), never clear or
    // defer it.
    let kept = retry_at(owner, session)?;
    assert!(
        kept.zip(scheduled).is_some_and(|(kept, scheduled)| kept <= scheduled),
        "the refresh keeps the drain's deadline: {kept:?} after {scheduled:?}"
    );
    assert_eq!(outcome(h, 97001, KEY).await?, Some((1, None, 1)));
    assert_eq!(receipts(h, KEY, None).await?, 0);

    set_retry_at(owner, session, Some(Instant::now()))?;
    owner.refresh_due_quest_sessions().await;
    assert_eq!(
        outcome(h, 97001, KEY).await?,
        Some((2, None, 1)),
        "the cadence drains the row"
    );
    assert_eq!(track(h, TRACK).await?, 1);
    assert_eq!(receipts(h, KEY, Some(97001)).await?, 1);
    Ok(())
}

/// Round 2, item 3: a row decided under another Collect definition lapses.
async fn definition_changed(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &AdmittedSession,
    h: &Harness,
) -> TestResult {
    let fence = gameplay_fence(owner, admitted.game_session_id).await?;
    let current = m01c_identity(owner)?;
    let decided = [0x5a; 32];
    assert_ne!(decided, current);
    seed_owed(
        h,
        fence.character_id.as_bytes(),
        admitted.game_session_id,
        98001,
        KEY,
        decided,
        None,
    )
    .await?;
    owner.admit_quest_session(admitted).await;
    assert_eq!(
        outcome(h, 98001, KEY).await?,
        Some((3, Some("DEFINITION_CHANGED".to_owned()), 1)),
        "proof of another Collect definition lapses"
    );
    assert_eq!(receipts(h, KEY, None).await?, 0);
    assert_eq!(track(h, TRACK).await?, 0);
    Ok(())
}

fn reserve_move(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &AdmittedSession,
    destination: oteryn_protocol_oteryn::item_view::ItemMoveDestination,
) -> TestResult<(
    crate::gameplay_transport::session_ingress::SessionCommandStream,
    CommandRef,
)> {
    use oteryn_protocol_oteryn::item_view as items;
    let wire = items::encode_item_move_intent_with_equip_drop(&items::ItemMoveIntent {
        source: std::num::NonZeroU64::MIN,
        destination,
    }, true)
    .map_err(debug)?;
    if !admitted.continuity.selected_capabilities.command_selected(items::COMMAND_TYPE_ITEM_MOVE_INTENT) {
        return super::item_mutation_receipt::reserve(owner, admitted, &wire);
    }
    // Resume checks the retained command against the negotiated capability,
    // actor, and fence. Reserve the same binding as real command-9 ingress.
    use crate::gameplay_transport::session_ingress::{CommandAction, SessionCommandStream};
    let ingress = &owner.states.command_ingress;
    let command_id = admitted.continuity.next_command_id;
    let reference = CommandRef::new(admitted.game_session_id, CommandId::new(command_id).map_err(debug)?);
    let view = oteryn_protocol_oteryn::ClientCommandView {
        command_id,
        command_type: items::COMMAND_TYPE_ITEM_MOVE_INTENT,
        payload: &wire,
    };
    let mut stream = SessionCommandStream::open(Some(ingress), admitted).ok_or("open move ingress")?;
    assert!(matches!(
        stream.begin_command(view, admitted, admitted.continuity.server_sequence, false),
        Ok(CommandAction::Execute)
    ));
    ingress.bind_item_move(admitted, view).ok_or("retain move ingress")?;
    Ok((stream, reference))
}

async fn assert_recovered_move(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
    reference: CommandRef,
) -> TestResult {
    use oteryn_protocol_oteryn::item_view::{ItemMoveOutcome, decode_item_move_result};
    let (_, payload) = super::item_mutation_receipt::recover(owner, admitted, reference).await?;
    assert_eq!(decode_item_move_result(&payload).map_err(debug)?, ItemMoveOutcome::Moved);
    Ok(())
}

async fn ineligible_recovery(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
    h: &Harness,
    world: &World,
    case: Case,
) -> TestResult {
    use crate::gameplay_transport::session_ingress::ItemMutationReceipt;
    use oteryn_protocol_oteryn::item_view::ItemMoveDestination;

    let fence = admitted.item_fence.ok_or("item fence")?;
    mint_key(owner, fence, 98100, 5010).await?;
    let unrelated = mint_key(owner, fence, 98101, 5011).await?;
    let ground = own_tile(world.start);
    let drop = matches!(case, Case::RecoveredDrop);
    if drop {
        owed::remove_collect_schema(h).await?;
    } else {
        assert_eq!(
            move_item(owner, world.actor, fence, 98102, unrelated, LoopTarget::Ground(ground)).await,
            LoopMoveResult::Committed
        );
    }
    let (stream, reference) = reserve_move(owner, &admitted, if drop {
        ItemMoveDestination::Ground(WorldTilePosition { floor: -ground.floor, ..ground })
    } else {
        ItemMoveDestination::MainBackpack
    })?;
    owner.mark_item_mutation(reference, ItemMutationReceipt::Move);
    let catalogue = owner.quest_catalogue.take();
    let target = if drop { LoopTarget::Ground(ground) } else { LoopTarget::MainBackpack };
    let id = reference.command_id().get();
    assert_eq!(move_item(owner, world.actor, fence, id, unrelated, target).await,
        LoopMoveResult::Committed);
    owner.quest_catalogue = catalogue;
    if drop {
        owed::install_collect_schema(h).await?;
    }
    assert_eq!(outcome_count(h).await?, 0);
    std::mem::drop(stream);

    assert_recovered_move(owner, admitted, reference).await?;
    assert_eq!(outcome(h, id, KEY).await?, None, "the receipt cannot reconstruct Collect");
    assert_eq!(track(h, TRACK).await?, 0);
    Ok(())
}

fn bundle_request(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    fence: CurrentCharacterItemFence,
    command: u64,
    extra: bool,
) -> TestResult<crate::durability::reward_claim_mint::RewardClaimMintRequest> {
    use crate::durability::reward_claim_mint::RewardClaimMintContent;
    let mut request = owed::reward_request(
        owner, fence, command, oteryn_gameplay_items::mail::STAMPED_PARCEL_KEY,
    )?;
    let output_key = if extra { owed::EXTRA_OUTPUT_ITEM } else { "oteryn:item.tibia.i2969" };
    let item = owed::reward_request(owner, fence, command, output_key)?.item;
    let output = RewardClaimMintContent {
        item,
        quantity: 1,
        key_number: (!extra).then_some(5010),
        text: None,
        fluid_subtype: None,
        charges_remaining: None,
    };
    if extra {
        request.additional_items.push(output);
    } else {
        request.contents.push(output);
    }
    Ok(request)
}

async fn multi_item_collect(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &AdmittedSession,
    h: &Harness,
    world: &World,
    case: Case,
) -> TestResult {
    use crate::durability::quest_state::collect_outcome::with_collect_probe;
    use crate::gameplay_transport::quest_collections::collect_probe;
    let fence = admitted.item_fence.ok_or("item fence")?;
    let mint_command = 98200;
    let collect_command = 98202;
    let extra = matches!(case, Case::AdditionalMintOutput);
    let request = bundle_request(owner, fence, mint_command, extra)?;
    if extra {
        let command = UseCommand {
            command_id: mint_command,
            game_session_id: admitted.game_session_id,
            item_fence: Some(fence),
        };
        let probe = collect_probe(owner, &command).ok_or("Collect probe")?;
        with_collect_probe(Some(probe), owed::mint_bundle(owner, fence, request)).await?;
        assert_eq!(outcome(h, mint_command, KEY).await?, Some((1, None, 3)));
    } else {
        let parcel = owed::mint_bundle(owner, fence, request).await?;
        drop_and_pick_up(owner, world, fence, parcel, 98201, collect_command).await?;
        assert_eq!(outcome(h, collect_command, KEY).await?, Some((2, None, 1)));
        assert_eq!(receipts(h, KEY, Some(collect_command)).await?, 1);
    }
    assert_eq!(outcome_count(h).await?, 1);
    Ok(())
}

async fn inbox_recovery(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    mut admitted: AdmittedSession,
    h: &Harness,
    case: Case,
) -> TestResult {
    use crate::durability::item_loop_move::DepotSearchRetrieval;
    use crate::gameplay_transport::{
        item_ref_admission::NativeItemWeights, session_ingress::ItemMutationReceipt,
    };
    use oteryn_protocol_oteryn::item_view::ItemMoveDestination;

    let fence = admitted.item_fence.ok_or("item fence")?;
    let request = bundle_request(owner, fence, 98300, false)?;
    let parcel = owed::mint_bundle(owner, fence, request).await?;
    // Seed delivered mail custody, preserving the genuinely minted parcel tree.
    let mut tx = h.pool.begin().await?;
    sqlx::query("SET LOCAL session_replication_role = replica").execute(&mut *tx).await?;
    let seeded = sqlx::query(
        "WITH carried AS (DELETE FROM game_item_container_entries WHERE item_instance_id=encode($1,'hex')::uuid RETURNING item_instance_id,world_id,character_id)
         INSERT INTO game_item_character_inbox_locations(item_instance_id,world_id,character_id,ordinal)
         SELECT item_instance_id,world_id,character_id,1 FROM carried",
    ).bind(parcel.as_slice()).execute(&mut *tx).await?;
    assert_eq!(seeded.rows_affected(), 1);
    sqlx::query(
        "INSERT INTO game_character_inbox_counters(character_id,next_ordinal,committed)
         VALUES(encode($1,'hex')::uuid,2,1) ON CONFLICT(character_id)
         DO UPDATE SET next_ordinal=2,committed=1",
    ).bind(fence.character_id.as_bytes().as_slice()).execute(&mut *tx).await?;
    tx.commit().await?;

    let modern = matches!(case, Case::ContendedModernInbox | Case::ContendedExactMailReplay);
    if !modern {
        owed::remove_collect_schema(h).await?;
    }
    if matches!(case, Case::ContendedModernInbox) {
        use crate::gameplay_transport::capabilities::SelectedCapabilities;
        use crate::gameplay_transport::connection::FreshAdmissionAuthority;
        use oteryn_protocol_oteryn::{
            item_view::CAPABILITY_ITEM_VIEW_MOVE_V1,
            world_spatial_entities::CAPABILITY_WORLD_SPATIAL_ENTITIES,
        };
        admitted.continuity.selected_capabilities = SelectedCapabilities::select(
            owner.offered_capabilities(),
            &[CAPABILITY_ITEM_VIEW_MOVE_V1, CAPABILITY_WORLD_SPATIAL_ENTITIES],
        )
        .filter(|caps| caps.contains(CAPABILITY_ITEM_VIEW_MOVE_V1))
        .ok_or("Inbox move capabilities")?;
    }
    let (stream, reference) = reserve_move(owner, &admitted, ItemMoveDestination::MainBackpack)?;
    owner.mark_item_mutation(reference, ItemMutationReceipt::InboxWithdrawal(parcel));
    {
        let permit = owner.spell_lane_permit().await.map_err(debug)?;
        let native = owner.active_generation
            .and_then(|generation| generation.native_gameplay())
            .ok_or("native Inbox content")?;
        let weights = NativeItemWeights(native);
        let withdraw = || owner.root.withdraw_mail_root(
            &permit, owner.character, owner.holder, fence, reference, &weights, parcel,
        );
        let withdrawal = withdraw().await?.map_err(debug)?;
        assert_eq!(withdrawal, DepotSearchRetrieval::Retrieved(1));
        if matches!(case, Case::ContendedExactMailReplay) {
            use crate::durability::quest_state::collect_outcome::with_collect_probe;
            use crate::gameplay_transport::quest_collections::collect_probe;

            let command = UseCommand {
                game_session_id: reference.game_session_id(),
                command_id: reference.command_id().get(),
                item_fence: Some(fence),
            };
            let probe = collect_probe(owner, &command).ok_or("Collect probe")?;
            // Keep a second connection's lock through the replay result, even
            // if the retrieval owner waits until its semantic deadline.
            let mut blocker = h.pool.begin().await?;
            sqlx::query("SELECT 1 FROM game_character_roots WHERE character_id=encode($1,'hex')::uuid FOR UPDATE")
                .bind(fence.character_id.as_bytes().as_slice())
                .fetch_one(&mut *blocker)
                .await?;
            let replay = with_collect_probe(Some(probe), withdraw()).await;
            blocker.rollback().await?;
            assert_eq!(replay?.map_err(debug)?, DepotSearchRetrieval::Retrieved(1));
            assert_eq!(outcome_count(h).await?, 0);
            return Ok(());
        }
    }
    if !modern {
        owed::install_collect_schema(h).await?;
    }
    assert_eq!(outcome_count(h).await?, 0);
    drop(stream);

    if modern {
        assert_contended_inbox_resume(owner, admitted, h, reference, parcel).await?;
        assert_eq!(outcome_count(h).await?, 0);
        return Ok(());
    } else if matches!(case, Case::ReplayedInbox) {
        use crate::gameplay_transport::connection::FreshAdmissionAuthority;
        let replay = owner.committed_loop_move(
            admitted.runtime_actor.ok_or("actor")?,
            UseCommand {
                game_session_id: reference.game_session_id(),
                command_id: reference.command_id().get(),
                item_fence: Some(fence),
            },
        ).await;
        assert_eq!(replay, crate::gameplay_transport::ReceiptOutcome::Committed(oteryn_protocol_oteryn::item_view::ItemMoveOutcome::Moved));
    } else {
        assert_recovered_move(owner, admitted, reference).await?;
    }
    let command = reference.command_id().get();
    assert_eq!(outcome(h, command, KEY).await?, Some((2, None, 1)));
    assert_eq!(receipts(h, KEY, Some(command)).await?, 1);
    Ok(())
}

async fn assert_contended_inbox_resume(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
    h: &Harness,
    reference: CommandRef,
    parcel: [u8; 16],
) -> TestResult {
    use crate::durability::item_loop_move::DepotSearchRetrieval;
    use crate::gameplay_transport::connection::ControlLossResult;
    use crate::gameplay_transport::resume::{PREPARE_TEST_BARRIER, PrepareTestBarrier};
    use oteryn_protocol_oteryn::item_view::{ItemMoveOutcome, decode_item_move_result};

    super::maintain_ready(owner.root).await?;
    assert_eq!(
        owner.lose_control_for_cause(admitted, Duration::ZERO, None).await,
        ControlLossResult::Recorded
    );
    let fence = admitted.item_fence.ok_or("original Inbox fence")?;
    let ingress = &owner.states.command_ingress;
    let (pending, wire, _) = ingress
        .pending_use_receipt(admitted.game_session_id, admitted.item_fence)
        .flatten()
        .ok_or("pending Inbox move")?;
    assert_eq!(pending, reference);

    let barrier = Arc::new(PrepareTestBarrier {
        pause_before_house_placement: true,
        ..Default::default()
    });
    let mut resume = std::pin::pin!(PREPARE_TEST_BARRIER.scope(
        Arc::clone(&barrier),
        super::item_mutation_receipt::resume_replay_move(
            owner, admitted, reference, &wire, admitted.continuity.server_sequence,
        ),
    ));
    // Let resume finish its staff fence check before contending with the
    // pending receipt recovery on a second PostgreSQL connection.
    tokio::select! {
        () = barrier.ready.notified() => {}
        early = &mut resume => return Err(format!("resume ended before receipt recovery: {early:?}").into()),
    }
    let mut blocker = h.pool.begin().await?;
    sqlx::query("SELECT 1 FROM game_character_roots WHERE character_id=encode($1,'hex')::uuid FOR UPDATE")
        .bind(fence.character_id.as_bytes().as_slice())
        .fetch_one(&mut *blocker)
        .await?;
    assert_eq!(
        owner.root.read_mail_withdrawal_receipt(owner.character, fence, reference, parcel).await?,
        Some(DepotSearchRetrieval::Retrieved(1))
    );
    barrier.release.notify_one();
    let recovered = async {
        let mut poll = tokio::time::interval(Duration::from_millis(10));
        while ingress.pending_reconciliation(reference) {
            poll.tick().await;
        }
    };
    let result = tokio::select! {
        result = &mut resume => {
            blocker.rollback().await?;
            result
        }
        () = recovered => {
            blocker.rollback().await?;
            resume.await
        }
    };
    let (_, reply) = result.map_err(|error| format!(
        "Inbox resume with root lock (command pending: {}): {error}",
        ingress.pending_reconciliation(reference),
    ))?;
    assert_eq!(decode_item_move_result(&reply).map_err(debug)?, ItemMoveOutcome::Moved);
    assert!(!ingress.pending_reconciliation(reference));
    Ok(())
}
