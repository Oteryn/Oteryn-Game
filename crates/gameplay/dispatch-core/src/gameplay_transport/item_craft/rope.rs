//! Carried rope climbs a rope spot or pulls through a resolved open hole.

use crate::gameplay_transport::connection::UseCommand;
use crate::gameplay_transport::item_view::ItemKey;
use crate::gameplay_transport::world_map::MapViewSource;
use crate::map::view::{self, MapFacts};
use oteryn_protocol_oteryn::world_object::{MapUseTarget, UseDisposition};

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PullContent {
    #[serde(borrow)]
    pub tools: Vec<&'static str>,
    pub holes: Vec<u16>,
}

// Invalid embedded content is a build defect.
#[allow(clippy::expect_used)]
pub static PULL: std::sync::LazyLock<PullContent> = std::sync::LazyLock::new(|| {
    let content: PullContent = serde_json::from_str(include_str!(
        "../../../../../../content/interactions/rope-holes.json"
    ))
    .expect("invalid interactions/rope-holes content");
    assert!(content.holes.windows(2).all(|pair| pair[0] < pair[1]));
    content
});

#[test]
fn load_pull_content() {
    assert!(!PULL.holes.is_empty() && !PULL.tools.is_empty());
}

pub fn ordinary_rope(key: &str) -> bool {
    PULL.tools.contains(&key)
}

/// Crystal 201189f8 Secret Agent tools try rope before shovel, pick and machete.
pub fn secret_agent_rope(key: &str) -> bool {
    oteryn_gameplay_items::secret_agent::jammed_successor(key).is_some()
}

pub fn agent_tool_jams(command: UseCommand, key: &str, tool: [u8; 16]) -> bool {
    secret_agent_rope(key)
        && oteryn_gameplay_items::secret_agent::jams(
            *command.game_session_id.as_bytes(),
            command.command_id,
            tool,
        )
}

// Crystal 201189f8 data-global/scripts/lib/register_actions.lua:1,337.
// The selected entry must be the hole, including a currently opened terrain transform.
pub fn is_hole(map: &MapViewSource<'_, impl MapFacts>, placement: u64) -> bool {
    let Some((pos, ordinal)) = view::placement_of(placement) else {
        return false;
    };
    map.overlay
        .base()
        .tile(pos.x, pos.y, pos.floor)
        .and_then(|tile| {
            tile.ids()
                .iter()
                .zip(tile.depths())
                .filter(|(_, depth)| **depth == 0)
                .nth(usize::from(ordinal))
        })
        .and_then(|(&id, _)| map.facts.base_entry(pos, ordinal, id))
        .is_some_and(|entry| PULL.holes.binary_search(&entry.appearance_id).is_ok())
}

/// Resolve a tool's selected entry to its tile, retaining the placement only for base transforms.
pub fn terrain_target(
    map: &crate::gameplay_transport::world_map::MapViewSource<'_, impl view::MapFacts>,
    intent: &MapUseTarget,
    key: Option<ItemKey>,
) -> Result<(crate::map::overlay::TilePos, Option<u64>), UseDisposition> {
    use crate::gameplay_transport::world_map::MapHandleTarget;
    use crate::gameplay_transport::world_map::resolve_map_handle;
    use crate::gameplay_transport::world_map::resolve_map_target;
    match intent {
        MapUseTarget::Object(object) => resolve_map_target(map, object, |_| None::<()>)
            .map(|target| (target.pos, Some(target.placement_key)))
            .map_err(|_| UseDisposition::StaleState),
        MapUseTarget::Item(_) => {
            match resolve_map_handle(map, key.ok_or(UseDisposition::StaleState)?)? {
                MapHandleTarget::Base {
                    pos, placement_key, ..
                } => Ok((pos, Some(placement_key))),
                MapHandleTarget::Added { pos, .. } | MapHandleTarget::Ground { pos, .. } => {
                    Ok((pos, None))
                }
            }
        }
    }
}
