//! M51 reset after an actual departure. Crystal201189f
//! movements_arena_pit.lua:14-20; lib/quests/svargrond_arena.lua:259-287.

use crate::durability::arena_match as durable;
use crate::durability::arena_match::MatchTransition;
use crate::foundation::GameSessionId;
use crate::gameplay_transport::host::{QuestHost, QuestOwner};
use oteryn_gameplay_dispatch_core::gameplay_transport::arena_match::LiveMatch;
use oteryn_protocol_oteryn::arena as wire;
use oteryn_protocol_oteryn::arena::{ArenaAction as A, ArenaDisposition as D};

impl<H: QuestHost> QuestOwner<'_, '_, '_, '_, H> {
    pub async fn settle_arena_departure(
        &self,
        session: GameSessionId,
        live: &LiveMatch,
    ) -> Option<()> {
        let (entered, cause) = {
            let runtime = self.runtime.lock().await;
            runtime.owner_fence().ok()?;
            if runtime
                .player_control_facts(live.actor, session)
                .ok()?
                .control_loss
                .is_some()
                || self
                    .states
                    .spell_states
                    .try_lock()
                    .ok()?
                    .is_dead(live.actor)
            {
                return None;
            }
            let entered = runtime.read_actor_position(live.actor).ok()?;
            let cause = durable::NativeArenaDeparture::new(
                live.actor,
                session,
                entered,
                self.reset_epoch,
                live.state.run,
                live.state.pit,
            )?;
            (entered, cause)
        };
        if !matches!(
            self.host.drain_kill_rewards(session).await,
            oteryn_gameplay_dispatch_core::gameplay_transport::kill_reward::DrainOutcome::Drained
        ) {
            return None;
        }
        let fence = self.current_quest_fence(session).await.ok()??;
        let origin = durable::NativeArenaOrigin::Departure(cause);
        let read = self
            .root
            .read_arena_native_origin(self.character, self.holder, fence, &origin)
            .await
            .ok()?;
        let permit = self.host.optional_spell_lane_permit().await?;
        let mut fence = self.current_quest_fence(session).await.ok()??;
        let mut slot = self.revision_sequencer.acquire(fence.character_id).await;
        fence.expected_character_revision = slot.cursor(self.root, self.character).await.ok()?;
        {
            let runtime = self.runtime.lock().await;
            if !self.arena_poll_current(&runtime, live.actor, fence)
                || runtime.read_actor_position(live.actor) != Ok(entered)
                || runtime
                    .player_control_facts(live.actor, session)
                    .ok()?
                    .control_loss
                    .is_some()
                || self
                    .states
                    .spell_states
                    .try_lock()
                    .ok()?
                    .is_dead(live.actor)
            {
                return None;
            }
        }
        if read.dead {
            return None;
        }
        if read.replay.is_some() || read.state != live.state {
            // Reconcile a lost reset acknowledgement from the committed state.
            if read.state.rank == 0
                && self
                    .root
                    .arena_projection_current(self.character, self.holder, fence, &read.state)
                    .await
                    .ok()?
            {
                return self
                    .restore_arena_projection(
                        live.actor,
                        session,
                        &read.state,
                        read.now_ms,
                        &permit,
                        fence,
                    )
                    .await;
            }
            return None;
        }
        let after = read.state.idle();
        let command = origin.command();
        let bytes = slot
            .commit_arena_match(
                self.root,
                self.character,
                self.holder,
                fence,
                MatchTransition {
                    native_origin: Some(origin),
                    cause: (command).into(),
                    payload: wire::encode_match_request(A::Leave).ok()?,
                    before: read.state,
                    after: after.clone(),
                    disposition: D::Applied,
                    victory: None,
                    change: None,
                    achievement: None,
                },
            )
            .await
            .ok()?;
        if wire::decode_match_result(&bytes).ok()?.disposition != D::Applied {
            return None;
        }
        self.restore_arena_projection(live.actor, session, &after, read.now_ms, &permit, fence)
            .await?;
        let _ = self
            .root
            .acknowledge_arena_relocation(self.character, self.holder, fence, &after)
            .await;
        Some(())
    }
}
