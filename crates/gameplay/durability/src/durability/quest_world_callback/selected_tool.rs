//! The carried selection accompanies a World turn without changing legacy contexts.
use super::{QuestWorldContext, paid_projection::PaidArrival};
use oteryn_protocol_oteryn::{
    item_view::CAPABILITY_ITEM_VIEW_MOVE_V1,
    world_interaction::CAPABILITY_WORLD_INTERACTION_V1,
    world_object::{CAPABILITY_ITEM_USE_V1, MapUseTarget, UseTarget, decode_use_intent_target},
};
use serde::{Deserialize, Serialize};

const USE_CAPABILITIES: [u32; 3] = [
    CAPABILITY_ITEM_VIEW_MOVE_V1,
    CAPABILITY_ITEM_USE_V1,
    CAPABILITY_WORLD_INTERACTION_V1,
];

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct QuestWorldToolContext {
    #[serde(flatten)]
    world: QuestWorldContext,
    /// Frozen native checkpoint data; the existing receipt binding remains
    /// compatible with historical callbacks and binds the authored destination.
    #[serde(skip)]
    pub(super) paid_arrivals: Vec<PaidArrival>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) selected_tool: Option<SelectedQuestTool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) survey: Option<SurveyUse>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub(super) scene_inputs: Vec<[u8; 16]>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(in crate::durability) timira_group: Option<([u8; 16], u64)>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) floor_reward_position: Option<super::Position>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(in crate::durability) phosphorus: Option<super::phosphorus_world::PhosphorusSelection>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct SelectedQuestTool {
    #[serde(skip)]
    pub bare: bool,
    pub source: [u8; 16],
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub recipe_target: Option<[u8; 16]>,
    pub intent: Vec<u8>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) target: Option<SelectedGroundTarget>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) projected_source: Option<u64>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub direct: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct SurveyUse {
    pub source: [u8; 16],
    pub position: super::Position,
    pub intent: Vec<u8>,
}

impl From<QuestWorldContext> for QuestWorldToolContext {
    fn from(world: QuestWorldContext) -> Self {
        Self {
            world,
            paid_arrivals: Vec::new(),
            selected_tool: None,
            survey: None,
            timira_group: None,
            floor_reward_position: None,
            phosphorus: None,
            scene_inputs: Vec::new(),
        }
    }
}
impl QuestWorldToolContext {
    pub fn with_floor_reward_position(mut self, position: super::Position) -> Self {
        self.floor_reward_position = Some(position);
        self
    }

    pub fn with_survey(mut self, survey: SurveyUse) -> Self {
        self.survey = Some(survey);
        self
    }

    pub fn with_scene_inputs(mut self, items: Vec<[u8; 16]>) -> Self {
        self.scene_inputs = items;
        self
    }

    pub fn with_paid_arrivals(mut self, arrivals: Vec<PaidArrival>) -> Self {
        self.paid_arrivals = arrivals;
        self
    }

    /// The shared attempt is retained from the exact native lever admission.
    pub fn with_timira_group(mut self, session: [u8; 16], command: u64) -> Self {
        self.timira_group = Some((session, command));
        self
    }

    pub fn with_phosphorus(
        mut self,
        selection: super::phosphorus_world::PhosphorusSelection,
    ) -> Self {
        self.phosphorus = Some(selection);
        self
    }

    /// The replay identity of a legacy World claim. Like main's RewardClaim
    /// chest owner, its receipt is keyed by cause and claim; the actor's
    /// movement proof is re-derived by a rebuilt owner and is checked live.
    pub(crate) fn without_actor_movement(&self) -> Self {
        let mut stable = self.clone();
        stable.world.actor_placement = [0; 16];
        stable.world.movement_revision = 0;
        stable
    }
}
impl std::ops::Deref for QuestWorldToolContext {
    type Target = QuestWorldContext;
    fn deref(&self) -> &Self::Target {
        &self.world
    }
}
impl QuestWorldContext {
    /// The USE owner supplies the exact carried instance resolved from its current view.
    pub fn with_selected_tool(
        self,
        source: [u8; 16],
        intent: Vec<u8>,
    ) -> Option<QuestWorldToolContext> {
        self.with_selected_station_tool(source, intent, None, None)
    }

    pub fn with_selected_items(
        self,
        source: [u8; 16],
        recipe_target: Option<[u8; 16]>,
        intent: Vec<u8>,
    ) -> Option<QuestWorldToolContext> {
        self.with_selected_station_tool(source, intent, None, recipe_target)
    }

    /// A Channel-projected quest target has a World placement and a live Item handle.
    pub fn with_selected_projected_tool(
        self,
        source: [u8; 16],
        intent: Vec<u8>,
        placement: u64,
    ) -> Option<QuestWorldToolContext> {
        self.with_selected_station_tool(source, intent, Some(placement), None)
    }

    fn with_selected_station_tool(
        self,
        source: [u8; 16],
        intent: Vec<u8>,
        projected_source: Option<u64>,
        recipe_target: Option<[u8; 16]>,
    ) -> Option<QuestWorldToolContext> {
        if recipe_target.is_some_and(|target| target == source || target == [0; 16])
            || source == [0; 16]
            || intent.is_empty()
            || intent.len() > 4096
        {
            return None;
        }
        let decoded = decode_use_intent_target(&USE_CAPABILITIES, &intent).ok()?;
        let direct = decoded.use_with_map_item.is_none();
        if matches!(decoded.target, UseTarget::WorldObject(_))
            || decoded.use_with.is_some()
            || decoded.use_with_position.is_some()
            || match recipe_target {
                Some(_) => {
                    !matches!(decoded.target, UseTarget::Item(_))
                        || !matches!(decoded.use_with_map_item, Some(MapUseTarget::Item(_)))
                }
                None => !matches!(
                    (&decoded.use_with_map_item, projected_source),
                    (None | Some(MapUseTarget::Object(_)), None)
                        | (Some(MapUseTarget::Item(_)), Some(_))
                ),
            }
        {
            return None;
        }
        Some(QuestWorldToolContext {
            world: self,
            paid_arrivals: Vec::new(),
            timira_group: None,
            floor_reward_position: None,
            phosphorus: None,
            scene_inputs: Vec::new(),
            selected_tool: Some(SelectedQuestTool {
                source,
                recipe_target,
                intent,
                bare: direct,
                target: None,
                projected_source,
                direct,
            }),
            survey: None,
        })
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct SelectedGroundTarget {
    pub item: [u8; 16],
    pub actor_position: [i32; 3],
    pub target_position: [i32; 3],
}

impl QuestWorldContext {
    /// Direct corpse USE binds the selected ground instance and its exact wire intent.
    pub fn with_direct_ground_use(
        self,
        intent: Vec<u8>,
        target: [u8; 16],
        actor_position: [i32; 3],
        target_position: [i32; 3],
    ) -> Option<QuestWorldToolContext> {
        if target == [0; 16] || intent.len() > 4096 {
            return None;
        }
        let decoded = decode_use_intent_target(&USE_CAPABILITIES, &intent).ok()?;
        if !matches!(decoded.target, UseTarget::Item(_))
            || decoded.use_with.is_some()
            || decoded.use_with_position.is_some()
            || decoded.use_with_map_item.is_some()
        {
            return None;
        }
        Some(QuestWorldToolContext {
            world: self,
            paid_arrivals: Vec::new(),
            timira_group: None,
            floor_reward_position: None,
            phosphorus: None,
            scene_inputs: Vec::new(),
            selected_tool: Some(SelectedQuestTool {
                source: target,
                recipe_target: None,
                intent,
                direct: true,
                bare: true,
                target: Some(SelectedGroundTarget {
                    item: target,
                    actor_position,
                    target_position,
                }),
                projected_source: None,
            }),
            survey: None,
        })
    }

    /// The current map-handle owner supplies the Ground instance and actor position.
    pub fn with_selected_ground_tool(
        self,
        source: [u8; 16],
        intent: Vec<u8>,
        target: [u8; 16],
        actor_position: [i32; 3],
        target_position: [i32; 3],
    ) -> Option<QuestWorldToolContext> {
        if source == [0; 16] || target == [0; 16] || source == target || intent.len() > 4096 {
            return None;
        }
        let decoded = decode_use_intent_target(&USE_CAPABILITIES, &intent).ok()?;
        if matches!(decoded.target, UseTarget::WorldObject(_))
            || decoded.use_with.is_some()
            || decoded.use_with_position.is_some()
            || !matches!(
                decoded.use_with_map_item,
                Some(MapUseTarget::Object(_) | MapUseTarget::Item(_))
            )
        {
            return None;
        }
        Some(QuestWorldToolContext {
            world: self,
            paid_arrivals: Vec::new(),
            timira_group: None,
            floor_reward_position: None,
            phosphorus: None,
            scene_inputs: Vec::new(),
            selected_tool: Some(SelectedQuestTool {
                source,
                recipe_target: None,
                intent,
                direct: false,
                bare: false,
                target: Some(SelectedGroundTarget {
                    item: target,
                    actor_position,
                    target_position,
                }),
                projected_source: None,
            }),
            survey: None,
        })
    }
}

/// The exact map object of a selected-tool USE.
pub(super) fn map_target(
    intent: &[u8],
) -> Option<oteryn_protocol_oteryn::world_object::WorldObjectTarget> {
    let decoded = decode_use_intent_target(&USE_CAPABILITIES, intent).ok()?;
    if matches!(decoded.target, UseTarget::WorldObject(_))
        || decoded.use_with.is_some()
        || decoded.use_with_position.is_some()
    {
        return None;
    }
    let Some(MapUseTarget::Object(target)) = decoded.use_with_map_item else {
        return None;
    };
    Some(target)
}
