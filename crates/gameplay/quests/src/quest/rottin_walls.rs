//! Crystal hammer.lua:13-20,64-101. Bind the six broken walls on the retained map.
use super::mechanic_tables::{self, List};
use super::world_callbacks::{
    Callback, CallbackEffectSet, ItemOnTarget, NativeSelector, Position, Selector, Storage, Trigger,
};
use serde::Deserialize;
use std::sync::LazyLock;

super::const_facts::facts!(include_str!("../../../../../content/quests/rottin-repair.json"),
    prefix: Key,
    quest: Key,
    reset_after_ms: u32,
    use_range: u8,
    minimum: i64,
    maximum: i64,
    before_hammer_maximum: i64,
    increment: i64,
    hammer: Key,
    count: u16,
    success: Key,
    failure: Key,
    source: Key,
);

pub const PREFIX: &str = DATA.prefix;
pub const QUEST: &str = DATA.quest;

/// One broken wall and the appearance that a repair gives it.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Wall {
    action: u16,
    position: Position,
    ordinal: u8,
    appearance: u16,
    repaired: u16,
}

/// Admit only the published hammer bindings to the carried-tool route.
pub fn accepts(callback: &Callback) -> bool {
    static BINDINGS: LazyLock<Vec<Callback>> = LazyLock::new(callbacks);
    callback.key.starts_with(PREFIX) && BINDINGS.contains(callback)
}

pub(crate) fn callbacks() -> Vec<Callback> {
    mechanic_tables::get()
        .rottin_walls
        .iter()
        .map(|wall| {
            let Wall {
                action,
                position,
                ordinal,
                appearance,
                repaired,
            } = *wall;
            let mut effects = CallbackEffectSet::default();
            effects.transform = Some(repaired);
            effects.reset_after_ms = Some(DATA.reset_after_ms);
            Callback {
                step_requirements: None,
                key: format!("{PREFIX}{action}"),
                quest: QUEST.into(),
                trigger: Trigger::Use,
                selector: Selector {
                    target_definition: None,
                    native: Some(NativeSelector {
                        position,
                        ordinal,
                        appearance,
                    }),
                    position: Some(position),
                    action: Some(action),
                    appearance: Some(appearance),
                    position_aliases: Vec::new(),
                    ordinal: None,
                    unique: None,
                },
                use_range: DATA.use_range,
                requires_world_admission: true,
                storage: vec![Storage {
                    track: super::classic_talk::ROTTIN_WALLCOUNT.into(),
                    minimum: DATA.minimum,
                    maximum: DATA.maximum,
                    set: DATA.increment,
                    increment: true,
                    preserve: false,
                    at_least: false,
                    read_only: false,
                    set_if: None,
                    add: None,
                }],
                item_on_target: Some(ItemOnTarget {
                    source_fluid_subtype: None,
                    item: DATA.hammer.into(),
                    alternatives: Vec::new(),
                    count: DATA.count,
                    replacement: None,
                    target_replacement: None,
                    target_remove: false,
                    reusable: true,
                    on_step: false,
                    selected_instance: true,
                    ingredients: Vec::new(),
                }),
                effects,
                success_message: Some(DATA.success.into()),
                failure_message: Some(DATA.failure.into()),
                sources: vec![DATA.source.into()],
                actor_kind: Default::default(),
                activation: None,
                admission: None,
                achievements: Vec::new(),
                character_requirements: None,
                completes: false,
                disguise: None,
                experience: None,
                facing: None,
                failure_teleport: None,
                item_reward: None,
                lever: None,
                minimum_level: None,
                monk_reward: None,
                native_rule: None,
                offerings: Vec::new(),
                opening_only: false,
                passages: Vec::new(),
                premium_required: false,
                present: Vec::new(),
                remote_teleport: None,
                required_completed_quests: Vec::new(),
                required_travel: Vec::new(),
                requirements: None,
                requires_premium: false,
                return_on_failure: false,
                reversible: false,
                reward_bundle: false,
                state_operations: Vec::new(),
                state_ops: Vec::new(),
                teleport: None,
                track_initials: Default::default(),
                world_change: None,
                world_requirements: Vec::new(),
            }
        })
        .collect()
}

/// Retain both shipped definitions for characters who already started Disrepair.
pub(super) fn retain_predecessor(catalogue: &mut super::QuestStateCatalogue) -> Result<(), String> {
    use super::classic_talk::ROTTIN_WALLCOUNT;

    let later = mechanic_tables::get().list(List::RottinLaterTracks);
    let legacy_track = |key: &str| !later.contains(&key);
    for before_hammer in [true, false] {
        let tracks: Vec<_> = catalogue
            .tracks
            .values()
            .filter(|track| track.quest == QUEST && legacy_track(&track.key))
            .cloned()
            .map(|mut track| {
                if before_hammer && track.key == ROTTIN_WALLCOUNT {
                    track.max = DATA.before_hammer_maximum;
                }
                track
            })
            .collect();
        let defaults = tracks
            .iter()
            .map(|track| (track.key.clone(), track.initial))
            .collect();
        let transitions = catalogue
            .transitions
            .values()
            .filter(|transition| {
                transition.quest == QUEST
                    && (transition.key.starts_with(super::TRANSITION_PREFIX)
                        || (!before_hammer && transition.key.starts_with(PREFIX)))
                    && transition
                        .effects
                        .iter()
                        .all(|effect| legacy_track(&effect.track))
            })
            .cloned()
            .collect();
        let predecessor =
            super::QuestStateCatalogue::new(catalogue.content_revision(), tracks, transitions)
                .map_err(|error| format!("{error:?}"))?;
        let hash = predecessor
            .definition_hash(QUEST)
            .ok_or("Rottin predecessor definition")?;
        catalogue
            .predecessors
            .entry(QUEST.into())
            .or_default()
            .push(super::NpcDefinitionPredecessor { hash, defaults });
    }
    Ok(())
}

#[cfg(test)]
mod tests;
