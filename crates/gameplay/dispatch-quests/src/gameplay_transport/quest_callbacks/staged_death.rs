//! A quest death that costs nothing: a body, the usual lines, and the home temple with full life
//! and mana. The committed row is the only durable part.

use crate::foundation::{ExactActorRef, GameSessionId, MovementPositionSnapshot};
use crate::gameplay_transport::host::{QuestHost, QuestOwner};
use crate::map::boot::BundleMap;
use crate::map::floor::{SceneEvacuation, SceneOccupants};
use oteryn_gameplay_dispatch_core::gameplay_transport::quest_callbacks::{local, tile};
use oteryn_gameplay_quests::quest::world_callbacks::Callback;

impl<H: QuestHost> QuestOwner<'_, '_, '_, '_, H> {
    /// Runs once after the step's commit. A player who moved meanwhile keeps the place and still
    /// gets the lines.
    pub async fn staged_death(
        &self,
        map: &BundleMap,
        callback: &Callback,
        actor: ExactActorRef,
        session: GameSessionId,
    ) -> Option<MovementPositionSnapshot> {
        let death = callback.effects.staged_death.as_ref()?;
        let source = callback.selector.native.as_ref()?.position;
        for line in &death.lines {
            self.states.chat.push_quest_feedback(session, line);
        }
        let home = self.host.home_temple(session).await?;
        let (mut runtime, mut states) = self.lock_callback_guards().await;
        let now = self.owner_now().get();
        if states.is_dead(actor)
            || runtime.player_control_facts(actor, session).is_err()
            || runtime.read_actor_position(actor).ok()?.position() != local(source)
        {
            return None;
        }
        let _ = states.apply_health_gain(&runtime, actor, session, u64::MAX);
        let _ = states.apply_mana_gain(&runtime, actor, session, u64::MAX);
        let moves = vec![SceneEvacuation {
            from: local(source),
            players_to: home,
            creatures_to: home,
            occupants: SceneOccupants::Top,
        }];
        if !self.relocate(&mut runtime, &mut states, map, moves) {
            return None;
        }
        map.facts.create_timed_movement_item(
            tile(source),
            death.corpse,
            now.saturating_add(u64::from(death.corpse_ms) * 1_000),
        );
        runtime.read_actor_position(actor).ok()
    }
}
