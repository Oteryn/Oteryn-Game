//! The three battles after Phosphorus retreats remain part of the same owned visit.
use super::*;
use crate::content::NativeEntryMovementCells;

#[derive(Debug, Clone, Copy, Eq, PartialEq)]
pub(super) enum Battle {
    Maior,
    Mimar,
    Phosphorus,
}

impl Battle {
    pub(super) const fn index(self) -> usize {
        match self {
            Self::Maior => 0,
            Self::Mimar => 1,
            Self::Phosphorus => 2,
        }
    }

    pub(super) fn from_passage(callback: &str) -> Option<Self> {
        match callback {
            name if name == TRIAL_RULES.retreat => Some(Self::Maior),
            name if name == AFTER_REMATCH[0] => Some(Self::Mimar),
            name if name == AFTER_REMATCH[1] => Some(Self::Phosphorus),
            _ => None,
        }
    }

    fn creature(self) -> &'static str {
        match self {
            Self::Maior => TRIAL_RULES.maior_domus_final,
            Self::Mimar => TRIAL_RULES.mimar_haffar_final,
            Self::Phosphorus => TRIAL_RULES.phosphorus_final,
        }
    }

    fn center(self) -> MovementLocalPosition {
        let (x, y) = match self {
            Self::Maior => TRIAL_RULES.maior_center,
            Self::Mimar => TRIAL_RULES.mimar_center,
            Self::Phosphorus => TRIAL_RULES.final_center,
        };
        MovementLocalPosition {
            x,
            y,
            floor: TRIAL_RULES.hall_floor,
        }
    }

    pub(super) fn admits(self, at: MovementLocalPosition) -> bool {
        let (x1, x2, y1, y2) = match self {
            Self::Maior => TRIAL_RULES.maior_bounds,
            Self::Mimar => TRIAL_RULES.mimar_bounds,
            Self::Phosphorus => TRIAL_RULES.final_bounds,
        };
        at.floor == TRIAL_RULES.hall_floor && (x1..=x2).contains(&at.x) && (y1..=y2).contains(&at.y)
    }
}

#[derive(Debug)]
pub(super) struct Rematch {
    pub(super) battle: Battle,
    pub(super) actor: Option<ExactActorRef>,
    pub(super) defeated: bool,
}

impl Rematch {
    pub(super) const fn new(battle: Battle) -> Self {
        Self {
            battle,
            actor: None,
            defeated: false,
        }
    }

    pub(super) fn spawn(
        &mut self,
        runtime: &mut ChannelRuntimeV1,
        map: &BundleMap,
        cells: &NativeEntryMovementCells,
        difficulty: Option<([u8; 16], u8)>,
    ) -> bool {
        if self.actor.is_some() || self.defeated {
            return false;
        }
        let center = self.battle.center();
        let Some(at) = [(0, 0), (1, 0), (0, 1), (-1, 0), (0, -1)]
            .into_iter()
            .map(|(dx, dy)| MovementLocalPosition {
                x: center.x + dx,
                y: center.y + dy,
                ..center
            })
            .find(|at| super::walkable(runtime, map, cells, *at))
        else {
            return false;
        };
        let creature = self.battle.creature();
        let Ok(health) = runtime.companion_policy(creature).map(|p| p.maximum_health) else {
            return false;
        };
        let Ok(actors) = runtime.commit_quest_creature_spawn(&[(creature, health, at)]) else {
            return false;
        };
        let Some(actor) = actors.first().copied() else {
            return false;
        };
        if runtime
            .apply_phosphorus_difficulty(actor, difficulty)
            .is_err()
        {
            let _ = runtime.remove_encounter_actor(actor);
            return false;
        }
        self.actor = Some(actor);
        true
    }

    pub(super) fn note_death(
        &mut self,
        runtime: &mut ChannelRuntimeV1,
        actor: ExactActorRef,
    ) -> bool {
        if self.actor != Some(actor) || self.defeated {
            return false;
        }
        let Ok(snapshot) = runtime.companion_snapshot_including_dead(actor) else {
            return false;
        };
        if snapshot.state.policy.definition_key != self.battle.creature()
            || !self.battle.admits(snapshot.position)
            || runtime
                .borrow_combat_death()
                .committed_lethal_receipt(actor)
                .is_err()
        {
            return false;
        }
        self.defeated = true;
        true
    }
}
