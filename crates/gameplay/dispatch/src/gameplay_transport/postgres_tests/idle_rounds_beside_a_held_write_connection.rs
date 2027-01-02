//! A periodic round with nothing due ends while another owner has the write connection. What is
//! due still settles.
use super::TestResult;
use super::fixture::{Harness, debug};
use super::two_player_world_fixtures::run_two_players_with_reads;
use crate::durability::observe_passes;
use crate::gameplay_transport::ComposedFreshAdmission;
use crate::gameplay_transport::connection::AdmittedSession;
use std::sync::atomic::Ordering;
use std::time::Duration;

/// A round that waited for the write connection would take longer, or refuse.
const ONE_ROUND: Duration = Duration::from_secs(1);

async fn prove(owner: &ComposedFreshAdmission<'_, '_, '_>) -> TestResult {
    let binding = owner.runtime.lock().await.binding();
    let replaced = owner
        .prove_owner(binding.runtime_scope(), binding.scope_generation())
        .await
        .map_err(debug)?;
    assert!(!replaced);
    Ok(())
}

#[test]
fn an_empty_pvp_sweep_needs_no_writer_and_an_expired_skull_still_ends_postgres() -> TestResult {
    run_two_players_with_reads("idle_pvp_sweep", 1, pvp_sweep)
}

async fn pvp_sweep(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    harness: &Harness,
    [player, _]: [AdmittedSession; 2],
) -> TestResult {
    let held =
        crate::gameplay_transport::fixture_checkout(owner.root.checkout_ready()).map_err(debug)?;
    let (cleaned, passes) = observe_passes(tokio::time::timeout(
        ONE_ROUND,
        owner.drain_source_pvp_expiry(),
    ))
    .await;
    assert_eq!(cleaned?.ok_or("the empty sweep waited")?.skulls, 0);
    assert_eq!(passes, 0);
    drop(held);

    let character = player.item_fence.ok_or("item fence")?.character_id;
    sqlx::query(
        "INSERT INTO game_character_pvp_state (character_id, world_id, skull, skull_until) \
         SELECT character_id, world_id, 1, clock_timestamp() - interval '1 second' \
           FROM game_character_roots WHERE character_id = encode($1,'hex')::uuid",
    )
    .bind(character.as_bytes().as_slice())
    .execute(&harness.pool)
    .await?;
    let (cleaned, passes) = observe_passes(owner.drain_source_pvp_expiry()).await;
    assert_eq!(cleaned.ok_or("the sweep was refused")?.skulls, 1);
    assert!(passes > 0);
    Ok(())
}

#[test]
fn an_empty_altar_poll_needs_no_writer_postgres() -> TestResult {
    run_two_players_with_reads("idle_altar_poll", 1, altar_poll)
}

async fn altar_poll(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    _: &Harness,
    _: [AdmittedSession; 2],
) -> TestResult {
    let held =
        crate::gameplay_transport::fixture_checkout(owner.root.checkout_ready()).map_err(debug)?;
    // With the lane taken too, a poll that asked for it would wait.
    let lane = owner.optional_spell_lane_permit().await.ok_or("the lane")?;
    let (done, passes) = observe_passes(tokio::time::timeout(
        ONE_ROUND,
        owner.drain_elemental_altar_boss_unit(),
    ))
    .await;
    done?;
    assert_eq!(passes, 0);
    drop(lane);
    drop(held);
    Ok(())
}

#[test]
fn an_unchanged_party_needs_no_writer_postgres() -> TestResult {
    run_two_players_with_reads("idle_party_presence", 1, party_presence)
}

async fn party_presence(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    _: &Harness,
    [player, _]: [AdmittedSession; 2],
) -> TestResult {
    let actor = player.runtime_actor.ok_or("actor")?;
    let session = player.game_session_id;
    // The entry may have projected the presence already; from here on it is current.
    // A busy connection leaves it for the next round, as in the node.
    tokio::time::timeout(std::time::Duration::from_secs(30), async {
        while !owner.refresh_source_party_presence(actor, session).await {
            tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        }
    })
    .await?;

    let held =
        crate::gameplay_transport::fixture_checkout(owner.root.checkout_ready()).map_err(debug)?;
    let (projected, passes) = observe_passes(tokio::time::timeout(
        ONE_ROUND,
        owner.refresh_source_party_presence(actor, session),
    ))
    .await;
    assert!(projected?, "the same party waited for the writer");
    assert_eq!(passes, 0);
    drop(held);
    Ok(())
}

#[test]
fn a_quest_round_names_only_players_with_an_expired_lease_postgres() -> TestResult {
    run_two_players_with_reads("idle_quest_timers", 1, quest_timers)
}

async fn quest_timers(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    harness: &Harness,
    [player, peer]: [AdmittedSession; 2],
) -> TestResult {
    let sessions = [player.game_session_id, peer.game_session_id];
    let held =
        crate::gameplay_transport::fixture_checkout(owner.root.checkout_ready()).map_err(debug)?;
    let expired = tokio::time::timeout(
        ONE_ROUND,
        owner
            .root
            .sessions_with_expired_quest_timers(owner.character, &sessions),
    )
    .await?
    .ok_or("the look did not answer")?;
    assert!(expired.is_empty());
    drop(held);

    // One lease that ended a second ago, and one of the other player that still runs.
    let mut tx = harness.pool.begin().await?;
    sqlx::query("SET LOCAL session_replication_role=replica")
        .execute(&mut *tx)
        .await?;
    for (number, player, left) in [(1_u8, player, -1_000_i64), (2, peer, 600_000)] {
        let fence = player.item_fence.ok_or("item fence")?;
        sqlx::query(
            "INSERT INTO game_shared_switch_leases(transaction_id,event_id,recipe,character_id, \
                world_id,channel_id,game_session_id,cause_ordinal,character_lease_generation, \
                connection_generation,ownership_generation,placement,object_revision,context, \
                intent,intent_sha256,occurred_at_unix_ms,expires_at_unix_ms,active_before,active_after) \
             SELECT ('01900000-0000-7000-8000-00000000000'||$1::text)::uuid, \
                ('01900000-0000-7000-8000-00000000001'||$1::text)::uuid, \
                'oteryn:quest-callback/ancient-tombs-thalas-switch',encode($2,'hex')::uuid, \
                encode($3,'hex')::uuid,encode($4,'hex')::uuid,encode($5,'hex')::uuid,1,1,1,1, \
                decode(repeat('00',40),'hex'),0,'{}'::jsonb,'\\x01'::bytea,sha256('\\x01'::bytea), \
                now-60000,now+$6,0,1 \
               FROM (SELECT floor(extract(epoch FROM clock_timestamp())*1000)::bigint AS now) at",
        )
        .bind(number.to_string())
        .bind(fence.character_id.as_bytes().as_slice())
        .bind(player.world_id.as_bytes().as_slice())
        .bind(player.channel_id.as_bytes().as_slice())
        .bind(player.game_session_id.as_bytes().as_slice())
        .bind(left)
        .execute(&mut *tx)
        .await?;
    }
    tx.commit().await?;
    let expired = owner
        .root
        .sessions_with_expired_quest_timers(owner.character, &sessions)
        .await
        .ok_or("the look did not answer")?;
    assert_eq!(
        expired.into_iter().collect::<Vec<_>>(),
        [player.game_session_id]
    );
    Ok(())
}

#[test]
fn plain_equipment_needs_no_writer_and_an_owed_refresh_still_settles_postgres() -> TestResult {
    run_two_players_with_reads("idle_item_clock", 1, item_clock)
}

async fn item_clock(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    _: &Harness,
    [player, peer]: [AdmittedSession; 2],
) -> TestResult {
    let clocks = &owner.states.timed_items;
    prove(owner).await?;
    clocks.next_tick_ms.store(0, Ordering::Relaxed);
    assert!(
        owner.settle_quiet_clocks().await.is_empty(),
        "nothing is known before the first checkpoint"
    );
    let ((), passes) = observe_passes(owner.tick_timed_items()).await;
    assert!(passes > 0, "the first round reads the equipment");
    // The first proof that meets the copy drops it: a write may have come between the two.
    prove(owner).await?;
    clocks.next_tick_ms.store(0, Ordering::Relaxed);
    owner.tick_timed_items().await;
    prove(owner).await?;

    clocks.next_tick_ms.store(0, Ordering::Relaxed);
    let held =
        crate::gameplay_transport::fixture_checkout(owner.root.checkout_ready()).map_err(debug)?;
    let (quiet, passes) =
        observe_passes(tokio::time::timeout(ONE_ROUND, owner.settle_quiet_clocks())).await;
    let quiet = quiet?;
    assert_eq!(passes, 0);
    for session in [player.game_session_id, peer.game_session_id] {
        let copies = &owner.states.owner_copies;
        let worn = copies.worn(session);
        let sessions = clocks.sessions.lock().await;
        let clock = sessions.get(&session);
        let imbuements = clocks.imbuement_clocks();
        let imbuement = imbuements.get(&session);
        assert!(
            quiet.contains(&session),
            "worn {:?} owed {} clock {:?} imbuements {:?}",
            worn.map(|worn| (worn.equipment().items.len(), worn.imbuements().len())),
            copies.owes_worn(session),
            clock.map(|clock| (
                clock.items.len(),
                clock.refresh_equipment,
                clock.equipment_move_refresh_pending,
                clock.listed.is_some()
            )),
            imbuement.map(|clock| (
                clock.pending.is_some(),
                clock.refresh_equipment,
                clock.fallback_worn().map(|worn| worn.len())
            )),
        );
    }
    drop(held);

    // A refresh that is still owed takes the full checkpoint, which settles it.
    clocks
        .sessions
        .lock()
        .await
        .get_mut(&player.game_session_id)
        .ok_or("the clock of the player")?
        .refresh_equipment = true;
    let quiet = owner.settle_quiet_clocks().await;
    assert!(!quiet.contains(&player.game_session_id));
    assert!(quiet.contains(&peer.game_session_id));
    owner.tick_timed_items().await;
    assert!(
        clocks
            .sessions
            .lock()
            .await
            .get(&player.game_session_id)
            .is_some_and(|clock| !clock.refresh_equipment)
    );
    Ok(())
}
