//! Authored exact counterparts for native tomb switches and threshold transports.
use super::{gate, recipe};
use crate::quest::world_callbacks::Position;
use serde::Deserialize;

#[derive(Clone, Copy, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NativeSwitchBinding {
    pub position: Position,
    pub ordinal: u8,
    pub appearance: u16,
}
pub fn bindings(key: &str) -> &'static [NativeSwitchBinding] {
    recipe(key)
        .map(|recipe| recipe.bindings)
        .or_else(|| gate(key).map(|gate| gate.bindings))
        .unwrap_or_default()
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn native_counterparts_do_not_share_a_placement_between_recipe_owners() {
        let mut seen = std::collections::BTreeSet::new();
        for key in super::super::recipes()
            .iter()
            .map(|r| r.key)
            .chain(super::super::gates().iter().map(|g| g.key))
        {
            for b in bindings(key) {
                assert!(
                    seen.insert((b.position.floor, b.position.x, b.position.y, b.ordinal)),
                    "native counter ownership is unambiguous"
                );
            }
        }
    }
}
