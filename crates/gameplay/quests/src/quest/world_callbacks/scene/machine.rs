//! A control can move a fixed prop between existing placements or advance a
//! sequence of action IDs. All source forms and coordinates come from content.
use super::*;

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Machine {
    pub source: [u16; 2],
    #[serde(default)]
    pub required_action: Option<u16>,
    pub targets: Vec<Target>,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Target {
    pub position: Position,
    pub ordinal: u8,
    pub forms: [u16; 2],
    pub passable: bool,
    /// Advance one edge, requiring the current stage to match the start.
    #[serde(default)]
    pub actions: Vec<Option<u16>>,
}

impl Machine {
    pub(super) fn valid(&self, c: &Callback, scene: &SceneEdits) -> bool {
        let Some(pos) = c.selector.position else {
            return false;
        };
        let Some(ordinal) = c.selector.ordinal else {
            return false;
        };
        let mut seen = BTreeSet::new();
        seen.insert((pos, ordinal));
        !self.source.contains(&0)
            && c.selector.appearance.is_some()
            && self.required_action != Some(0)
            && self.targets.len() <= MAX_SCENE_EDITS
            && self.targets.iter().all(|target| {
                let actions = &target.actions;
                target.position.floor == pos.floor
                    && seen.insert((target.position, u16::from(target.ordinal)))
                    && !target.forms.contains(&0)
                    && (actions.is_empty()
                        || ((2..=MAX_SCENE_EDITS).contains(&actions.len())
                            && !actions.contains(&Some(0))
                            && actions.iter().collect::<BTreeSet<_>>().len() == actions.len()))
            })
            && scene.open.is_empty()
            && scene.close.is_empty()
            && scene.opposite_lever.is_none()
            && !scene.toggle_by_presence
            && scene.ground_move.is_none()
            && !scene.ground_conversion
            && !scene.portable_output
            && scene.player_pads.is_empty()
            && !scene.idle_turn
            && c.actor_kind == ActorKind::Player
            && !c.reversible
            && c.lever.is_none()
            && c.teleport.is_none()
            && c.offerings.is_empty()
            && c.item_on_target.as_ref().map_or_else(
                || {
                    !c.has_state()
                        && matches!(c.trigger, Trigger::Use | Trigger::StepIn | Trigger::StepOut)
                },
                |tool| {
                    c.trigger == Trigger::Use
                        && c.requires_world_admission
                        && c.has_state()
                        && !c.is_read_only()
                        && tool.reusable
                        && tool.target_replacement.is_none()
                },
            )
    }
}

pub(in crate::quest::world_callbacks) fn separate_inputs(
    left: &Callback,
    right: &Callback,
) -> bool {
    [left, right].iter().all(|c| {
        c.trigger == Trigger::Use
            && c.effects
                .scene
                .as_ref()
                .is_some_and(|scene| scene.machine.is_some())
    }) && left.item_on_target.is_some() != right.item_on_target.is_some()
}

// A ride checks the live vehicle under the same map lock as travel.
pub(in crate::quest::world_callbacks) fn ride(c: &Callback) -> bool {
    c.trigger == Trigger::Use
        && c.teleport.is_some()
        && matches!(c.world_requirements.as_slice(), [r] if Some(r.position)==c.selector.position && r.ground.is_none() && r.ground_stack.is_none() && r.appearance!=0)
}
