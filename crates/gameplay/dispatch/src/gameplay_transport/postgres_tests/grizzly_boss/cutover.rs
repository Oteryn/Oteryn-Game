//! A visit and an activity that are open when the operator starts a World cutover. The
//! activity holds the cutover back until its player returned. The visit crosses it: only the
//! Channel owner of the next release ends it, and because its owner is another one, long
//! before the ten minutes of the visit are over.
use super::super::activity_runtime_fixtures::{
    allocate_ready_instance, session as session_id, transport as transport_ref,
};
use super::super::item_forge_fixtures::recovery;
use super::super::{
    activity_deadline_paging_fixtures, death_ml_loss_composed_fixtures, house_transfer_fixtures,
    maintain_ready, planned_world_reset_fixtures::reset_fixture, staff_fixtures,
    world_cutover_fixtures as release,
};
use super::*;
use crate::durability::activity_handoff::{
    ActivityContentPin, ActivityEnterOutcome, ActivityEnterRequest, ActivityHandoffOwner,
    ActivityParticipant, ActivityReturnOutcome, ActivityReturnReason, ActivityReturnRequest,
};
use crate::durability::character_last_position::{
    LastPositionCell, LastPositionRecord, LastVitals,
};
use crate::durability::fresh_admission::{ExpiredLossReleaseV1, FreshAdmissionStore};
use crate::durability::item_transfer::CurrentCharacterItemFence;
use crate::durability::world_reset::{WorldContentTuple, WorldCutoverOutcome};
use crate::gameplay_transport::{canonical_uuid, item_fence_of};
use serde_json::Value;

const OPEN_ACTIVITY: &str =
    "World cutover refused: a Character is still in an Instance of the World";

#[test]
fn grizzly_boss_visit_open_across_a_world_cutover_ends_once_by_generation() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        eprintln!("GRIZZLY_BOSS_CUTOVER POSTGRES_CASE_SKIPPED no_admin_url");
        return Ok(());
    }
    std::thread::Builder::new()
        .stack_size(256 << 20)
        .spawn(|| scenario_with(1, false, None, false, true).map_err(|error| error.to_string()))?
        .join()
        .map_err(|_| "Grizzly boss cutover PostgreSQL thread panicked")??;
    Ok(())
}

/// What the old release leaves behind once its cutover is published.
pub(super) struct Published {
    /// The ended session of the player whose visit is still open, and its lease.
    left: AdmittedSession,
    left_lease: u64,
    old_server: [u8; 32],
    release: release::Release,
    content: WorldContentTuple,
    world: crate::map::boot::BundleWorld,
    content_controller: crate::content::ContentActivationController,
    content_pin: crate::content::NativeEntryContentPin,
    rows: Rows,
}

/// The durable rows of the visit, of its player and of the activity.
#[derive(Clone, Debug, PartialEq)]
struct Rows {
    visit: Value,
    visitor: Value,
    activity: Value,
}

/// The first release: the player leaves the game inside the boss room, another Character is
/// inside an activity, and the cutover is published as soon as that one returned.
pub(super) async fn publish(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    mut admitted: AdmittedSession,
    h: &Harness,
    actor: ExactActorRef,
    boss: &quest::GrizzlyBoss,
    origin: MovementLocalPosition,
) -> TestResult<Published> {
    admitted.runtime_actor = Some(actor);
    assert_position(owner, actor, local(boss.player_position)).await?;
    let left_lease = recovery::retire_session(h, owner, &admitted).await?;
    let visit = open_visit(h, owner.character).await?;
    assert_eq!(visit.state, GrizzlyBossEntryState::Active);
    assert_eq!(visit.scope_generation.get(), 1);
    assert_eq!(visit.exit, origin);
    assert!(!visit.expired);

    let served = owner.runtime.lock().await.content_pin().clone();
    let world_id = admitted.world_id;
    let (first_world, first) = world::release(boss, 1)?;
    assert_eq!(
        first_world.map_revision_digest(),
        served.map_revision_digest()
    );
    let old = first.content(
        served.server_artifact_digest(),
        served.client_artifact_digest(),
        served.frame_binding_digest(),
    );
    release::open_epoch(h, world_id, &first, old.clone()).await?;
    let (content_controller, content_pin) = next_content(world_id)?;
    let (world, release) = world::release(boss, 2)?;
    let content = release.content(
        content_pin.identity().server_artifact_digest(),
        content_pin.identity().client_artifact_digest(),
        content_pin.frame_binding().digest(),
    );
    assert_ne!(content.target, old.target);
    assert_ne!(content.server, old.server);

    let activity = Activity::enter(h, owner, &served).await?;
    // The old node stopped while that player was inside: every row stays as it is.
    release::publish_channel_readiness(h, false).await?;
    let open = rows(h).await?;
    maintain_ready(&h.root).await?;
    assert_eq!(
        h.root
            .publish_world_cutover(world_id, release.cutover(&content))
            .await?,
        WorldCutoverOutcome::Refused(OPEN_ACTIVITY.into())
    );
    assert_eq!(rows(h).await?, open, "the refusal keeps every row");
    assert_eq!(release::jobs(h).await?, 0);

    // It starts again with its own content and returns the player of the activity.
    release::publish_channel_readiness(h, true).await?;
    activity.leave(h, owner).await?;
    release::publish_channel_readiness(h, false).await?;
    let returned = rows(h).await?;
    assert_ne!(returned.activity, open.activity);
    assert_eq!(returned.visit, open.visit);
    assert_eq!(returned.visitor, open.visitor);
    maintain_ready(&h.root).await?;
    assert_eq!(
        h.root
            .publish_world_cutover(world_id, release.cutover(&content))
            .await?,
        WorldCutoverOutcome::Published
    );
    assert_eq!(rows(h).await?, returned, "the publication keeps every row");
    assert_eq!(release::jobs(h).await?, 1);
    Ok(Published {
        left: admitted,
        left_lease,
        old_server: old.server,
        release,
        content,
        world,
        content_controller,
        content_pin,
        rows: returned,
    })
}

/// The next release: a node with the runtime role takes the Channel over, activates the
/// epoch and admits the player, who still stands in the boss room.
pub(super) async fn next_release(
    mut h: Harness,
    admin: &str,
    published: Published,
    boss: &quest::GrizzlyBoss,
    origin: MovementLocalPosition,
) -> TestResult {
    let left = published.left;
    let world_id = left.world_id;
    maintain_ready(&h.root).await?;
    reset_fixture::replace(&h, world_id, left.channel_id, &h.node).await?;
    h.root = release::runtime_root(&h, admin).await?;
    let seal = h.recovery.seal_current().map_err(debug)?;
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    release::activate(
        &h,
        &authority,
        left.channel_id,
        published.content_pin.qualified_room(),
        &published.release,
        &published.content,
    )
    .await?;
    assert_eq!(
        rows(&h).await?,
        published.rows,
        "the activation keeps every row"
    );

    // The entry start is one tile west of the tile on which the visit began.
    let start = MovementLocalPosition {
        x: origin.x - 1,
        ..origin
    };
    let generation = published
        .content_controller
        .active()
        .ok_or("next generation")?;
    let native = generation.native_gameplay().ok_or("next native content")?;
    let cells = published
        .world
        .movement_cells(published.content_pin.qualified_room().movement_cells())
        .map_err(debug)?;
    let map_revision = published.world.map_revision_digest();
    let content = &published.content;
    let mut deps = Dependencies::new()?;
    deps.combat_room = Some(
        published
            .content_pin
            .qualified_room()
            .bundle_view(
                cells.clone(),
                content.frame,
                map_revision,
                crate::content::NativeEntryStart {
                    x: start.x,
                    y: start.y,
                    floor: start.floor,
                },
            )
            .ok_or("next Grizzly bundle room")?,
    );
    let mut runtime = ChannelRuntimeV1::from_committed_assignment(
        world_id,
        left.channel_id,
        crate::foundation::NodeId::decode(&id(1)).map_err(debug)?,
        1,
        2,
        2,
        "runtime-scope-assignment:2",
        8,
        ChannelContentPin::from_activation(
            world_id,
            2,
            content.server,
            content.client,
            content.frame,
            map_revision,
            (start.x, start.y, start.floor),
        ),
    )
    .map_err(debug)?;
    native
        .install_companion_policies(&mut runtime)
        .map_err(debug)?;
    deps.runtime = tokio::sync::Mutex::new(runtime);
    let mut owner = deps.owner(&h, &authority);
    owner.active_generation = Some(generation);
    owner.movement_cells = (&cells).into();
    owner.quest_catalogue = Some(Arc::new(
        oteryn_gameplay_quests::quest::loader::load_embedded_quest_state("content-1")
            .map_err(debug)?
            .catalogue()
            .clone(),
    ));

    maintain_ready(&h.root).await?;
    let session = recovery::publish_successor(&h, published.left_lease, 110).await?;
    assert_ne!(session, left.game_session_id);
    let (admitted, actor) = login(&owner, &deps, &h, left, session).await?;
    let fence = admitted.item_fence.ok_or("next item fence")?;
    assert_eq!(fence.character_lease_generation, published.left_lease + 1);
    assert_eq!(fence.scope_ownership_generation.get(), 2);

    // The visit is still the one of the old owner and its time is not over.
    let visit = open_visit(&h, &authority).await?;
    let binding = owner.runtime.lock().await.binding();
    assert_eq!(visit.state, GrizzlyBossEntryState::Active);
    assert_eq!(visit.scope_generation.get(), 1);
    assert_eq!(binding.scope_generation().get(), 2);
    assert!(!visit.expired);
    assert!(database_now(&h).await? < visit.deadline_unix_ms);
    assert_position(&owner, actor, local(boss.player_position)).await?;

    assert!(owner.reconcile_grizzly_boss(session).await);
    let (state, deadline): (String, i64) =
        sqlx::query_as("SELECT state,deadline_at FROM game_character_grizzly_boss_entries")
            .fetch_one(&h.pool)
            .await?;
    assert_eq!(
        (state.as_str(), deadline),
        ("CLOSED", visit.deadline_unix_ms)
    );
    assert!(
        database_now(&h).await? < deadline,
        "the new owner generation closed the visit, not the clock"
    );
    assert_position(&owner, actor, start).await?;
    let character = crate::domain::CharacterId::from_bytes(id(41)).map_err(debug)?;
    assert!(
        h.root
            .pending_grizzly_boss_entry(&authority, character)
            .await
            .map_err(debug)?
            .is_none()
    );
    let stored: (i32, i32, i16, Vec<u8>) = sqlx::query_as(
        "SELECT tile_x,tile_y,tile_floor,server_artifact_digest
         FROM game_character_last_positions WHERE character_id=encode($1,'hex')::uuid",
    )
    .bind(id(41).as_slice())
    .fetch_one(&h.pool)
    .await?;
    assert_eq!(
        stored,
        (start.x, start.y, start.floor, content.server.to_vec())
    );
    assert_ne!(content.server, published.old_server);

    // Neither the next input nor the next sweep ends it again.
    let closed = rows(&h).await?;
    assert!(owner.reconcile_grizzly_boss(session).await);
    assert!(owner.grizzly_boss_pass().await.map_err(debug)?);
    assert_eq!(rows(&h).await?, closed);
    assert_position(&owner, actor, start).await?;
    assert_eq!(visits(&h).await?, 1);
    assert_eq!(value(&owner, boss.storage).await?, 2);
    assert!(monsters(&owner).await?.is_empty());

    // The activity stays the closed one of the old release.
    assert_eq!(closed.activity, published.rows.activity);
    let activity: (i64, i64, i64) = sqlx::query_as(
        "SELECT (SELECT count(*) FROM game_activity_handoff_groups),
           (SELECT count(*) FROM game_activity_runtime_returns),
           (SELECT count(*) FROM game_durability_reconnect_sessions
            WHERE character_id=encode($1,'hex')::uuid AND session_state<>3)",
    )
    .bind(id(101).as_slice())
    .fetch_one(&h.pool)
    .await?;
    assert_eq!(activity, (1, 1, 0));
    drop(owner);
    eprintln!("GRIZZLY_BOSS_CUTOVER POSTGRES_CASE_COMPLETED");
    drop(authority);
    drop(seal);
    h.cleanup().await
}

/// The first entry of the new session from its durable rows only.
async fn login(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    deps: &Dependencies,
    h: &Harness,
    left: AdmittedSession,
    session: GameSessionId,
) -> TestResult<(AdmittedSession, ExactActorRef)> {
    use crate::gameplay_transport::connection::{ControllerBinding, SessionContinuity};
    let current = FreshAdmissionStore::from_root(h.root.clone())
        .current_session(session)
        .await?;
    let actor = {
        let mut runtime = owner.runtime.lock().await;
        let reservation = runtime.reserve_fresh_session(session).map_err(debug)?;
        let actor = runtime.commit_fresh_session(reservation).map_err(debug)?;
        runtime
            .bind_attacker_lease(actor, session, current.current_character_lease())
            .map_err(debug)?;
        actor
    };
    let gameplay = owner
        .current_quest_fence(session)
        .await
        .map_err(|()| "next gameplay fence")?
        .ok_or("next active session")?;
    let decided = owner
        .read_admission_position(gameplay)
        .await
        .map_err(|()| "next admission position")?;
    assert!(matches!(decided, AdmissionPosition::Stored(_)));
    {
        let mut runtime = owner.runtime.lock().await;
        owner
            .initialize_admitted_position(&mut runtime, actor, session, &decided)
            .await
            .map_err(debug)?;
    }
    let mut admitted = AdmittedSession {
        game_session_id: session,
        world_id: left.world_id,
        channel_id: left.channel_id,
        runtime_actor: Some(actor),
        first_entry: FirstEntryOutcome::Positioned,
        controller: Some(ControllerBinding {
            transport: current.current_transport().ok_or("next transport")?,
            account_id: left.controller.ok_or("left controller")?.account_id,
        }),
        continuity: SessionContinuity {
            selected_capabilities: left.continuity.selected_capabilities,
            ..SessionContinuity::FRESH
        },
        item_fence: Some(item_fence_of(current).ok_or("next item fence")?),
    };
    owner.admit_progression_session(&mut admitted).await;
    deps.initialize_player(owner, actor, session).await;
    owner.admit_quest_session(&admitted).await;
    assert!(owner.track_restored(session, actor, &decided, gameplay));
    Ok((admitted, actor))
}

/// Qualified content of the next release. One more byte in a hash-bound section changes the
/// artifact identity and no decoded fact.
fn next_content(
    world: crate::foundation::WorldId,
) -> TestResult<(
    crate::content::ContentActivationController,
    crate::content::NativeEntryContentPin,
)> {
    let mut input =
        death_ml_loss_composed_fixtures::production_input_with_source("content-1", None)?;
    input.presentation_profiles.bytes.push(b'\n');
    input.presentation_profiles.sha256 = staff_fixtures::sha(&input.presentation_profiles.bytes);
    crate::content::native_gameplay::test_support::try_activate_input(world, &input).map_err(debug)
}

/// Character 101 inside an Instance, through its real admission and activity owner.
struct Activity {
    evidence: house_transfer_fixtures::RecoverySource,
    account: String,
    handoff: ActivityHandoffOwner,
    handoff_id: [u8; 16],
    inside: CurrentCharacterItemFence,
    vitals: Option<LastVitals>,
}

impl Activity {
    async fn enter(
        h: &Harness,
        owner: &ComposedFreshAdmission<'_, '_, '_>,
        served: &ChannelContentPin,
    ) -> TestResult<Self> {
        maintain_ready(&h.root).await?;
        h.seed_appearance_observer().await?;
        let evidence = house_transfer_fixtures::RecoverySource::start(h).await?;
        let admitted = activity_deadline_paging_fixtures::admit_created_member(
            h,
            &evidence.evidence,
            1,
            id(101),
        )
        .await?;
        let store = FreshAdmissionStore::from_root(h.root.clone());
        let source = item_fence_of(store.current_session_at(admitted).await?.0)
            .ok_or("activity source fence")?;
        maintain_ready(&h.root).await?;
        let instance = allocate_ready_instance(h, 88).await?;
        let handoff = ActivityHandoffOwner::new(h.root.clone());
        maintain_ready(&h.root).await?;
        let allocation = handoff
            .ready_allocations(owner.character, &h.node, served.world_id(), None)
            .await?
            .into_iter()
            .find(|row| row.scope == instance)
            .ok_or("ready activity allocation")?;
        let cell = |x, y| LastPositionCell { x, y, floor: 7 };
        let vitals = LastVitals::new(83, 17);
        let position = LastPositionRecord {
            world_id: served.world_id(),
            cell: cell(100, 101),
            coordinate_frame_digest: served.frame_binding_digest(),
            map_revision_digest: served.map_revision_digest(),
            server_artifact_digest: served.server_artifact_digest(),
            vitals,
            rest: Some([2, 300, 4, 5]),
        };
        let request = ActivityEnterRequest {
            handoff_id: id(89),
            command_id: 1,
            initiating_character_id: crate::foundation::CharacterId::decode(
                source.character_id.as_bytes(),
            )
            .map_err(debug)?,
            source_activation_sequence: None,
            activity_key: "oteryn:activity.owner_fixture".into(),
            template_revision: "fixture-template-1".into(),
            content_revision: "content-1".into(),
            destination_scope: instance,
            destination_generation: allocation.generation,
            destination_assignment_source_revision: allocation.source_revision,
            destination_content: ActivityContentPin {
                coordinate_frame_digest: served.frame_binding_digest(),
                map_revision_digest: served.map_revision_digest(),
                server_artifact_digest: served.server_artifact_digest(),
            },
            time_limit_ms: 600_000,
            participants: vec![ActivityParticipant {
                source,
                destination_game_session_id: session_id(160)?,
                destination_transport: Some(transport_ref(160)?),
                selected_capabilities: vec![117],
                source_position: position,
                source_position_write_sequence: 1,
                destination_cell: cell(200, 201),
                exit_position: LastPositionRecord {
                    cell: cell(102, 103),
                    ..position
                },
            }],
        };
        let account = canonical_uuid(&id(100));
        refresh(h, &evidence, &account).await?;
        let entered = handoff.enter(owner.character, &h.node, request).await?;
        assert!(
            matches!(entered, ActivityEnterOutcome::Entered(_)),
            "{entered:?}"
        );
        let inside = item_fence_of(store.current_session_at(session_id(160)?).await?.0)
            .ok_or("activity fence")?;
        assert_eq!(inside.runtime_scope, instance);
        Ok(Self {
            evidence,
            account,
            handoff,
            handoff_id: id(89),
            inside,
            vitals,
        })
    }

    /// The real return to the Channel, then the logout of that player.
    async fn leave(self, h: &Harness, owner: &ComposedFreshAdmission<'_, '_, '_>) -> TestResult {
        maintain_ready(&h.root).await?;
        let placement = self
            .handoff
            .read_return_placement(owner.character, &h.node, self.inside)
            .await?
            .ok_or("activity return placement")?;
        refresh(h, &self.evidence, &self.account).await?;
        let returned = self
            .handoff
            .return_participant(
                owner.character,
                &h.node,
                ActivityReturnRequest {
                    return_id: id(162),
                    handoff_id: self.handoff_id,
                    command_id: None,
                    source: self.inside,
                    destination_game_session_id: session_id(161)?,
                    destination_transport: Some(transport_ref(161)?),
                    destination_generation: placement.destination_generation,
                    reason: ActivityReturnReason::IdleLogout,
                    current_vitals: self.vitals,
                    current_rest: Some([2, 300, 4, 5]),
                },
            )
            .await?;
        assert!(
            matches!(returned, ActivityReturnOutcome::Returned(_)),
            "{returned:?}"
        );
        maintain_ready(&h.root).await?;
        let released = FreshAdmissionStore::from_root(h.root.clone())
            .release_logout_session(session_id(161)?, &self.account, transport_ref(161)?)
            .await?;
        assert!(
            matches!(released, ExpiredLossReleaseV1::Released { .. }),
            "{released:?}"
        );
        Ok(())
    }
}

/// An account's security proof lasts seconds, so it is renewed right before each transfer.
async fn refresh(
    h: &Harness,
    evidence: &house_transfer_fixtures::RecoverySource,
    account: &str,
) -> TestResult {
    maintain_ready(&h.root).await?;
    evidence
        .evidence
        .refresh_account(&h.root, &h.node, account)
        .await
        .map_err(debug)?;
    maintain_ready(&h.root).await
}

async fn open_visit(
    h: &Harness,
    authority: &crate::durability::character_authority::ReconciledCharacterAuthority<'_, '_>,
) -> TestResult<crate::durability::quest_state::grizzly_boss::GrizzlyBossEntry> {
    h.root
        .pending_grizzly_boss_entry(
            authority,
            crate::domain::CharacterId::from_bytes(id(41)).map_err(debug)?,
        )
        .await
        .map_err(debug)?
        .ok_or_else(|| "open Grizzly visit".into())
}

async fn database_now(h: &Harness) -> TestResult<i64> {
    Ok(
        sqlx::query_scalar("SELECT floor(extract(epoch FROM clock_timestamp())*1000)::bigint")
            .fetch_one(&h.pool)
            .await?,
    )
}

async fn rows(h: &Harness) -> TestResult<Rows> {
    let (visit, visitor, activity): (Value, Value, Value) = sqlx::query_as(
        "SELECT
           (SELECT jsonb_agg(to_jsonb(v) ORDER BY to_jsonb(v)::text)
            FROM game_character_grizzly_boss_entries v),
           jsonb_build_object(
             'sessions',(SELECT jsonb_agg(to_jsonb(s) ORDER BY to_jsonb(s)::text)
              FROM game_durability_reconnect_sessions s WHERE s.character_id=c.visitor),
             'position',(SELECT jsonb_agg(to_jsonb(p))
              FROM game_character_last_positions p WHERE p.character_id=c.visitor)),
           jsonb_build_object(
             'sessions',(SELECT jsonb_agg(to_jsonb(s) ORDER BY to_jsonb(s)::text)
              FROM game_durability_reconnect_sessions s WHERE s.character_id=c.participant),
             'position',(SELECT jsonb_agg(to_jsonb(p))
              FROM game_character_last_positions p WHERE p.character_id=c.participant),
             'groups',(SELECT jsonb_agg(to_jsonb(g)) FROM game_activity_handoff_groups g),
             'participants',(SELECT jsonb_agg(to_jsonb(m))
              FROM game_activity_handoff_participants m),
             'entries',(SELECT jsonb_agg(to_jsonb(e)) FROM game_activity_runtime_entries e),
             'placements',(SELECT jsonb_agg(to_jsonb(l))
              FROM game_activity_runtime_placements l),
             'returns',(SELECT jsonb_agg(to_jsonb(r)) FROM game_activity_runtime_returns r))
         FROM (SELECT encode($1,'hex')::uuid AS visitor,encode($2,'hex')::uuid AS participant) c",
    )
    .bind(id(41).as_slice())
    .bind(id(101).as_slice())
    .fetch_one(&h.pool)
    .await?;
    Ok(Rows {
        visit,
        visitor,
        activity,
    })
}
