//! Core part of `gameplay_transport::appearance_change::catalogue`, moved unchanged from `oteryn-gameplay-dispatch`.

use super::*;
use crate::domain::appearance::EarnedCosmetics;

pub fn base(
    content: &NativeCosmeticsView,
    state: &CurrentCharacterAppearance,
) -> (AppearanceSelection<String>, Option<u64>) {
    let unlocks = EarnedCosmetics {
        content,
        facts: &state.earned,
    }
    .with_sex(state.sex);
    if let Some(selected) = &state.selected
        && crate::domain::appearance::validate_selection(
            &selected.selection,
            state.sex,
            content,
            &unlocks,
        )
        .is_ok()
    {
        return (
            selected.selection.clone(),
            Some(selected.committed_character_revision.get()),
        );
    }
    (content.fallback(state.sex), None)
}
