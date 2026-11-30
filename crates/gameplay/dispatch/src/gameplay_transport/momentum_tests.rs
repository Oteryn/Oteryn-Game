use super::*;
use crate::gameplay_transport::actor_spell::ChannelSpellStates;
use crate::gameplay_transport::attack::momentum::seeded_roll;
use crate::spell::{Vocation, cast::CharacterCastFacts};
use std::cell::Cell;

const INTERVAL: u64 = Duration::from_secs(2).as_micros() as u64;
const FULL_CHANCE: i64 = 100_000;
const CHANCE: i64 = FULL_CHANCE / 2;
const TOTAL_CHANCE: i64 = CHANCE + 2_000;

struct Fixture {
    owner: Owner,
    spells: ChannelSpellStates,
    roll_count: Cell<u32>,
}

impl Fixture {
    fn new() -> Self {
        let owner = owner();
        let mut spells = ChannelSpellStates::default();
        spells
            .initialize(
                &owner.runtime,
                owner.player,
                owner.session,
                CharacterCastFacts {
                    vocation: Vocation::EliteKnight,
                    level: 500,
                    magic_level: 10,
                    max_health: 1_000,
                    max_mana: 500,
                    max_soul: 100,
                },
                (0, 0),
                at(T0),
            )
            .expect("playable spell actor");
        let state = spells
            .get_mut(&owner.runtime, owner.player, owner.session)
            .expect("live spell state");
        state
            .apply_owner_promotion_transition(true, true, Some(u64::MAX))
            .expect("current Premium and promotion");
        let mut effects =
            oteryn_gameplay_progression::wheel_effects::WheelRuntimeEffects::default();
        effects
            .sockets
            .gem_values_milli
            .insert(("momentum_chance".into(), String::new()), CHANCE);
        state.install_wheel_effects(effects);
        state.install_equipped_offence(
            oteryn_gameplay_combat_rules::resolution::equipped_offence::EquippedOffence {
                helmet_tier: 1,
                ..Default::default()
            },
        );
        let end = at(T0 + 4 * INTERVAL);
        state.cooldowns.spells.insert("spell".into(), end);
        state
            .cooldowns
            .spells
            .insert("short".into(), at(T0 + INTERVAL + 1));
        for group in ["attack", "focus", "runtime:stairhop"] {
            state.cooldowns.groups.insert(group.into(), end);
        }
        Self {
            owner,
            spells,
            roll_count: Cell::new(0),
        }
    }

    fn hit(&mut self, now: u64) {
        let owner = &mut self.owner;
        owner
            .attack
            .record_hit_taken(&owner.runtime, owner.player, owner.session, at(now));
    }

    fn tick(&mut self, now: u64, root: &GameplayDecisionRoot) -> bool {
        let owner = &mut self.owner;
        let in_fight = owner
            .attack
            .combat_state(owner.player, owner.session, at(now))
            .in_fight;
        if let Some(trial) = owner.attack.prepare_momentum(
            &owner.runtime,
            &self.spells,
            (owner.player, owner.session),
            at(now),
            true,
            |tick| {
                self.roll_count.set(self.roll_count.get() + 1);
                seeded_roll(root, owner.player, tick)
            },
        ) {
            owner.attack.commit_momentum(
                &owner.runtime,
                &mut self.spells,
                (owner.player, owner.session),
                at(now),
                trial,
            );
        }
        in_fight
    }

    fn cooldowns(&self) -> &crate::spell::Cooldowns {
        let owner = &self.owner;
        &self
            .spells
            .get(&owner.runtime, owner.player, owner.session)
            .expect("live spell state")
            .cooldowns
    }

    fn winning_seed(&self, tick: u64, next_loses: bool) -> GameplayDecisionRoot {
        let actor = self.owner.player;
        (u8::MIN..=u8::MAX)
            .map(|seed| GameplayDecisionRoot::from_bytes([seed; 32]))
            .find(|root| {
                seeded_roll(root, actor, tick).is_some_and(|roll| roll < TOTAL_CHANCE)
                    && (!next_loses
                        || seeded_roll(root, actor, tick + INTERVAL)
                            .is_some_and(|roll| roll >= TOTAL_CHANCE))
            })
            .expect("fixture has a matching deterministic seed")
    }
}

#[test]
fn momentum_proc_cuts_cooldowns_every_two_seconds() {
    let mut f = Fixture::new();
    let due = T0 + INTERVAL;
    let root = f.winning_seed(due, true);
    let end = T0 + 4 * INTERVAL;
    f.hit(T0);
    assert!(f.tick(T0, &root));
    assert!(f.tick(due - 1, &root));
    assert_eq!(f.roll_count.get(), 0);
    assert_eq!(f.cooldowns().spell_ready_at("spell"), Some(at(end)));

    assert!(f.tick(due, &root));
    assert_eq!(
        f.cooldowns().spell_ready_at("spell"),
        Some(at(end - INTERVAL))
    );
    assert_eq!(f.cooldowns().spell_ready_at("short"), Some(at(due)));
    assert_eq!(
        f.cooldowns().group_ready_at("focus"),
        Some(at(end - INTERVAL))
    );
    assert_eq!(f.cooldowns().group_ready_at("attack"), Some(at(end)));
    assert_eq!(
        f.cooldowns().group_ready_at("runtime:stairhop"),
        Some(at(end))
    );

    assert!(f.tick(due, &root));
    assert_eq!(f.roll_count.get(), 1);
    assert!(f.tick(due + INTERVAL, &root));
    assert_eq!(f.roll_count.get(), 2);
    assert_eq!(
        f.cooldowns().spell_ready_at("spell"),
        Some(at(end - INTERVAL))
    );
}

#[test]
fn momentum_does_not_roll_outside_battle() {
    let mut f = Fixture::new();
    let due = T0 + 2 * INTERVAL;
    let root = f.winning_seed(due, false);
    let before = f.cooldowns().clone();
    assert!(!f.tick(T0, &root));
    assert!(!f.tick(T0 + INTERVAL, &root));
    assert_eq!(f.roll_count.get(), 0);
    assert_eq!(f.cooldowns(), &before);

    f.hit(T0 + INTERVAL);
    assert!(f.tick(T0 + INTERVAL, &root));
    assert_eq!(f.roll_count.get(), 0);
    assert!(f.tick(due, &root));
    assert_eq!(
        f.roll_count.get(),
        1,
        "the same actor rolls once the battle timer is due"
    );
}
