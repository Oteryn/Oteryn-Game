//! The shared Timira run owns room gates and chest claims for its enrolled party.
use super::{
    ActorKind, Callback, Trigger,
    timira_chest::{self, Room},
};
use crate::quest::{QuestComparison, QuestEffectKind, QuestTransition};

pub const QUEST: &str = "oteryn:quest.within_the_tides_quest";
pub const STORY: &str = "oteryn:quest-progress/authored/within-the-tides/story";
const LEVER: &str = "oteryn:quest-callback/authored-within-the-tides/timira-lever";
const PREFIX: &str = "oteryn:quest-callback/authored-within-the-tides/";
const PROGRESS: &str = "oteryn:quest-progress/authored/within-the-tides/";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Operation {
    Bucket,
    Charge(Room),
    Claim(Room),
    Passage(Room),
    Exit,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Route {
    Shared(Operation),
    SoloOpens,
}

pub fn route(callback: &Callback) -> Option<Route> {
    if callback.quest != QUEST || !callback.requires_world_admission {
        return None;
    }
    if let Some(room) = timira_chest::room(callback) {
        return Some(Route::Shared(Operation::Claim(room)));
    }
    let key = callback.key.strip_prefix(PREFIX)?;
    let action = match (callback.trigger, key) {
        (
            Trigger::Use,
            "timira-shore-sparkles"
            | "timira-shore-dirty"
            | "timira-shore-empty"
            | "timira-sparkling-water-1722"
            | "timira-sparkling-water-1723",
        ) => Operation::Bucket,
        (Trigger::Use, "timira-shattered-water") => Operation::Charge(Room::Water),
        (Trigger::Use, "timira-corrupted-water") => Operation::Charge(Room::Corruption),
        (Trigger::Use, "timira-shattered-water-open" | "timira-corrupted-water-open") => {
            return Some(Route::SoloOpens);
        }
        (Trigger::StepIn, "timira-corruption-room") => Operation::Passage(Room::Water),
        (Trigger::StepIn, "timira-fight") => Operation::Passage(Room::Corruption),
        (Trigger::StepIn, "timira-first-exit" | "timira-second-exit" | "timira-boss-exit") => {
            Operation::Exit
        }
        _ => return None,
    };
    Some(Route::Shared(action))
}

pub fn shared_track(key: &str) -> bool {
    matches!(
        key.strip_prefix(PROGRESS),
        Some(
            "timira-water"
                | "timira-corruption"
                | "timira-water-chest"
                | "timira-corruption-chest"
                | "timira-room"
        )
    )
}

/// The World owner admits the shared gates. The Character owner still checks the
/// story, selected bucket and the player's charge clock under the durable fence.
pub fn shared_transition(
    callback: &Callback,
    transition: &QuestTransition,
) -> Option<QuestTransition> {
    let Route::Shared(operation) = route(callback)? else {
        return None;
    };
    let mut transition = transition.clone();
    for effect in transition
        .effects
        .iter_mut()
        .filter(|eff| shared_track(&eff.track))
    {
        effect.from = QuestComparison::Any;
        if matches!(operation, Operation::Charge(_)) {
            effect.effect = QuestEffectKind::Add(0);
        }
    }
    Some(transition)
}

pub fn native_lever(callback: &Callback) -> bool {
    let Some(row) = super::witness::TIDES.get(LEVER) else {
        return false;
    };
    let Some(expected) = row.effects.encounter.as_ref() else {
        return false;
    };
    callback.key == LEVER
        && callback.quest == QUEST
        && callback.trigger == Trigger::Use
        && callback.actor_kind == ActorKind::Player
        && callback.has_personal_state()
        && !callback.reversible
        && !callback.opening_only
        && callback.lever.is_none()
        && callback.item_on_target.is_none()
        && callback.offerings.is_empty()
        && callback.requires_world_admission
        && callback.selector.native == row.selector.native
        && callback
            .effects
            .encounter
            .as_ref()
            .is_some_and(|encounter| {
                encounter.minimum_level == expected.minimum_level
                    && encounter.phase.is_none()
                    && encounter.timing.is_none()
                    && encounter.return_after_ms == expected.return_after_ms
                    && encounter
                        .monsters
                        .iter()
                        .map(|m| &m.creature)
                        .eq(expected.monsters.iter().map(|m| &m.creature))
                    && encounter.players == expected.players
            })
}
