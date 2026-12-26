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

const SHIELD_TARGET: u8 = 20;

const FIRE_TARGET: u8 = 30;

const TURNS_PER_FLOOR: u8 = 8;

const TURN_US: u64 = 2_000_000;

// Crystal 201189f8 castle_33986_32637_6_1530.otbm, centres of the i53823–53831 grids.
const PAD_CENTRES: [(i32, i32); 3] = [(33735, 32690), (33751, 32690), (33743, 32696)];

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
        self.next_heal = now.saturating_add(TURN_US);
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
                self.shield = (self.shield + 1).min(SHIELD_TARGET);
            }
            Vocation::Sorcerer
            | Vocation::MasterSorcerer
            | Vocation::Druid
            | Vocation::ElderDruid
            | Vocation::Paladin
            | Vocation::RoyalPaladin => {
                self.fire = (self.fire + 1).min(FIRE_TARGET);
            }
            Vocation::None => {}
        }
        before != (self.shield, self.fire)
    }

    pub fn tick(&mut self, party: &[MovementLocalPosition], now: u64) -> bool {
        if self.shield != SHIELD_TARGET || self.fire != FIRE_TARGET {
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
            window.next = now.saturating_add(TURN_US);
            window.turns += 1;
            if window.turns < TURNS_PER_FLOOR {
                return true;
            }
            self.visited |= 1 << window.floor;
            self.window = None;
            if self.visited.count_ones() as usize == PAD_CENTRES.len() {
                *self = Self::default();
            }
            return false;
        }
        let Some(floor) = (0..PAD_CENTRES.len())
            .find(|&floor| self.visited & (1 << floor) == 0 && gathered_on(party, floor))
        else {
            return false;
        };
        self.window = Some(Window {
            floor,
            turns: 0,
            next: now.saturating_add(TURN_US),
        });
        true
    }
}

fn gathered_on(party: &[MovementLocalPosition], floor: usize) -> bool {
    let (x, y) = PAD_CENTRES[floor];
    !party.is_empty()
        && party
            .iter()
            .all(|at| at.floor == 15 && at.x.abs_diff(x) <= 1 && at.y.abs_diff(y) <= 1)
}
