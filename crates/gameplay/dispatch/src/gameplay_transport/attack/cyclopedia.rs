//! P12c: capture the same equipment and live skills that the production combat path consumes.
//! No observation authorizes combat. Failure to refresh this read model never fails a swing.

#[path = "cyclopedia_augments.rs"]
mod augments;
#[cfg(test)]
use super::momentum::amplification_ppm;
use super::*;
use crate::durability::cyclopedia_character::combat::CombatSnapshotReceipt;
#[cfg(test)]
use crate::spell::cast::PlayerSpellState;
#[cfg(test)]
use oteryn_gameplay_combat_rules::resolution::equipped_offence::EquippedOffence;
#[cfg(test)]
use oteryn_gameplay_combat_rules::resolution::player_defence::player_defence_bounds;
#[cfg(test)]
use oteryn_gameplay_dispatch_combat::gameplay_transport::attack::cyclopedia::{
    Observation, lock_combat_observation,
};
#[cfg(test)]
use oteryn_gameplay_dispatch_combat::gameplay_transport::attack::cyclopedia::{
    attack_skill, attack_totals, element_id, onslaught_ppm,
};
#[cfg(test)]
use oteryn_gameplay_progression::wheel_effects::{BattleInstinctBonuses, WheelRuntimeEffects};
#[cfg(test)]
use oteryn_protocol_oteryn::cyclopedia_character::CharacterTab;
#[cfg(test)]
use oteryn_protocol_oteryn::cyclopedia_character::combat::{CombatStat as Stat, CombatStats};
#[cfg(test)]
use tokio::sync::Mutex;

impl ComposedFreshAdmission<'_, '_, '_> {
    pub(in crate::gameplay_transport) async fn refresh_cyclopedia_combat(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
        expected_fence: Option<crate::durability::item_transfer::CurrentCharacterItemFence>,
    ) -> Result<CombatSnapshotReceipt, ()> {
        self.combat()
            .refresh_cyclopedia_combat(actor, session, expected_fence)
            .await
    }
}

#[cfg(all(test, not(oteryn_pg_shard_secondary)))]
#[path = "cyclopedia_tests.rs"]
mod tests;
