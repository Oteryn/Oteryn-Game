use super::fixture::{Harness, debug};

use super::{AdmittedSession, ComposedFreshAdmission, TestResult};

use crate::durability::character_authority::ReconciledCharacterAuthority;

pub(super) async fn exercise(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    h: &Harness,
    authority: &ReconciledCharacterAuthority<'_, '_>,
) -> TestResult {
    let [peter] =
        super::classic_quests_fixtures::install(owner, admitted, ["oteryn:npc.peter"]).await?;
    let fence = owner
        .current_quest_fence(admitted.game_session_id)
        .await
        .map_err(|()| "fence")?
        .ok_or("fence")?;
    let before = owner
        .root
        .read_character_quest_state(authority, fence.character_id)
        .await
        .map_err(debug)?;
    let revision: String = sqlx::query_scalar("SELECT character_revision::text FROM game_character_roots WHERE character_id=encode($1,'hex')::uuid")
        .bind(fence.character_id.as_bytes().as_slice()).fetch_one(&h.pool).await?;
    let paid: i64 = sqlx::query_scalar("SELECT count(*) FROM game_newhaven_travel_receipts")
        .fetch_one(&h.pool)
        .await?;
    super::classic_quests_fixtures::talk(owner, admitted, peter, 5399, "hi").await?;
    let actor = admitted.runtime_actor.ok_or("actor")?;
    let session = admitted.game_session_id;
    use crate::gameplay_transport::session_ingress::{CommandAction, SessionCommandStream};
    let ingress = &owner.states.command_ingress;
    ingress.admit(session);
    let mut lost = *admitted;
    let mut stream = SessionCommandStream::open(Some(ingress), &lost).ok_or("Peter ingress")?;
    let original = lost.continuity.next_command_id;
    assert!(matches!(
        stream
            .begin(
                original,
                lost.continuity.connection_generation,
                lost.continuity.server_sequence,
                false
            )
            .map_err(debug)?,
        CommandAction::Execute
    ));
    let interrupted = crate::gameplay_transport::connection::UseCommand {
        game_session_id: session,
        command_id: original,
        item_fence: Some(fence.item_fence()),
    };
    owner.clock_origin -= std::time::Duration::from_secs(2);
    super::npc_paid_travel_fixtures::drop_held_travel(
        owner,
        actor,
        interrupted,
        oteryn_protocol_oteryn::npc_service::NpcTalkIntent {
            npc_actor: peter,
            text: "factory".into(),
        },
    )
    .await?;
    lost.continuity.next_command_id = stream.next_command_id();
    drop(stream);
    {
        let mut runtime = owner.runtime.lock().await;
        let source = runtime.read_actor_position(actor).map_err(debug)?;
        let origin = source.position();
        let stepped = runtime
            .borrow_movement_position()
            .commit_cardinal(
                source,
                crate::foundation::MovementLocalPosition {
                    x: origin.x + 1,
                    ..origin
                },
            )
            .map_err(debug)?;
        runtime
            .borrow_movement_position()
            .commit_cardinal(stepped, origin)
            .map_err(debug)?;
    }
    assert!(
        owner
            .reconcile_spells_before_control_loss(actor, session)
            .await
    );
    // Mirror the owner state that follows a recorded loss so the test can
    // drive the reconnect check, then reuse this actor below.
    let mark = crate::foundation::ControlLossMark {
        epoch: 1,
        grace_deadline: i64::MAX,
    };
    owner
        .runtime
        .lock()
        .await
        .record_control_loss(actor, session, mark)
        .map_err(debug)?;
    owner
        .states
        .insert_lost(lost)
        .map_err(|()| "lost Peter session")?;
    assert!(
        owner.prepare_quest_npc_resume(&lost).await,
        "aborted departure must allow reconnect"
    );
    ingress
        .recover_trade_continuity(&mut lost)
        .ok_or("Peter continuity")?;
    assert!(ingress.resumable(&lost));
    assert!(
        !owner
            .states
            .newhaven_travel
            .holds
            .lock()
            .map_err(|_| "travel holds")?
            .contains_key(&session),
        "known quest teleport abort must release its invocation"
    );
    owner
        .runtime
        .lock()
        .await
        .restore_control(actor, session, mark.epoch)
        .map_err(debug)?;
    owner.states.remove_lost_if(session, |_| true);
    ingress.forget(session);
    super::classic_quests_fixtures::talk(owner, admitted, peter, 5401, "factory").await?;
    let placed = owner
        .runtime
        .lock()
        .await
        .read_actor_position(actor)
        .map_err(debug)?;
    assert_eq!(
        (
            placed.position().x,
            placed.position().y,
            placed.position().floor
        ),
        (32859, 31302, 7)
    );
    assert!(!owner.states.newhaven_travel.held(admitted.game_session_id));
    assert_eq!(
        sqlx::query_scalar::<_, i64>("SELECT count(*) FROM game_character_pending_arrivals")
            .fetch_one(&h.pool)
            .await?,
        0
    );
    assert_eq!(
        sqlx::query_scalar::<_, i64>("SELECT count(*) FROM game_quest_npc_teleport_receipts")
            .fetch_one(&h.pool)
            .await?,
        1
    );
    assert_eq!(
        sqlx::query_scalar::<_, i64>("SELECT count(*) FROM game_newhaven_travel_receipts")
            .fetch_one(&h.pool)
            .await?,
        paid
    );
    assert_eq!(sqlx::query_scalar::<_,String>("SELECT character_revision::text FROM game_character_roots WHERE character_id=encode($1,'hex')::uuid").bind(fence.character_id.as_bytes().as_slice()).fetch_one(&h.pool).await?,revision);
    let after = owner
        .root
        .read_character_quest_state(authority, fence.character_id)
        .await
        .map_err(debug)?;
    assert_eq!(after.tracks(), before.tracks());
    assert_eq!(after.states(), before.states());
    super::classic_quests_fixtures::talk(owner, admitted, peter, 5401, "factory").await?;
    let replayed = owner
        .runtime
        .lock()
        .await
        .read_actor_position(actor)
        .map_err(debug)?;
    assert_eq!(
        replayed.revision(),
        placed.revision(),
        "replay never places twice"
    );
    assert_eq!(
        sqlx::query_scalar::<_, i64>("SELECT count(*) FROM game_quest_npc_teleport_receipts")
            .fetch_one(&h.pool)
            .await?,
        1
    );
    Ok(())
}
