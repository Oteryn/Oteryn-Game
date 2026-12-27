//! What a settled kill leaves behind while the background save is on.
use super::super::{
    TestResult,
    fixture::{Harness, debug, id},
    full_world_support::relogin_as,
    unsaved_play_fixtures::assert_custody,
};
use super::{corpse_receipts, xp_receipts};
use crate::domain::CharacterId;
use crate::durability::experience_gate::ExperienceGate;
use crate::durability::fresh_admission::{ExpiredLossReleaseV1, FreshAdmissionStore};
use crate::foundation::{ExactActorRef, GameSessionId};
use crate::gameplay_transport::analytics_spool::{
    AnalyticsSpool, AnalyticsSpoolDrain, StreamScope,
};
use crate::gameplay_transport::channel_journal::{Corpses, RunEnd};
use crate::gameplay_transport::connection::{AdmittedSession, FreshAdmissionAuthority, UseCommand};
use crate::gameplay_transport::item_view::ItemKey;
use crate::gameplay_transport::world_spatial::{ChannelEntity, VisibleKind};
use crate::gameplay_transport::{
    CastFactsLoad, ComposedFreshAdmission, WriteState, canonical_uuid, load_character_cast_facts,
    observe_parking, with_command_write,
};
use oteryn_foundation::CancellationToken;
use oteryn_protocol_oteryn::world_object::{MapUseTarget, UseDisposition, UseIntent, UseTarget};
use std::collections::BTreeMap;
use std::num::NonZeroU64;
use std::sync::Arc;
use std::time::Duration;

/// How the play of the killer goes on after the kill.
#[derive(Clone, Copy)]
pub(super) enum End {
    /// The saver has the time that it needs.
    Saved,
    /// The process ends before the save.
    Crashed,
    /// The player leaves with the kill unsaved.
    Left,
    /// A tool is used on the corpse while the store is too slow to save it.
    Used,
}

/// Turn the statistics on. The returned end is where the publisher takes them.
pub(super) fn count_statistics(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
) -> TestResult<AnalyticsSpoolDrain> {
    let (spool, drain) = AnalyticsSpool::bounded(StreamScope {
        world_id: owner.world_id,
        channel_id: owner.channel_id,
        node_id: owner.holder.fact().node_id(),
    })
    .ok_or("the stream")?;
    owner.analytics_spool = Some(Arc::new(spool));
    Ok(drain)
}

/// The kill counts once, and so does every unit of its loot, which nobody has touched.
pub(super) fn assert_counted(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    drain: &AnalyticsSpoolDrain,
    creature: &str,
) -> TestResult {
    let journal = owner.states.journal.get().ok_or("the list is on")?;
    let mut lying = BTreeMap::<String, u64>::new();
    for corpse in journal.held_corpses() {
        for entry in &corpse.copy.entries {
            *lying
                .entry(entry.item.definition.production_key.clone())
                .or_default() += u64::from(entry.item.quantity);
        }
    }
    assert!(!lying.is_empty(), "the Rat has loot");
    let (mut kills, mut dropped) = (0, BTreeMap::<String, u64>::new());
    for event in drain.closed_minutes(true) {
        let event = serde_json::to_value(event)?;
        assert!(event["actor"].is_null() && event["session"].is_null());
        assert_eq!(event["payload"]["creature_key"], creature);
        let count = event["payload"]["count"].as_u64().ok_or("the count")?;
        if event["kind"] == "CREATURE_KILL_AGG" {
            kills += count;
        } else {
            let item = event["payload"]["item_key"].as_str().ok_or("the item")?;
            *dropped.entry(item.into()).or_default() += count;
        }
    }
    assert_eq!(kills, 1);
    assert_eq!(dropped, lying);
    Ok(())
}

/// The kills of this race that are paid, and the count that the player sees in the Bestiary.
async fn stored_bestiary(harness: &Harness) -> TestResult<(i64, i64)> {
    Ok(sqlx::query_as(
        "SELECT (SELECT count(*) FROM game_character_bestiary_kill_receipts), \
                (SELECT coalesce(sum(kill_count),0)::bigint FROM game_character_bestiary_progress)",
    )
    .fetch_one(&harness.pool)
    .await?)
}

/// The player logs in again, and finds the kill once.
async fn relogin_sees_it_once(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    harness: &Harness,
    admitted: AdmittedSession,
    (killer, experience): (CharacterId, i64),
) -> TestResult {
    let store = FreshAdmissionStore::from_root(harness.root.clone());
    let current = store.current_session(admitted.game_session_id).await?;
    let released = store
        .release_logout_session(
            admitted.game_session_id,
            &canonical_uuid(&id(40)),
            current.current_transport().ok_or("the transport")?,
        )
        .await?;
    assert!(matches!(released, ExpiredLossReleaseV1::Released { .. }));
    let next = relogin_as(harness, id(41), id(40), id(111)).await?;
    assert_ne!(next, admitted.game_session_id);
    let (CastFactsLoad::Ready { facts, .. } | CastFactsLoad::NoVocation { facts, .. }) =
        load_character_cast_facts(owner.root, owner.character, killer).await
    else {
        return Err("the facts of the login".into());
    };
    assert_eq!(facts.level, 1);
    assert_eq!(stored_experience(harness).await?, experience);
    assert_eq!(xp_receipts(harness).await?, 1);
    assert_eq!(stored_bestiary(harness).await?, (1, 1));
    Ok(())
}

/// The stored experience of the killer, who has a progression row since the login.
async fn stored_experience(harness: &Harness) -> TestResult<i64> {
    Ok(
        sqlx::query_scalar("SELECT total_experience FROM game_character_progression_state")
            .fetch_one(&harness.pool)
            .await?,
    )
}

fn hex(id: [u8; 16]) -> String {
    id.iter().map(|byte| format!("{byte:02x}")).collect()
}

/// The bodies in the frame of `actor`.
pub(super) async fn bodies(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    actor: ExactActorRef,
) -> TestResult<Vec<ChannelEntity>> {
    let frame = owner
        .observe_channel_entities(actor)
        .await
        .ok_or("the frame of the killer")?;
    Ok(frame
        .entities
        .into_iter()
        .filter(|entity| matches!(entity.kind, VisibleKind::Corpse { .. }))
        .collect())
}

/// The kill is settled. Its `experience` counts in memory, and nothing of it is stored until the
/// save, which stores exactly that. Without a save the whole kill is lost.
pub(super) async fn qualify(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    harness: &Harness,
    body: (ExactActorRef, Vec<ChannelEntity>),
    experience: i64,
    admitted: AdmittedSession,
    end: End,
) -> TestResult {
    let fence = admitted.item_fence.ok_or("the fence of the killer")?;
    let killer = CharacterId::from_bytes(*fence.character_id.as_bytes()).map_err(debug)?;
    let gate = ExperienceGate::of(owner.holder);
    let point = gate.unsaved_point(killer).ok_or("experience in memory")?;
    assert_eq!(point.total, experience);
    assert_eq!(xp_receipts(harness).await?, 0);
    assert_eq!(stored_experience(harness).await?, 0);
    assert_eq!(stored_bestiary(harness).await?, (0, 0));
    match end {
        End::Saved => {
            corpse_is_saved_as_shown(owner, harness, body, admitted.game_session_id).await?;
        }
        End::Crashed => {
            assert_eq!(corpse_receipts(harness).await?, 0);
            return assert_custody(&harness.pool).await;
        }
        End::Used => {
            return tool_waits_for_the_corpse(owner, harness, body.0, admitted).await;
        }
        End::Left => {
            let journal = owner.states.journal.get().ok_or("the list is on")?;
            let corpse = journal.held_corpses().first().map(|made| made.copy.corpse);
            let corpse = corpse.ok_or("the corpse in memory")?;
            let stop = CancellationToken::new();
            let (end, left) = tokio::join!(owner.run_list_saver(&stop), async {
                let left = owner.leave_list([fence], Duration::from_secs(20)).await;
                let at_the_end = stored_experience(harness).await;
                stop.cancel();
                left.is_some().then_some(at_the_end)
            });
            assert_eq!(
                left.ok_or("saved before the end of the session")??,
                experience
            );
            assert_eq!(end, RunEnd::Saved);
            // The body lies there for the others, with a row that they can loot from.
            assert!(journal.corpses_in_memory().is_empty());
            assert_eq!(corpse_receipts(harness).await?, 1);
            owner.drain_due_corpses().await;
            let runtime = owner.runtime.lock().await;
            assert!(runtime.has_corpse_item_binding(corpse));
            assert_eq!(runtime.visible_corpses().len(), 1);
        }
    }
    assert_eq!(xp_receipts(harness).await?, 1);
    assert_eq!(stored_experience(harness).await?, experience);
    assert_eq!(gate.unsaved_point(killer), None);
    assert_eq!(gate.point(killer), Some(point));
    assert_eq!(stored_bestiary(harness).await?, (1, 1));
    if matches!(end, End::Left) {
        relogin_sees_it_once(owner, harness, admitted, (killer, experience)).await?;
    }
    assert_custody(&harness.pool).await
}

/// Nobody saves here, so the wait for the first save of the corpse runs out. The use gives way and
/// is tried again; it is not refused for good.
async fn tool_waits_for_the_corpse(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    harness: &Harness,
    actor: ExactActorRef,
    admitted: AdmittedSession,
) -> TestResult {
    let journal = owner.states.journal.get().ok_or("the list is on")?;
    let corpse = journal.held_corpses().first().map(|made| made.copy.corpse);
    let corpse = corpse.ok_or("the corpse in memory")?;
    let attempt = owner.use_quest_tool(
        actor,
        UseCommand {
            game_session_id: admitted.game_session_id,
            command_id: 1,
            item_fence: admitted.item_fence,
        },
        UseIntent {
            target: UseTarget::Item(NonZeroU64::MIN),
            use_with: None,
            use_with_map_item: Some(MapUseTarget::Item(NonZeroU64::MIN)),
            use_with_position: None,
        },
        None,
        Some(ItemKey::Instance(corpse)),
        None,
    );
    let attempt = crate::durability::track_holder_use(attempt);
    let attempt = with_command_write(WriteState::not_issued(), attempt);
    let ((outcome, written), busy) = observe_parking(attempt).await;
    let outcome = outcome.map_err(|()| "USE")?.ok_or("the quest tool owner")?;
    assert_eq!(outcome.disposition, UseDisposition::Rejected);
    assert!(written.is_not_issued());
    assert!(busy.is_some(), "the attempt is repeated");
    assert_eq!(corpse_receipts(harness).await?, 0);
    assert_custody(&harness.pool).await
}

/// `dead` is what `actor` saw between the death and its settle: the body, and after the settle
/// the same one. The kill is settled and its corpse lies there, and nothing of it is stored. A
/// decay pass, which finds no row for it, leaves it. No save takes it while nobody touches it.
/// Then somebody does, and the saver stores exactly the corpse that was shown, with the time of
/// the death.
async fn corpse_is_saved_as_shown(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    harness: &Harness,
    (actor, dead): (ExactActorRef, Vec<ChannelEntity>),
    killer: GameSessionId,
) -> TestResult {
    assert_eq!(dead.len(), 1, "the body lies there at once");
    assert_eq!(bodies(owner, actor).await?, dead, "it can be opened now");
    let journal = owner.states.journal.get().ok_or("the list is on")?;
    let made = journal.held_corpses();
    assert_eq!(made.len(), 1, "one kill, one corpse, in memory alone");
    assert!(journal.unsaved_corpses().is_empty());
    let made = made.first().ok_or("the corpse")?;
    let corpse = made.copy.corpse;
    assert!(!made.copy.entries.is_empty(), "the Rat has loot");
    assert_eq!(corpse_receipts(harness).await?, 0);
    let reserved: i64 = sqlx::query_scalar("SELECT count(*) FROM game_item_mint_reservations")
        .fetch_one(&harness.pool)
        .await?;
    assert_eq!(reserved, 0);
    let shown = async || {
        let runtime = owner.runtime.lock().await;
        runtime.has_corpse_item_binding(corpse) && runtime.visible_corpses().len() == 1
    };
    assert!(shown().await, "everybody sees it");
    owner.drain_due_corpses().await;
    assert!(shown().await, "it is only not saved yet");

    let stop = CancellationToken::new();
    let deadline = tokio::time::Instant::now() + Duration::from_secs(20);
    let killer = journal.session_of(killer).ok_or("the killer")?;
    let (end, saved) = tokio::join!(owner.run_list_saver(&stop), async {
        let kill = journal.items_saved(&[killer], &[], deadline).await;
        let untouched = corpse_receipts(harness).await;
        let corpse = journal
            .loot_saved(Corpses::These(&[corpse]), deadline)
            .await;
        stop.cancel();
        (kill, untouched, corpse)
    });
    let (kill, untouched, saved) = saved;
    assert!(kill, "the kill is saved");
    assert_eq!(untouched?, 0, "nobody has touched the corpse yet");
    assert!(saved, "the corpse is saved");
    assert_eq!(end, RunEnd::Saved);
    assert!(journal.corpses_in_memory().is_empty());
    let from_the_death: bool = sqlx::query_scalar(
        "SELECT shown_from_memory AND materialized_at = occurred_at \
           FROM game_item_mint_receipts WHERE loot_purpose_key = 'CORPSE_MATERIALIZATION'",
    )
    .fetch_one(&harness.pool)
    .await?;
    assert!(from_the_death, "its time does not begin again");
    assert_eq!(corpse_receipts(harness).await?, 1);
    let stored: Vec<(String, String, String, i64)> = sqlx::query_as(
        "SELECT replace(e.parent_item_instance_id::text,'-',''), \
                replace(e.item_instance_id::text,'-',''), i.definition_production_key, i.quantity \
           FROM game_item_corpse_container_entries e JOIN game_item_instances i \
             USING (item_instance_id) ORDER BY e.placement_ordinal",
    )
    .fetch_all(&harness.pool)
    .await?;
    let copy: Vec<_> = made
        .copy
        .entries
        .iter()
        .map(|entry| {
            let item = &entry.item;
            (
                hex(corpse),
                hex(item.item_instance_id),
                item.definition.production_key.clone(),
                i64::from(item.quantity),
            )
        })
        .collect();
    assert_eq!(stored, copy);
    owner.drain_due_corpses().await;
    assert!(shown().await, "now by its row");
    Ok(())
}
