//! Core part of `gameplay_transport::quest_callbacks::maior`, moved unchanged from `oteryn-gameplay-dispatch`.

use crate::foundation::CarrierError;
use crate::foundation::ChannelRuntimeV1;
use crate::foundation::ExactActorRef;
use crate::foundation::GameSessionId;
use crate::foundation::MovementLocalPosition;
use crate::foundation::RuntimeScopeRefV1;
use crate::foundation::ScopeOwnershipGeneration;
use crate::spell::Vocation;
use oteryn_gameplay_encounters::bosses::phase_controller::gates;
use oteryn_gameplay_quests::quest::make_believe::MAIOR;
use oteryn_gameplay_quests::quest::make_believe::MAIOR_GUARDIAN;

// Crystal 201189f8 castle_33986_32637_6_1530.otbm, centres of the i53823–53831 grids.

#[derive(Debug)]
pub struct Attempt {
    pub boss: ExactActorRef,
    pub scope: (RuntimeScopeRefV1, ScopeOwnershipGeneration),
    pub party: Vec<(ExactActorRef, GameSessionId)>,
    pub scored: Vec<ExactActorRef>,
    pub charges: Charges,
    pub protected: bool,
    next_heal: u64,
}

#[derive(Clone, Debug, Default)]
pub struct Charges {
    shield: u8,
    fire: u8,
    visited: u8,
    window: Option<Window>,
}

#[derive(Clone, Debug)]
pub struct Window {
    floor: usize,
    turns: u8,
    next: u64,
}

impl Attempt {
    pub fn arm(
        runtime: &mut ChannelRuntimeV1,
        actors: &[ExactActorRef],
        party: &[(ExactActorRef, GameSessionId)],
        now: u64,
    ) -> Result<Self, CarrierError> {
        let [boss] = *actors else {
            return Err(CarrierError::PlanConflict);
        };
        if !runtime.matches_live_creature_identity(boss, MAIOR.as_bytes()) {
            return Err(CarrierError::CreatureTargetMismatch);
        }
        gates::protect(runtime, &[boss])?;
        Ok(Self {
            boss,
            scope: runtime.encounter_owner_scope(),
            party: party.to_vec(),
            scored: Vec::new(),
            charges: Charges::default(),
            protected: true,
            next_heal: now,
        })
    }

    pub fn heal_near_guardian(&mut self, runtime: &mut ChannelRuntimeV1, now: u64) {
        if self.next_heal > now {
            return;
        }
        self.next_heal = now.saturating_add(GUARDIAN_RULES.turn_us);
        let Ok(position) = runtime.companion_snapshot(self.boss) else {
            return;
        };
        let boss = position.position;
        if position.health == position.maximum_health
            || !runtime.positioned_melee_census().is_ok_and(|census| {
                census.into_iter().any(|(actor, at, session)| {
                    let at = at.position();
                    session.is_none()
                        && at.floor == boss.floor
                        && at.x.abs_diff(boss.x).max(at.y.abs_diff(boss.y)) <= 1
                        && runtime.matches_live_creature_identity(actor, MAIOR_GUARDIAN.as_bytes())
                        && runtime.native_summon_master(actor) == Some(self.boss)
                })
            })
        {
            return;
        }
        let Ok(maximum) = u64::try_from(position.maximum_health) else {
            return;
        };
        let _ = runtime.commit_source_creature_heal_batch(
            runtime.content_pin().server_artifact_digest(),
            &[(self.boss, MAIOR.to_owned(), maximum, maximum / 10)],
        );
    }
}

impl Charges {
    pub fn guardian_defeated(&mut self, vocation: Vocation) -> bool {
        let before = (self.shield, self.fire);
        match vocation {
            Vocation::Knight | Vocation::EliteKnight | Vocation::Monk | Vocation::ExaltedMonk => {
                self.shield = (self.shield + 1).min(GUARDIAN_RULES.shield_target);
            }
            Vocation::Sorcerer
            | Vocation::MasterSorcerer
            | Vocation::Druid
            | Vocation::ElderDruid
            | Vocation::Paladin
            | Vocation::RoyalPaladin => {
                self.fire = (self.fire + 1).min(GUARDIAN_RULES.fire_target);
            }
            Vocation::None => {}
        }
        before != (self.shield, self.fire)
    }

    pub fn tick(&mut self, party: &[MovementLocalPosition], now: u64) -> bool {
        if self.shield != GUARDIAN_RULES.shield_target || self.fire != GUARDIAN_RULES.fire_target {
            return false;
        }
        if let Some(window) = &mut self.window {
            if !gathered_on(party, window.floor) {
                self.window = None;
                return false;
            }
            if now < window.next {
                return true;
            }
            window.next = now.saturating_add(GUARDIAN_RULES.turn_us);
            window.turns += 1;
            if window.turns < GUARDIAN_RULES.turns_per_floor {
                return true;
            }
            self.visited |= 1 << window.floor;
            self.window = None;
            if self.visited.count_ones() as usize == GUARDIAN_RULES.pad_centres.len() {
                *self = Self::default();
            }
            return false;
        }
        let Some(floor) = (0..GUARDIAN_RULES.pad_centres.len())
            .find(|&floor| self.visited & (1 << floor) == 0 && gathered_on(party, floor))
        else {
            return false;
        };
        self.window = Some(Window {
            floor,
            turns: 0,
            next: now.saturating_add(GUARDIAN_RULES.turn_us),
        });
        true
    }
}

fn gathered_on(party: &[MovementLocalPosition], floor: usize) -> bool {
    let (x, y) = GUARDIAN_RULES.pad_centres[floor];
    !party.is_empty()
        && party.iter().all(|at| {
            at.floor == GUARDIAN_RULES.floor && at.x.abs_diff(x) <= 1 && at.y.abs_diff(y) <= 1
        })
}
#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct GuardianRules {
    shield_target: u8,
    fire_target: u8,
    turns_per_floor: u8,
    turn_us: u64,
    pad_centres: [(i32, i32); 3],
    floor: i16,
}

// Invalid embedded content is a build defect.
#[allow(clippy::expect_used)]
static GUARDIAN_RULES: std::sync::LazyLock<GuardianRules> = std::sync::LazyLock::new(|| {
    serde_json::from_str(include_str!(
        "../../../../../../content/quests/maior-guardians.json"
    ))
    .expect("invalid maior-guardians content")
});

#[test]
fn loads_guardian_rules() {
    assert!(GUARDIAN_RULES.turns_per_floor > 0);
}
