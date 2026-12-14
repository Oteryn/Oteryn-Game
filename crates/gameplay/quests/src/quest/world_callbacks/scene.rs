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
    #[serde(default)]
    pub allow_missing: bool,
}

/// Bounded source occupants transported to one safe, shared landing.
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct SceneRelocation {
    pub from: Vec<Position>,
    pub to: Position,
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
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub relocations: Vec<SceneRelocation>,
    pub open: Vec<SceneEdit>,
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
}

impl Callback {
    /// A fenced scene uses the durable callback receipt and reserves native geometry
    /// before the character transaction starts.
    pub fn has_fenced_scene(&self) -> bool {
        self.effects.scene.is_some() && self.lever.is_none()
    }
}

pub(super) fn valid_scene(callback: &Callback, scene: &SceneEdits) -> bool {
    let fenced = callback.has_fenced_scene();
    let valid = |edits: &[SceneEdit]| {
        edits.len() <= MAX_SCENE_EDITS
            && edits
                .iter()
                .map(|edit| {
                    let creation = if fenced && edit.remove.is_none() {
                        edit.create
                    } else {
                        None
                    };
                    (edit.position, edit.remove, creation)
                })
                .collect::<BTreeSet<_>>()
                .len()
                == edits.len()
            && edits.iter().all(|edit| {
                (-15..=0).contains(&edit.position.floor)
                    && (fenced || callback.selector.position != Some(edit.position))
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
            && edit.remove.is_none() && edit.passable == Some(true)
    ) && callback.requires_world_admission
        && !callback.reversible
        && callback.effects.reset_after_ms.is_some()
        && callback.item_reward().is_none()
        && callback.storage.iter().any(|guard| {
            !guard.preserve && guard.minimum == guard.maximum && guard.set != guard.minimum
        })
        && scene.close.is_empty()
        && !scene.remove_self;
    callback.trigger == Trigger::Use
        && (callback.lever.is_some()
            || (callback.requires_world_admission
                && callback.has_state()
                && !callback.is_read_only()
                && !callback.reversible
                && scene.close.is_empty()
                && scene.open.iter().all(|edit| !edit.allow_missing)))
        && callback.passages.is_empty()
        && (fenced || callback.teleport.is_none())
        && (callback.offerings.is_empty() || offering_scene)
        && callback.item_on_target.as_ref().is_none_or(|tool| {
            fenced && tool.selected_instance && tool.reusable && !tool.target_remove
        })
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
        && (!scene.open.is_empty()
            || scene.remove_self
            || (fenced
                && callback
                    .item_on_target
                    .as_ref()
                    .is_some_and(|tool| tool.target_replacement.is_some())))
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
