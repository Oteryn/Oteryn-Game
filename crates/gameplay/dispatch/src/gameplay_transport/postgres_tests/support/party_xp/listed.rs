//! A shared kill while the background save is on.
use super::super::unsaved_play_fixtures::{assert_custody, restart};
use super::task_board;
use crate::bestiary_postgres_harness::{Harness, TestResult, debug};
use crate::domain::CharacterId;
use crate::durability::channel_batch::{
    ChannelSave, ChannelStore, DurableChannelStore, ExperiencePoint, LastSaves, OpenFailure,
    SaveOutcome,
};
use crate::durability::experience_gate::ExperienceGate;
use crate::durability::fresh_admission::FreshAdmissionStore;
use crate::foundation::{
    ExactActorRef, GameSessionId, RuntimeScopeRefV1, ScopeOwnershipGeneration,
};
use crate::gameplay_transport::channel_journal::RunEnd;
use crate::gameplay_transport::kill_reward::{AppendOutcome, DrainOutcome, PendingKillSettlement};
use crate::gameplay_transport::{ComposedFreshAdmission, item_fence_of};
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
    fn streams(&self) -> usize {
        self.store.streams()
    }

    async fn open(
        &self,
        scope: RuntimeScopeRefV1,
        generation: ScopeOwnershipGeneration,
        deadline: Instant,
    ) -> Result<LastSaves, OpenFailure> {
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

/// How the play goes on after the shared kill.
#[derive(Clone, Copy)]
pub(super) enum End {
    /// The first save commits and its answer is lost.
    LostAnswer,
    /// The process ends before the save, and the same kill comes again after the restart.
    Crashed,
    /// Both players leave with the kill unsaved.
    Left,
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

/// Level and total of a member, and the kills in the Bestiary, as the stored rows have them.
async fn stored(h: &Harness, member: CharacterId) -> TestResult<(i64, i64, i64)> {
    Ok(sqlx::query_as(
        "SELECT s.level, s.total_experience, \
                (SELECT coalesce(sum(b.kill_count),0)::bigint \
                   FROM game_character_bestiary_progress b WHERE b.character_id = s.character_id) \
           FROM game_character_progression_state s \
          WHERE s.character_id = encode($1, 'hex')::uuid",
    )
    .bind(member.as_bytes().as_slice())
    .fetch_one(&h.pool)
    .await?)
}

/// What `points` promise is stored now, once.
async fn assert_paid_once(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    h: &Harness,
    points: &[(CharacterId, ExperiencePoint)],
) -> TestResult {
    assert_eq!(receipts(h).await?, (2, 1, 1), "paid once");
    let credits: i64 = sqlx::query_scalar("SELECT count(*) FROM game_task_board_receipts")
        .fetch_one(&h.pool)
        .await?;
    assert_eq!(credits, 0, "nobody has a board that wants the kill");
    let mut bestiary = 0;
    for (member, point) in points {
        assert_eq!(
            ExperienceGate::of(owner.holder).unsaved_point(*member),
            None
        );
        let (level, total, kills) = stored(h, *member).await?;
        assert_eq!((level, total), (i64::from(point.level), point.total));
        bestiary += kills;
    }
    assert_eq!(bestiary, 1, "one kill for the one who has the credit");
    assert_custody(&h.pool).await
}

/// Settle what is queued for the players.
async fn drain(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    players: &[(ExactActorRef, GameSessionId)],
) -> TestResult {
    for (_, session) in players {
        assert_eq!(
            owner.drain_kill_rewards(*session).await,
            DrainOutcome::Drained
        );
        owner.root.maintain_ready_once().await.map_err(debug)?;
    }
    Ok(())
}

async fn queue_again(owner: &ComposedFreshAdmission<'_, '_, '_>, entry: PendingKillSettlement) {
    let attack = owner.states.attack.lock().await;
    assert_eq!(attack.kills().append(entry), AppendOutcome::Queued);
}

/// What memory says of the members now.
fn unsaved_points(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    members: [[u8; 16]; 2],
) -> TestResult<Vec<(CharacterId, ExperiencePoint)>> {
    let gate = ExperienceGate::of(owner.holder);
    let mut points = Vec::new();
    for bytes in members {
        let member = CharacterId::from_bytes(bytes).map_err(debug)?;
        let point = gate.unsaved_point(member).ok_or("the kill is in memory")?;
        assert!(point.total > 0);
        points.push((member, point));
    }
    Ok(points)
}

/// Settle the queued kill of both `members` from memory, and go on with `end`. The caller then
/// finds what a kill without the list leaves behind.
pub(super) async fn settle_and_save(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    h: &Harness,
    players: &[(ExactActorRef, GameSessionId)],
    members: [[u8; 16]; 2],
    end: End,
) -> TestResult {
    owner.open_list(true).await.ok_or("one list")?;
    let entry = task_board::capture_pending(owner, players).await?;
    let mut before = Vec::new();
    for bytes in members {
        let member = CharacterId::from_bytes(bytes).map_err(debug)?;
        before.push((member, stored(h, member).await?));
    }
    drain(owner, players).await?;
    let points = unsaved_points(owner, members)?;
    assert_eq!(receipts(h).await?, (0, 0, 0));
    match end {
        End::LostAnswer => {
            repeat_keeps_its_route(owner, h, players, (&entry, &points)).await?;
            save_with_lost_answer(owner, &points).await?;
        }
        End::Crashed => {
            restart(owner).await?;
            for (member, old) in &before {
                assert_eq!(
                    ExperienceGate::of(owner.holder).unsaved_point(*member),
                    None
                );
                assert_eq!(stored(h, *member).await?, *old, "nothing of it is stored");
            }
            assert_eq!(receipts(h).await?, (0, 0, 0));
            assert_custody(&h.pool).await?;

            queue_again(owner, entry.unsettled()).await;
            drain(owner, players).await?;
            assert_eq!(
                unsaved_points(owner, members)?,
                points,
                "the same experience again"
            );
            save_and_leave(owner, players).await?;
        }
        End::Left => save_and_leave(owner, players).await?,
    }
    assert_paid_once(owner, h, &points).await
}

/// The same death again: it keeps its route, and no transaction pays it beside the list.
async fn repeat_keeps_its_route(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    h: &Harness,
    players: &[(ExactActorRef, GameSessionId)],
    (entry, points): (&PendingKillSettlement, &[(CharacterId, ExperiencePoint)]),
) -> TestResult {
    queue_again(owner, entry.clone()).await;
    drain(owner, players).await?;
    let permit = owner.optional_spell_lane_permit().await.ok_or("lane")?;
    assert!(owner.settle_party_experience(&permit, entry).await.is_err());
    drop(permit);
    let gate = ExperienceGate::of(owner.holder);
    for (member, point) in points {
        assert_eq!(gate.unsaved_point(*member), Some(*point));
    }
    assert_eq!(receipts(h).await?, (0, 0, 0));
    Ok(())
}

async fn save_with_lost_answer(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    points: &[(CharacterId, ExperiencePoint)],
) -> TestResult {
    let gate = ExperienceGate::of(owner.holder);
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
    Ok(())
}

/// Both players leave: their unsaved entries are stored before that.
async fn save_and_leave(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    players: &[(ExactActorRef, GameSessionId)],
) -> TestResult {
    let sessions = FreshAdmissionStore::from_root(owner.root.clone());
    let mut fences = Vec::new();
    for (_, session) in players {
        let (current, _) = sessions.current_session_at(*session).await?;
        fences.push(item_fence_of(current).ok_or("the fence of a member")?);
    }
    let [first, second] = fences.as_slice() else {
        return Err("two members".into());
    };
    let stop = CancellationToken::new();
    let (end, left) = tokio::join!(owner.run_list_saver(&stop), async {
        let left = owner
            .leave_list([*first, *second], Duration::from_secs(20))
            .await
            .is_some();
        stop.cancel();
        left
    });
    assert!(left, "saved before the end of the sessions");
    assert_eq!(end, RunEnd::Saved);
    Ok(())
}
