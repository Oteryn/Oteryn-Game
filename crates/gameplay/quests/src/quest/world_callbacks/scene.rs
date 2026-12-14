//! Bounded source scene edits; every effect publishes through one map projection.
use super::*;

pub const MAX_SCENE_EDITS: usize = 32;

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct SceneEdit {
    pub position: Position,
    pub remove: Option<u16>,
    pub create: Option<u16>,
    /// Collision of the resulting replacement or created immovable object.
    pub passable: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub destination: Option<Position>,
    #[serde(default)]
    pub allow_missing: bool,
}

/// Move one matching portable Ground root on scene opening.
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct SceneGroundMove {
    pub from: Position,
    pub to: Position,
    pub appearance: u16,
}

/// Bounded source occupants transported to one safe, shared landing.
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct SceneRelocation {
    pub from: Vec<Position>,
    pub to: Position,
    #[serde(default, skip_serializing_if = "SceneRelocationOccupants::is_all")]
    pub occupants: SceneRelocationOccupants,
}

#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum SceneRelocationOccupants {
    #[default]
    All,
    Top,
}

impl SceneRelocationOccupants {
    fn is_all(&self) -> bool {
        *self == Self::All
    }
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct SceneEvacuation {
    pub from: Position,
    pub players_to: Position,
    pub creatures_to: Position,
    pub all: bool,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct SceneEdits {
    /// Each distinct position must be occupied by a live player when stepping in.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub player_pads: Vec<Position>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub relocations: Vec<SceneRelocation>,
    pub open: Vec<SceneEdit>,
    /// Mint a portable output in the offering transaction instead of the map overlay.
    #[serde(default, skip_serializing_if = "is_false")]
    pub portable_output: bool,
    pub close: Vec<SceneEdit>,
    #[serde(default)]
    pub remove_self: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub evacuate_open: Vec<SceneEvacuation>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub evacuate_close: Vec<SceneEvacuation>,
    /// Move movable ground custody through the existing item-loop/MINT owners on close.
    #[serde(default, skip_serializing_if = "is_false")]
    pub relocate_items_close: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ground_move: Option<SceneGroundMove>,
    /// Consume one Ground item and publish its immovable scene replacement.
    #[serde(default, skip_serializing_if = "is_false")]
    pub ground_conversion: bool,
}

pub(super) fn valid_scene(callback: &Callback, scene: &SceneEdits) -> bool {
    let valid = |edits: &[SceneEdit]| {
        edits.len() <= MAX_SCENE_EDITS
            && edits
                .iter()
                .map(|edit| (edit.position, edit.remove))
                .collect::<BTreeSet<_>>()
                .len()
                == edits.len()
            && edits.iter().all(|edit| {
                (-15..=0).contains(&edit.position.floor)
                    && (callback.selector.position.is_none()
                        || !callback.selector.matches_position(edit.position))
                    && edit.destination.is_none_or(|destination| {
                        edit.create.is_some()
                            && edit.remove.is_none()
                            && edit.passable == Some(true)
                            && !scene.relocate_items_close
                            && (-15..=0).contains(&destination.floor)
                            && destination != edit.position
                    })
                    && (edit.remove.is_some() || edit.create.is_some())
                    && edit.remove != Some(0)
                    && edit.create != Some(0)
                    && (edit.remove.is_none() || edit.remove != edit.create)
                    && edit.create.is_some() == edit.passable.is_some()
                    && (!edit.allow_missing || edit.remove.is_some())
            })
    };
    let valid_evacuation = |moves: &[SceneEvacuation], edits: &[SceneEdit]| {
        moves.len() <= 8
            && moves.iter().map(|m| m.from).collect::<BTreeSet<_>>().len() == moves.len()
            && moves.iter().all(|m| {
                edits.iter().any(|e| e.position == m.from)
                    && [m.players_to, m.creatures_to].into_iter().all(|to| {
                        to.floor == m.from.floor && !edits.iter().any(|e| e.position == to)
                    })
            })
    };
    let origins: Vec<_> = scene
        .relocations
        .iter()
        .flat_map(|relocation| relocation.from.iter())
        .collect();
    let edited: BTreeSet<_> = scene
        .open
        .iter()
        .chain(&scene.close)
        .map(|edit| edit.position)
        .collect();
    let relocation_valid = scene.relocations.len() <= MAX_SCENE_EDITS
        && origins.len() <= MAX_SCENE_EDITS
        && origins.iter().copied().collect::<BTreeSet<_>>().len() == origins.len()
        && scene.relocations.iter().all(|relocation| {
            !relocation.from.is_empty()
                && (-15..=0).contains(&relocation.to.floor)
                && !edited.contains(&relocation.to)
                && relocation.from.iter().all(|position| {
                    position.floor == relocation.to.floor && edited.contains(position)
                })
        });
    // A one-shot offering can create one passable ground object on the offering tile.
    // Keep its visual and reset tied to the same authored lever.
    let offering_scene = matches!(
        (callback.offerings.as_slice(), scene.open.as_slice(), &callback.effects.magic),
        ([offering], [edit], Some(magic)) if offering.position == edit.position
            && Some(offering.position) == magic.position
            && edit.remove.is_none() && edit.passable == Some(true) && edit.destination.is_none()
    ) && callback.requires_world_admission
        && !callback.reversible
        && callback.effects.reset_after_ms.is_some()
        && callback.item_reward().is_none()
        && callback.storage.iter().any(|guard| {
            !guard.preserve && guard.minimum == guard.maximum && guard.set != guard.minimum
        })
        && scene.close.is_empty()
        && !scene.remove_self;
    let ground_conversion = scene.ground_conversion
        && matches!(callback.offerings.as_slice(), [offering] if offering.count == 1
            && scene.open.iter().any(|edit| edit.position == offering.position
                && edit.remove.is_none() && edit.passable == Some(true)))
        && callback.requires_world_admission
        && callback.has_personal_state()
        && callback.actor_kind == ActorKind::Player
        && callback
            .world_requirements
            .iter()
            .any(|requirement| requirement.ground_stack.is_some())
        && callback.offerings.iter().all(|offering| {
            callback
                .world_requirements
                .iter()
                .all(|requirement| requirement.position != offering.position)
        })
        && !callback.reversible
        && scene.close.is_empty()
        && scene.relocations.is_empty()
        && scene.evacuate_open.is_empty()
        && !scene.remove_self;
    let movement_scene = callback.actor_kind == ActorKind::Player
        && callback.selector.position.is_some()
        && callback.selector.ordinal == Some(0)
        && callback.lever.is_none()
        && !callback.reversible
        && !callback.has_state()
        && !callback.return_on_failure
        && !scene.remove_self
        && !scene.relocate_items_close
        && scene.relocations.is_empty()
        && scene.ground_move.is_none()
        && !scene.ground_conversion
        && match callback.trigger {
            Trigger::StepIn => {
                !scene.open.is_empty()
                    && scene.close.is_empty()
                    && scene.open.iter().all(|edit| edit.create.is_none())
            }
            Trigger::StepOut => {
                scene.open.is_empty()
                    && !scene.close.is_empty()
                    && scene
                        .close
                        .iter()
                        .all(|edit| edit.remove.is_none() && edit.destination.is_none())
            }
            Trigger::Use | Trigger::AddItem | Trigger::RemoveItem => false,
        };
    let pads = &scene.player_pads;
    let pads_valid = pads.is_empty()
        || (movement_scene
            && callback.trigger == Trigger::StepIn
            && (2..=8).contains(&pads.len())
            && pads.iter().collect::<BTreeSet<_>>().len() == pads.len()
            && pads.iter().all(|pad| (-15..=0).contains(&pad.floor))
            && callback
                .selector
                .position
                .iter()
                .chain(&callback.selector.position_aliases)
                .all(|position| pads.contains(position)));
    (!scene.portable_output
        || (offering_scene
            && matches!(callback.offerings.as_slice(), [offering] if offering.count == 1)
            && callback.selector.native.is_some()
            && scene.relocations.is_empty()
            && scene.evacuate_open.is_empty()
            && callback.trigger == Trigger::Use
            && callback.lever.is_some()))
        && ((callback.trigger == Trigger::Use && callback.lever.is_some()) || movement_scene)
        && pads_valid
        && (!scene.ground_conversion || ground_conversion)
        && scene.ground_move.as_ref().is_none_or(|movement| {
            (-15..=0).contains(&movement.from.floor)
                && (-15..=0).contains(&movement.to.floor)
                && movement.from != movement.to
                && movement.appearance != 0
                && !edited.contains(&movement.from)
                && !edited.contains(&movement.to)
                && callback.actor_kind == ActorKind::Player
                && !scene.ground_conversion
                && !callback.has_personal_state()
                && !scene.relocate_items_close
                && scene.relocations.is_empty()
                && scene.evacuate_open.is_empty()
                && !scene.remove_self
        })
        && callback.passages.is_empty()
        && callback.teleport.is_none()
        && (callback.offerings.is_empty() || offering_scene || ground_conversion)
        && callback.item_on_target.is_none()
        && callback.native_rule.is_none()
        && callback.experience.is_none()
        && callback.monk_reward.is_none()
        && callback.effects.transform.is_none()
        && (callback.effects.magic.is_none() || offering_scene)
        && (callback.effects.reset_after_ms.is_none() || offering_scene)
        && callback.effects.facing.is_none()
        && callback.effects.item_reward.is_none()
        && callback.effects.outfit_reward.is_none()
        && !callback.completes
        && !callback.premium_required
        && (!scene.open.is_empty() || scene.remove_self || movement_scene)
        && (!scene.remove_self || (!callback.reversible && scene.close.is_empty()))
        && (!callback.reversible || !scene.close.is_empty())
        && relocation_valid
        && (scene.relocations.is_empty()
            || (scene.evacuate_open.is_empty() && scene.evacuate_close.is_empty()))
        && valid(&scene.open)
        && valid(&scene.close)
        && valid_evacuation(&scene.evacuate_open, &scene.open)
        && valid_evacuation(&scene.evacuate_close, &scene.close)
        && (!scene.relocate_items_close
            || (!scene.evacuate_close.is_empty() && scene.evacuate_close.iter().all(|m| m.all)))
}
