//! Core part of `gameplay_transport::quest_disguise`, moved unchanged from `oteryn-gameplay-dispatch`.

use crate::content::native_gameplay::NativeGameplayState;
use crate::domain::appearance::AppearanceContent;
use crate::domain::appearance::AppearanceSelection;
use oteryn_gameplay_items::novelty_items;

/// Resolve the kit's authored colours against the Creature and palette in the active generation.
pub fn carried_disguise_selection(
    native: &NativeGameplayState,
    monster: &str,
    look_type: u32,
    colours: [u16; 4],
) -> Option<AppearanceSelection<String>> {
    let palette_size = native.cosmetics()?.palette_size();
    if colours.iter().any(|colour| *colour >= palette_size) {
        return None;
    }
    let appearances = native.spell_appearances()?;
    let creature = format!("oteryn:creature.{monster}");
    let member = appearances.for_creature(&creature, "definition-r1")?;
    if member.source_digest() != native.source_digest() || member.look_type() != look_type {
        return None;
    }
    let mut selection = member.selection();
    selection.colours = colours;
    selection.addons = 0;
    selection.mount_key = None;
    Some(selection)
}

pub fn qualified_carried_disguise(
    native: &NativeGameplayState,
    look_type: u32,
    selection: &AppearanceSelection<String>,
) -> bool {
    novelty_items::rules().is_some_and(|rules| {
        rules.iter().flat_map(|rule| &rule.costumes).any(|costume| {
            costume.look_type == look_type
                && costume.colours == Some(selection.colours)
                && carried_disguise_selection(
                    native,
                    &costume.monster,
                    look_type,
                    selection.colours,
                )
                .as_ref()
                    == Some(selection)
        })
    })
}
#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SpikeDisguise<'a> {
    pub stamp: &'a str,
    pub creature: &'a str,
    pub seconds: u32,
}

// Invalid embedded content is a build defect.
#[allow(clippy::expect_used)]
pub static SPIKE_DISGUISE: std::sync::LazyLock<SpikeDisguise<'static>> =
    std::sync::LazyLock::new(|| {
        serde_json::from_str(include_str!(
            "../../../../../content/quests/spike-disguise.json"
        ))
        .expect("invalid spike-disguise content")
    });

#[test]
fn loads_spike_disguise() {
    assert!(SPIKE_DISGUISE.seconds > 0);
}
