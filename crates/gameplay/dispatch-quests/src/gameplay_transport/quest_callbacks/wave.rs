//! Wave admission and projection run in the ordinary serialized World callback turn.

use crate::content::ReferenceResistanceKind;
use crate::foundation::owner_timer::SemanticTimeMicros;
use crate::foundation::{ChannelRuntimeV1, ExactActorRef, GameSessionId, MovementLocalPosition};
use oteryn_gameplay_dispatch_core::gameplay_transport::actor_spell::ChannelSpellStates;
use oteryn_gameplay_dispatch_core::gameplay_transport::quest_callbacks::native;
use oteryn_gameplay_quests::quest::world_callbacks;
use oteryn_gameplay_quests::quest::world_callbacks::Position;

#[derive(Default)]
pub struct PreparedWave<'a> {
    pub monsters: Vec<(&'a str, i64, MovementLocalPosition)>,
    pub damage: Option<u32>,
}

pub fn contains(wave: &world_callbacks::Wave, position: MovementLocalPosition) -> bool {
    native(position).is_some_and(|at| {
        wave.contains(Position {
            x: at.x,
            y: at.y,
            floor: at.floor,
        })
    })
}

impl PreparedWave<'_> {
    pub fn hit(
        &self,
        runtime: &ChannelRuntimeV1,
        states: &mut ChannelSpellStates,
        actor: ExactActorRef,
        session: GameSessionId,
        now: SemanticTimeMicros,
    ) {
        let Some(raw) = self.damage else {
            return;
        };
        let damage = states
            .get(runtime, actor, session)
            .and_then(|state| state.equipped_element_protection(ReferenceResistanceKind::Earth))
            .and_then(|protection| {
                oteryn_gameplay_items::equipment_effects::apply_protection(
                    i64::from(raw),
                    protection,
                )
            })
            .and_then(|damage| u32::try_from(damage).ok())
            .unwrap_or(raw);
        let _ = states.apply_creature_damage_kind(
            runtime,
            actor,
            session,
            damage,
            crate::player_lethal::PlayerHitKind::Earth,
            now,
            oteryn_protocol_oteryn::analyser::AnalyserDamageSource::None,
        );
    }
}
