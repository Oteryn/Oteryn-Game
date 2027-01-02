//! SKILL-TRAIN-1 (SKILLS-0 §2, §3.4): a player's melee swing at a creature trains the swing's
//! skill (`WeaponMelee::getSkillType`, `Weapon::useFist`) and a creature hit the player blocks
//! trains shielding (`Player::onBlockHit`), by the `hit_training` rules. Tries that reach a level
//! wake the live training checkpoint worker.

use crate::foundation::{ChannelRuntimeV1, ExactActorRef, GameSessionId};
use crate::gameplay_transport::host::{CombatHost, CombatOwner};
use crate::spell::mana_training::CompiledTrainingFormula;
use oteryn_gameplay_combat_rules::resolution::{MeleeSkill, SwingWeapon};
use oteryn_gameplay_dispatch_core::gameplay_transport::actor_spell::ChannelSpellStates;
use oteryn_gameplay_dispatch_core::gameplay_transport::item_craft::FishingTry;
use oteryn_gameplay_foundation::scheduled_events::{NEUTRAL_RATE, current_rates, scale_gain};
use oteryn_gameplay_progression::hit_training::{
    FISHING_TRIES_PER_USE, HitBlock, HitTrainingCounters, SkillFamily,
};
use std::sync::atomic::Ordering;

/// The players whose banked tries reach a level in this owner pass.
pub type TrainingDue = Vec<(ExactActorRef, GameSessionId)>;

/// The owned skill a swing with `weapon` trains: fists train fist fighting.
pub const fn swing_family(weapon: SwingWeapon) -> SkillFamily {
    match weapon {
        SwingWeapon::Fists
        | SwingWeapon::Melee {
            skill: MeleeSkill::Fist,
            ..
        } => SkillFamily::Fist,
        SwingWeapon::Melee {
            skill: MeleeSkill::Club,
            ..
        } => SkillFamily::Club,
        SwingWeapon::Melee {
            skill: MeleeSkill::Sword,
            ..
        } => SkillFamily::Sword,
        SwingWeapon::Melee {
            skill: MeleeSkill::Axe,
            ..
        } => SkillFamily::Axe,
    }
}

/// How the creature's defence and armor met a swing (`Creature::blockHit`): a hit they leave
/// nothing of is blocked, any damage left is unblocked. Defence and armor blocks train alike.
pub const fn swing_block(magnitude: i64) -> HitBlock {
    if magnitude <= 0 {
        HitBlock::Armor
    } else {
        HitBlock::Unblocked
    }
}

/// Train `family` of `actor` by `rule` at `now` (micros). A player without owned training, a
/// missing formula or a stale clock trains nothing; tries that reach a level push the player to
/// `due`.
#[allow(clippy::too_many_arguments)]
pub fn train_hit(
    states: &mut ChannelSpellStates,
    runtime: &ChannelRuntimeV1,
    formula: Option<&CompiledTrainingFormula>,
    actor: ExactActorRef,
    session: GameSessionId,
    family: SkillFamily,
    now: u64,
    rule: impl FnOnce(&mut HitTrainingCounters) -> u64,
    due: &mut TrainingDue,
) {
    if runtime.is_tibiadrome(actor) {
        return;
    }
    let Some(formula) = formula else {
        return;
    };
    let Some(state) = states.get_mut(runtime, actor, session) else {
        return;
    };
    let rate = if family == SkillFamily::Fishing {
        NEUTRAL_RATE
    } else {
        current_rates().skill
    };
    let Ok(trained) = state.train_skill(family, now, formula, |hits| scale_gain(rule(hits), rate))
    else {
        return;
    };
    if trained.checkpoint_due && !due.contains(&(actor, session)) {
        due.push((actor, session));
    }
}

#[cfg(any(test, feature = "test-support"))]
tokio::task_local! {
    pub static FISHING_CREDIT_ATTEMPTS: std::cell::Cell<u32>;
}

impl<H: CombatHost> CombatOwner<'_, '_, '_, '_, H> {
    pub async fn credit_fishing_try(
        &self,
        actor: ExactActorRef,
        session: crate::foundation::GameSessionId,
        attempt: &FishingTry,
    ) {
        let Some(native) = self
            .active_generation
            .and_then(|generation| generation.native_gameplay())
        else {
            return;
        };
        let mut due = Vec::new();
        {
            let runtime = self.runtime.lock().await;
            let mut states = self.states.spell_states.lock().await;
            if attempt.credited.swap(true, Ordering::Relaxed) {
                return;
            }
            #[cfg(any(test, feature = "test-support"))]
            let _ = FISHING_CREDIT_ATTEMPTS.try_with(|count| count.set(count.get() + 1));
            train_hit(
                &mut states,
                &runtime,
                native.training_formula(),
                actor,
                session,
                SkillFamily::Fishing,
                attempt.at.max(self.host.owner_now().get()),
                |_| FISHING_TRIES_PER_USE,
                &mut due,
            );
        }
        self.save_trained_levels(due).await;
    }

    pub async fn save_trained_levels(&self, due: TrainingDue) {
        if !due.is_empty() {
            self.states.training_checkpoint_due.notify_one();
        }
    }
}
