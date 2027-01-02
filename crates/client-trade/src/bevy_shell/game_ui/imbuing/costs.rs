//! The line under the imbuements: what the chosen one does and how likely it is to succeed.
use super::*;

pub fn summary(panel: &ImbuePanel, selected: Option<usize>) -> String {
    let Some(offer) = selected
        .filter(|index| *index == panel.offer)
        .and_then(|index| panel.window.as_ref()?.offers.get(index))
    else {
        return String::new();
    };
    let mut text = effects::description(offer.family, offer.tier);
    let quote = panel
        .details
        .as_ref()
        .filter(|details| Some(details.item) == panel.item)
        .and_then(|details| {
            details
                .quotes
                .iter()
                .find(|quote| quote.family == offer.family && quote.tier == offer.tier)
        });
    let chance = oteryn_client_ui::imbuement_success_chance::success_percent(panel, panel.offer)
        .or_else(|| quote.map(|quote| quote.success_percent));
    if let Some(chance) = chance {
        if !text.is_empty() && !text.ends_with('.') {
            text.push('.');
        }
        text.push_str(&shrine_format!(
            " Success rate: {chance}%.",
            " Szansa powodzenia: {chance}%."
        ));
    }
    text.trim_start().to_owned()
}
