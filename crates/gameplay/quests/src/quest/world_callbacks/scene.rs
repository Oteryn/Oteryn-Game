//! Bounded source scene edits; every effect publishes through one map projection.
use super::*;

pub mod machine;
mod opposite;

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
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub machine: Option<machine::Machine>,
    /// Each distinct position must be occupied by a live player when stepping in.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub player_pads: Vec<Position>,
    /// Multiple unchanged controls can toggle the same scene by its physical object.
    #[serde(default, skip_serializing_if = "is_false")]
    pub toggle_by_presence: bool,
    /// The open door can close its paired control from the doorway itself.
    #[serde(default, skip_serializing_if = "is_false")]
    pub direct_close: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub opposite_lever: Option<Position>,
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
    /// The lever turns on every pull; the scene plays only when it is complete.
    #[serde(default, skip_serializing_if = "is_false")]
    pub idle_turn: bool,
    /// Distinct transfers required to retry a failed conversion during this save.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub retry_transfers: Option<u8>,
    /// Consume one Ground item and publish its immovable scene replacement.
    #[serde(default, skip_serializing_if = "is_false")]
    pub ground_conversion: bool,
}

impl Callback {
    /// A fenced scene uses the durable callback receipt and reserves native geometry
    /// before the character transaction starts.
    pub fn has_fenced_scene(&self) -> bool {
        self.effects.scene.is_some() && self.lever.is_none()
    }

    /// The appearance of a lever that turns without playing its scene, because it is thrown
    /// already or the scene is not `complete` (Crystal 201189f actions_power_switch.lua:9-14).
    pub fn idle_lever(&self, appearance: u16, complete: bool) -> Option<u16> {
        self.effects.scene.as_ref().filter(|s| s.idle_turn)?;
        let [resting, thrown] = self.lever?;
        if appearance == thrown {
            Some(resting)
        } else {
            (appearance == resting && !complete).then_some(thrown)
        }
    }
}

pub(super) fn valid_scene(callback: &Callback, scene: &SceneEdits) -> bool {
    let fenced = callback.has_fenced_scene();
    let valid = |edits: &[SceneEdit]| {
        edits.len() <= MAX_SCENE_EDITS
            && edits
                .iter()
                .map(|edit| {
                    let creation =
                        if (fenced || scene.opposite_lever.is_some()) && edit.remove.is_none() {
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
                    && (fenced
                        || callback.selector.position.is_none()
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
    let valid_control = if let Some(other) = scene.opposite_lever {
        opposite::valid(callback, scene, other)
    } else if scene.toggle_by_presence {
        callback.reversible
            && callback.lever.is_none()
            && callback.selector.native.is_some()
            && matches!(
                (scene.open.as_slice(), scene.close.as_slice()),
                ([open], [close]) if open.position == close.position
                    && open.remove.is_some() && open.remove == close.create
                    && open.create.is_none() && close.remove.is_none()
                    && !open.allow_missing && close.passable == Some(false)
            )
    } else {
        callback.lever.is_some()
            || (callback.requires_world_admission
                && callback.has_state()
                && !callback.is_read_only()
                && !callback.reversible
                && scene.close.is_empty()
                && scene.open.iter().all(|edit| !edit.allow_missing))
    };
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
        && scene.machine.as_ref().map_or_else(
            || (callback.trigger == Trigger::Use && valid_control) || movement_scene,
            |machine| machine.valid(callback, scene),
        )
        && pads_valid
        && (!scene.direct_close
            || (callback.reversible
                && callback.lever.is_some()
                && callback.selector.position.is_some()
                && callback
                    .selector
                    .ordinal
                    .is_some_and(|ordinal| u8::try_from(ordinal).is_ok())
                && !callback.has_personal_state()
                && callback.world_requirements.is_empty()
                && matches!((scene.open.as_slice(), scene.close.as_slice()), ([open], [close])
                if open.position == close.position
                && open.remove.is_some() && open.remove == close.create
                && open.create.is_some() && open.create == close.remove
                && open.passable == Some(true) && close.passable == Some(false)
                && !open.allow_missing && !close.allow_missing)))
        && (!scene.ground_conversion || ground_conversion)
        && scene.retry_transfers.is_none_or(|limit| {
            scene.idle_turn && (2..=MAX_SCENE_EDITS).contains(&usize::from(limit))
        })
        && (!scene.idle_turn
            || ((scene.ground_move.is_some() || ground_conversion)
                && callback.lever.is_some()
                && !callback.reversible))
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
        && (fenced || callback.teleport.is_none())
        && (callback.offerings.is_empty() || offering_scene || ground_conversion)
        && callback.item_on_target.as_ref().is_none_or(|tool| {
            // A consumed tool must leave a changed source and reserve every
            // remote replacement before the selected instance is debited.
            fenced
                && tool.selected_instance
                && !tool.target_remove
                && (tool.reusable
                    || (tool.count == 1
                        && tool.replacement.is_none()
                        && tool.target_replacement.is_some()
                        && tool.ingredients.is_empty()
                        && !scene.remove_self
                        && scene
                            .open
                            .iter()
                            .all(|edit| edit.remove.is_some() && edit.create.is_some())))
        })
        && callback.native_rule.is_none()
        && callback.experience.is_none()
        && callback.monk_reward.is_none()
        && callback.effects.transform.is_none()
        && (callback.effects.magic.is_none()
            || offering_scene
            || scene.ground_move.as_ref().is_some_and(|movement| {
                callback
                    .effects
                    .magic
                    .as_ref()
                    .is_some_and(|magic| magic.position == Some(movement.from))
            }))
        && (callback.effects.reset_after_ms.is_none() || offering_scene)
        && callback.effects.facing.is_none()
        && callback.effects.item_reward.is_none()
        && callback.effects.outfit_reward.is_none()
        && !callback.completes
        && !callback.premium_required
        && (scene.machine.is_some()
            || !scene.open.is_empty()
            || scene.remove_self
            || movement_scene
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

/// A movement-triggered scene operating on current Ground roots.
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum GroundScene {
    Rotate { cells: Vec<Position> },
    Solve { groups: Vec<GroundSceneGroup> },
}

/// Every cell in a group must hold the same one of the allowed appearances.
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct GroundSceneGroup {
    pub cells: Vec<Position>,
    pub appearances: Vec<u16>,
}

impl GroundScene {
    /// The wrap is resolved first, followed by the remaining edges in reverse order.
    pub fn rotation_edges(cells: &[Position]) -> impl Iterator<Item = (Position, Position)> + '_ {
        cells.iter().copied().rev().zip(
            cells
                .first()
                .copied()
                .into_iter()
                .chain(cells.iter().copied().skip(1).rev()),
        )
    }

    /// The wrapped item can be selected again when the first cell was empty.
    /// In that case retain its final destination in the atomic custody batch.
    pub fn rotation_moves<T, E>(
        cells: &[Position],
        mut down_item: impl FnMut(Position) -> Result<Option<T>, E>,
    ) -> Result<Vec<(Position, Position, T)>, E> {
        let mut moves = Vec::new();
        for (from, to) in Self::rotation_edges(cells) {
            if let Some(item) = down_item(from)? {
                moves.push((from, to, item));
            } else if Some(&from) == cells.first()
                && let Some((_, destination, _)) = moves.first_mut()
                && *destination == from
            {
                *destination = to;
            }
        }
        Ok(moves)
    }

    pub fn solved(
        groups: &[GroundSceneGroup],
        appearance: impl Fn(Position) -> Option<u16>,
    ) -> bool {
        groups.iter().all(|group| {
            let first = group.cells.first().and_then(|pos| appearance(*pos));
            first.is_some_and(|id| {
                group.appearances.contains(&id)
                    && group.cells.iter().all(|pos| appearance(*pos) == first)
            })
        })
    }
}

pub(super) fn valid_ground_scene(callback: &Callback, scene: &GroundScene) -> bool {
    let Some(source) = &callback.selector.native else {
        return false;
    };
    let valid_cells = |cells: &[Position]| {
        cells.iter().copied().collect::<BTreeSet<_>>().len() == cells.len()
            && cells.iter().all(|cell| {
                *cell != source.position
                    && cell.floor == source.position.floor
                    && cell.x.abs_diff(source.position.x) <= 32
                    && cell.y.abs_diff(source.position.y) <= 32
            })
    };
    let effects = &*callback.effects;
    let allowed = super::effects::CallbackEffects {
        ground_scene: Some(scene.clone()),
        teleport_effect: effects.teleport_effect,
        scripted_teleport: effects.scripted_teleport,
        ..Default::default()
    };
    callback.actor_kind == ActorKind::Player
        && callback.trigger == Trigger::StepIn
        && !callback.has_personal_state()
        && callback.disguise.is_none()
        && callback.item_on_target.is_none()
        && callback.item_reward().is_none()
        && callback.offerings.is_empty()
        && callback.experience.is_none()
        && callback.monk_reward.is_none()
        && callback.activation.is_none()
        && callback.required_completed_quests.is_empty()
        && callback.character_requirements.is_none()
        && callback.achievements.is_empty()
        && !callback.completes
        && !callback.opening_only
        && !callback.requires_world_admission
        && !callback.requires_live_premium()
        && callback.requirements.is_none()
        && callback.world_change.is_none()
        && callback.world_requirements.is_empty()
        && callback.passages.is_empty()
        && callback.lever.is_none()
        && !callback.reversible
        && callback.facing.is_none()
        && callback.remote_teleport.is_none()
        && callback.effects.iter().next().is_none()
        && *effects == allowed
        && match scene {
            GroundScene::Rotate { cells } => {
                (2..=8).contains(&cells.len())
                    && valid_cells(cells)
                    && effects.teleport_effect.is_none()
                    && !effects.scripted_teleport
                    && callback.teleport.is_none()
                    && !callback.return_on_failure
            }
            GroundScene::Solve { groups } => {
                let cells: Vec<_> = groups
                    .iter()
                    .flat_map(|group| group.cells.iter().copied())
                    .collect();
                (2..=36).contains(&cells.len())
                    && valid_cells(&cells)
                    && (2..=8).contains(&groups.len())
                    && groups.iter().all(|group| {
                        !group.cells.is_empty()
                            && (1..=4).contains(&group.appearances.len())
                            && !group.appearances.contains(&0)
                    })
                    && effects.teleport_effect != Some(0)
                    && callback.teleport.is_some()
                    && callback.return_on_failure
            }
        }
}

#[cfg(test)]
mod ground_scene_tests {
    use super::*;

    const PREFIX: &str = "oteryn:quest-callback/m07/dreamer-riddle-";

    #[test]
    fn dreamer_ground_scene_preserves_wrap_order_with_an_empty_first_cell() -> Result<(), ()> {
        let cells = [1, 2, 3].map(|x| Position { x, y: 1, floor: -9 });
        let [first, middle, last] = cells;
        let moves = GroundScene::rotation_moves(&cells, |pos| Ok((pos != first).then_some(pos.x)))?;
        assert_eq!(moves, [(last, middle, 3), (middle, last, 2)]);
        Ok(())
    }

    #[test]
    fn dreamer_ground_scene_admits_both_axes_and_disjoint_exit_groups() -> Result<(), String> {
        let state = crate::quest::loader::load_embedded_quest_state("content-1")
            .map_err(|error| format!("{error:?}"))?;
        let callbacks = load_for(state.catalogue())?;
        let mut board = BTreeSet::new();
        for axis in ["row", "column"] {
            for index in 1..=6 {
                let name = format!("{PREFIX}{axis}-{index}");
                let press = callbacks
                    .iter()
                    .find(|c| c.key == format!("{name}-press"))
                    .ok_or("pressure plate")?;
                let Some(GroundScene::Rotate { cells }) = &press.effects.ground_scene else {
                    return Err("rotation".into());
                };
                assert!(valid_ground_scene(
                    press,
                    press.effects.ground_scene.as_ref().ok_or("scene")?
                ));
                let edges: Vec<_> = GroundScene::rotation_edges(cells).collect();
                assert_eq!(edges[0], (cells[5], cells[0]));
                assert_eq!(edges[5], (cells[0], cells[1]));
                board.extend(cells.iter().copied());
            }
        }
        let exit = callbacks
            .iter()
            .find(|c| c.key == format!("{PREFIX}exit"))
            .ok_or("exit")?;
        let Some(GroundScene::Solve { groups }) = &exit.effects.ground_scene else {
            return Err("solve scene".into());
        };
        assert_eq!(
            board,
            groups
                .iter()
                .flat_map(|group| group.cells.iter().copied())
                .collect()
        );
        let appearance = |p| {
            groups
                .iter()
                .find(|g| g.cells.contains(&p))
                .map(|g| g.appearances[0])
        };
        assert!(GroundScene::solved(groups, appearance));
        let alternate = groups
            .iter()
            .find(|group| group.appearances.len() > 1)
            .ok_or("alternate yellow")?;
        assert!(GroundScene::solved(groups, |p| {
            if alternate.cells.contains(&p) {
                Some(alternate.appearances[1])
            } else {
                appearance(p)
            }
        }));
        assert!(!GroundScene::solved(groups, |p| {
            if p == alternate.cells[0] {
                Some(alternate.appearances[1])
            } else {
                appearance(p)
            }
        }));
        assert!(!GroundScene::solved(groups, |p| {
            if p == alternate.cells[0] {
                None
            } else {
                appearance(p)
            }
        }));
        Ok(())
    }
}
