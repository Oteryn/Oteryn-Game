//! A shared kill while the background save is on.
use super::task_board;
use crate::bestiary_postgres_harness::{Harness, TestResult, debug};
use crate::domain::CharacterId;
use crate::durability::channel_batch::{
    ChannelSave, ChannelStore, DurableChannelStore, OpenFailure, SaveOutcome,
};
use crate::durability::experience_gate::ExperienceGate;
use crate::foundation::{
    ExactActorRef, GameSessionId, RuntimeScopeRefV1, ScopeOwnershipGeneration,
};
use crate::gameplay_transport::ComposedFreshAdmission;
use crate::gameplay_transport::channel_journal::RunEnd;
use crate::gameplay_transport::kill_reward::{AppendOutcome, DrainOutcome};
use oteryn_foundation::CancellationToken;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;
use tokio::time::Instant;

/// The first save commits and its answer is lost.
struct LostAnswer<S> {
    store: S,
    /// How often the store said that a save is committed.
    committed: AtomicUsize,
}

impl<S: ChannelStore> ChannelStore for LostAnswer<S> {
    async fn open(
        &self,
        scope: RuntimeScopeRefV1,
        generation: ScopeOwnershipGeneration,
        deadline: Instant,
    ) -> Result<u64, OpenFailure> {
        self.store.open(scope, generation, deadline).await
    }

    async fn save(&self, save: &ChannelSave, deadline: Instant) -> SaveOutcome {
        let outcome = self.store.save(save, deadline).await;
        let saved = matches!(
            outcome,
            SaveOutcome::Saved(_) | SaveOutcome::AlreadySaved(_)
        );
        if saved && self.committed.fetch_add(1, Ordering::AcqRel) == 0 {
            return SaveOutcome::Unknown;
        }
        outcome
    }
}

async fn receipts(h: &Harness) -> TestResult<(i64, i64, i64)> {
    Ok(sqlx::query_as(
        "SELECT (SELECT count(*) FROM game_character_xp_receipts), \
                (SELECT count(*) FROM game_party_kill_xp_receipts), \
                (SELECT count(*) FROM game_character_bestiary_kill_receipts)",
    )
    .fetch_one(&h.pool)
    .await?)
}

/// Settle the queued kill of both `members` from memory, settle it again, and save it with a lost
/// answer. The caller then finds what a kill without the list leaves behind.
pub(super) async fn settle_and_save(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    h: &Harness,
    players: &[(ExactActorRef, GameSessionId)],
    members: [[u8; 16]; 2],
) -> TestResult {
    owner.open_list(true).await.ok_or("one list")?;
    let entry = task_board::capture_pending(owner, players).await?;
    let gate = ExperienceGate::of(owner.holder);
    let drain = async || -> TestResult {
        for (_, session) in players {
            assert_eq!(
                owner.drain_kill_rewards(*session).await,
                DrainOutcome::Drained
            );
            owner.root.maintain_ready_once().await.map_err(debug)?;
        }
        Ok(())
    };
    drain().await?;
    let mut points = Vec::new();
    for bytes in members {
        let member = CharacterId::from_bytes(bytes).map_err(debug)?;
        let point = gate.unsaved_point(member).ok_or("the kill is in memory")?;
        assert!(point.total > 0);
        points.push((member, point));
    }
    assert_eq!(receipts(h).await?, (0, 0, 0));

    // The same death again: it keeps its route, and no transaction pays it beside the list.
    let again = owner.states.attack.lock().await;
    assert_eq!(again.kills().append(entry.clone()), AppendOutcome::Queued);
    drop(again);
    drain().await?;
    let permit = owner.optional_spell_lane_permit().await.ok_or("lane")?;
    assert!(
        owner
            .settle_party_experience(&permit, &entry)
            .await
            .is_err()
    );
    drop(permit);
    for (member, point) in &points {
        assert_eq!(gate.unsaved_point(*member), Some(*point));
    }
    assert_eq!(receipts(h).await?, (0, 0, 0));

    let store = LostAnswer {
        store: DurableChannelStore::new(owner.root, owner.character, owner.holder),
        committed: AtomicUsize::new(0),
    };
    let stop = CancellationToken::new();
    let (end, ()) = tokio::join!(owner.run_list_with(&store, &stop), async {
        let deadline = Instant::now() + Duration::from_secs(20);
        while Instant::now() < deadline
            && points
                .iter()
                .any(|(member, _)| gate.unsaved_point(*member).is_some())
        {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        stop.cancel();
    });
    assert_eq!(end, RunEnd::Saved);
    assert!(store.committed.load(Ordering::Acquire) >= 2, "sent twice");
    assert_eq!(receipts(h).await?, (2, 1, 1), "paid once");
    let credits: i64 = sqlx::query_scalar("SELECT count(*) FROM game_task_board_receipts")
        .fetch_one(&h.pool)
        .await?;
    assert_eq!(credits, 0, "nobody has a board that wants the kill");
    for (member, point) in points {
        assert_eq!(gate.unsaved_point(member), None);
        let stored: (i64, i64) = sqlx::query_as(
            "SELECT level, total_experience FROM game_character_progression_state \
              WHERE character_id = encode($1, 'hex')::uuid",
        )
        .bind(member.as_bytes().as_slice())
        .fetch_one(&h.pool)
        .await?;
        assert_eq!(stored, (i64::from(point.level), point.total));
    }
    Ok(())
}
