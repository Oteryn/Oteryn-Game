//! Two players want one item, and nothing of it is saved. Exactly one of them gets it, and the
//! item exists once, in memory and in the stored rows.
use super::TestResult;
use super::fixture::Harness;
use super::two_player_world_fixtures::{COIN, lay_corpse, run_two_players};
use super::unsaved_play_fixtures::assert_custody;
use crate::durability::channel_batch::{
    ChannelSave, ChannelStore, DurableChannelStore, LastSaves, OpenFailure, SaveOutcome,
    SaveRefusal, SaveRefusalReason, SaveSession,
};
use crate::foundation::{ExactActorRef, RuntimeScopeRefV1, ScopeOwnershipGeneration};
use crate::gameplay_transport::ComposedFreshAdmission;
use crate::gameplay_transport::channel_journal::{Corpses, Ended, RunEnd};
use crate::gameplay_transport::connection::{AdmittedSession, UseCommand};
use crate::gameplay_transport::item_move::{LoopMove, LoopMoveResult, LoopTarget};
use crate::gameplay_transport::item_view::ItemKey;
use crate::gameplay_transport::loop_move::loop_ground;
use oteryn_foundation::CancellationToken;
use oteryn_protocol_oteryn::item_view::WorldTilePosition;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;
use tokio::time::Instant;

const SWORD: &str = "oteryn:item.tibia.i3264";
const SAVED_WITHIN: Duration = Duration::from_secs(20);

#[test]
fn of_two_players_one_gets_the_unsaved_entry_of_a_corpse_postgres() -> TestResult {
    run_two_players("two_loot_one_corpse", loot_one_entry)
}

#[test]
fn an_unsaved_drop_belongs_to_the_player_who_picks_it_up_postgres() -> TestResult {
    run_two_players("two_share_one_drop", async |owner, harness, players| {
        let item = hand_over(owner, harness, players).await?;
        save_and_leave(owner, players).await?;
        assert_eq!(
            carriers(harness, COIN).await?,
            [(item.to_vec(), character(players[1])?)],
            "the same stack, with its new owner"
        );
        assert_eq!(receipts(harness).await?, 2);
        assert_custody(&harness.pool).await
    })
}

#[test]
fn a_refused_drop_takes_its_pickup_back_with_it_postgres() -> TestResult {
    run_two_players("two_share_refused_drop", refused_drop)
}

/// The Character of `player`, as the stored rows name it.
fn character(player: AdmittedSession) -> TestResult<Vec<u8>> {
    let fence = player.item_fence.ok_or("item fence")?;
    Ok(fence.character_id.as_bytes().to_vec())
}

fn command(player: AdmittedSession, command_id: u64) -> UseCommand {
    UseCommand {
        game_session_id: player.game_session_id,
        command_id,
        item_fence: player.item_fence,
    }
}

fn actor(player: AdmittedSession) -> TestResult<ExactActorRef> {
    Ok(player.runtime_actor.ok_or("actor")?)
}

/// Each stored item of this kind that somebody carries, with its Character.
async fn carriers(harness: &Harness, key: &str) -> TestResult<Vec<(Vec<u8>, Vec<u8>)>> {
    Ok(sqlx::query_as(
        "SELECT uuid_send(i.item_instance_id), uuid_send(e.character_id) \
           FROM game_item_instances i JOIN game_item_container_entries e USING (item_instance_id) \
          WHERE i.definition_production_key = $1 AND i.lifecycle = 1",
    )
    .bind(key)
    .fetch_all(&harness.pool)
    .await?)
}

/// How many live items of this kind are stored, wherever they are.
async fn existing(harness: &Harness, key: &str) -> TestResult<i64> {
    Ok(sqlx::query_scalar(
        "SELECT count(*) FROM game_item_instances \
          WHERE definition_production_key = $1 AND lifecycle = 1",
    )
    .bind(key)
    .fetch_one(&harness.pool)
    .await?)
}

/// The stored moves.
async fn receipts(harness: &Harness) -> TestResult<i64> {
    Ok(
        sqlx::query_scalar("SELECT count(*) FROM game_item_loop_move_receipts")
            .fetch_one(&harness.pool)
            .await?,
    )
}

/// Whether memory has `item` in the backpack of `player`.
fn carries(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    player: AdmittedSession,
    item: [u8; 16],
) -> TestResult<bool> {
    let fence = player.item_fence.ok_or("item fence")?;
    let journal = owner.states.journal.get().ok_or("the list is on")?;
    let carried = journal
        .carried(SaveSession::of(&fence))
        .ok_or("memory knows the items")?;
    let backpack = carried.backpack.as_ref().ok_or("backpack")?;
    Ok(backpack
        .entries
        .iter()
        .any(|entry| entry.item.item_instance_id == item))
}

/// Both players leave: what they did is stored before that.
async fn save_and_leave(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    players: [AdmittedSession; 2],
) -> TestResult {
    let [first, second] = players.map(|player| player.item_fence);
    let fences = [first.ok_or("item fence")?, second.ok_or("item fence")?];
    let stop = CancellationToken::new();
    let (end, left) = tokio::join!(owner.run_list_saver(&stop), async {
        let left = owner.leave_list(fences, SAVED_WITHIN).await.is_some();
        stop.cancel();
        left
    });
    assert!(left, "saved before the end of the sessions");
    assert_eq!(end, RunEnd::Saved);
    Ok(())
}

async fn loot_one_entry(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    harness: &Harness,
    players: [AdmittedSession; 2],
) -> TestResult {
    let (corpse, sword) = lay_corpse(owner, harness, players[0], SWORD).await?;
    owner
        .open_list(true)
        .await
        .ok_or("one list for one Channel")?;
    let take = |player: AdmittedSession| {
        let actor = actor(player);
        async move {
            Ok::<_, Box<dyn std::error::Error>>(
                owner
                    .take_corpse_entry_from_memory(
                        actor?,
                        command(player, 1),
                        ItemKey::Instance(corpse),
                        ItemKey::Instance(sword),
                    )
                    .await,
            )
        }
    };
    let (first, second) = tokio::join!(take(players[0]), take(players[1]));
    let taken = [first?, second?];
    let winner = taken
        .iter()
        .position(|taken| *taken == Some(LoopMoveResult::Committed))
        .ok_or("one of them gets it")?;
    let loser = 1 - winner;
    assert_ne!(taken[loser], Some(LoopMoveResult::Committed), "only one");
    assert!(carries(owner, players[winner], sword)?);
    assert_eq!(
        take(players[loser]).await?,
        None,
        "it is gone for the other one"
    );
    assert!(
        owner
            .states
            .corpse_write(Corpses::These(&[corpse]))
            .is_none(),
        "no transaction takes from the stored corpse beside the unsaved loot"
    );
    assert!(
        carriers(harness, SWORD).await?.is_empty(),
        "a process that ends now leaves it in the corpse"
    );
    assert_custody(&harness.pool).await?;

    save_and_leave(owner, players).await?;
    assert_eq!(
        carriers(harness, SWORD).await?,
        [(sword.to_vec(), character(players[winner])?)]
    );
    assert_eq!(existing(harness, SWORD).await?, 1);
    let left: i64 = sqlx::query_scalar("SELECT count(*) FROM game_item_corpse_container_entries")
        .fetch_one(&harness.pool)
        .await?;
    assert_eq!(left, 0, "the corpse is empty");
    assert_custody(&harness.pool).await
}

/// The first player drops the stack and the second one picks it up, before any save. The answer
/// is the stack.
async fn hand_over(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    harness: &Harness,
    [giver, taker]: [AdmittedSession; 2],
) -> TestResult<[u8; 16]> {
    let before = carriers(harness, COIN).await?;
    let [(item, _)] = before.as_slice() else {
        return Err("one carried stack".into());
    };
    let item: [u8; 16] = item.as_slice().try_into()?;
    let step = |target| LoopMove {
        item: ItemKey::Instance(item),
        count: None,
        target,
        slot: None,
    };
    owner
        .open_list(true)
        .await
        .ok_or("one list for one Channel")?;
    // A drop needs a Ground that somebody has read. The view of a real player reads it.
    let base = owner
        .bundle_map()
        .ok_or("bundle map")?
        .overlay
        .base()
        .clone();
    let index = owner
        .active_generation
        .and_then(|active| active.native_gameplay())
        .and_then(|native| native.item_index());
    loop_ground(owner, &base, index.map(|index| &**index))
        .await
        .ok_or("the Ground")?;
    let field = LoopTarget::Ground(WorldTilePosition {
        x: 7,
        y: 0,
        floor: -7,
    });
    let dropped = owner
        .move_carried_from_memory(actor(giver)?, command(giver, 1), step(field))
        .await;
    assert_eq!(dropped, Some(LoopMoveResult::Committed));
    let picked = owner
        .move_carried_from_memory(
            actor(taker)?,
            command(taker, 1),
            step(LoopTarget::MainBackpack),
        )
        .await;
    assert_eq!(picked, Some(LoopMoveResult::Committed));
    let again = owner
        .move_carried_from_memory(
            actor(giver)?,
            command(giver, 2),
            step(LoopTarget::MainBackpack),
        )
        .await;
    assert_ne!(
        again,
        Some(LoopMoveResult::Committed),
        "the first player cannot take it as well"
    );
    assert!(!carries(owner, giver, item)?);
    assert!(carries(owner, taker, item)?);
    assert_eq!(receipts(harness).await?, 0);
    assert_eq!(carriers(harness, COIN).await?, before);
    Ok(item)
}

/// Refuses every save with an item that is put on the Ground.
struct RefusesDrops<S> {
    store: S,
    refused: AtomicUsize,
}

impl<S: ChannelStore> ChannelStore for RefusesDrops<S> {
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
        if let Some(drop) = save.items.iter().find(|item| item.ground.is_some()) {
            self.refused.fetch_add(1, Ordering::AcqRel);
            return SaveOutcome::Refused(SaveRefusal {
                characters: vec![drop.session.character],
                item: Some(drop.id),
                reason: SaveRefusalReason::ItemChanged,
            });
        }
        self.store.save(save, deadline).await
    }
}

/// The drop cannot be saved, so the pickup is worth nothing either. Both sessions load again, and
/// the stack is where the stored rows have it: once, with the first player.
async fn refused_drop(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    harness: &Harness,
    players: [AdmittedSession; 2],
) -> TestResult {
    let item = hand_over(owner, harness, players).await?;
    let journal = owner.states.journal.get().ok_or("the list is on")?;
    let mut sessions = Vec::new();
    for player in players {
        sessions.push(SaveSession::of(&player.item_fence.ok_or("item fence")?));
    }
    let store = RefusesDrops {
        store: DurableChannelStore::new(owner.root, owner.character, owner.holder),
        refused: AtomicUsize::new(0),
    };
    let stop = CancellationToken::new();
    let over = || {
        sessions
            .iter()
            .all(|session| journal.ending(*session) == Some(Ended::Over))
    };
    let (_, ended) = tokio::join!(owner.run_list_with(&store, &stop), async {
        let deadline = Instant::now() + SAVED_WITHIN;
        while Instant::now() < deadline && !over() {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        stop.cancel();
        over()
    });
    assert!(store.refused.load(Ordering::Acquire) > 0);
    assert!(ended, "both of them load again");
    assert_eq!(receipts(harness).await?, 0);
    assert_eq!(
        carriers(harness, COIN).await?,
        [(item.to_vec(), character(players[0])?)]
    );
    assert_eq!(existing(harness, COIN).await?, 1);
    assert_custody(&harness.pool).await
}
