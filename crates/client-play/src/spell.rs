//! Compatibility exports for the spell action-bar feature.
pub use oteryn_client_runtime::spell::{SpellFeedback, cast_selected, feedback_text};
pub use oteryn_client_ui::spell_action_bar::{
    BAR_HEIGHT_PX, BAR_WIDTH_PX, SPELL_SLOTS, SpellHotkeys, fill_px, vitals_bars,
};

#[cfg(bevy_shell)]
mod icon_cells;

#[cfg(bevy_shell)]
pub(crate) fn spoken_icon_cell(name: &str, words: &str) -> Option<u8> {
    icon_cells::spoken_cell(&name.to_ascii_lowercase(), &words.to_ascii_lowercase())
}

#[cfg(bevy_shell)]
pub fn catalogue_icon_cell(entry: &oteryn_session::spell_catalog::SpellCatalogEntry) -> Option<u8> {
    match entry.rune_item {
        Some(item) => icon_cells::rune_cell(item),
        None => spoken_icon_cell(&entry.name, &entry.words),
    }
}

#[cfg(all(any(test, feature = "test-support"), bevy_shell))]
mod icon_tests;
