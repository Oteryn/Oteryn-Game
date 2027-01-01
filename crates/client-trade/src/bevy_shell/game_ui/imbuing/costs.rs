//! Costs reflect the accepted shrine contract; never infer a wallet or sell protection.
use super::*;

pub fn summary(panel: &ImbuePanel, selected: Option<usize>) -> String {
    let mut text = String::new();
    let Some(offer) = selected
        .filter(|index| *index == panel.offer)
        .and_then(|index| panel.window.as_ref()?.offers.get(index))
    else {
        text.push_str(localized(
            "Select an imbuement to review its apply cost and success chance.",
            "Wybierz nasycenie, aby sprawdzić koszt i szansę powodzenia.",
        ));
        text.push('\n');
        text.push_str(&notes(panel));
        return text;
    };
    text.push_str(&effects::description(offer.family, offer.tier));
    text.push('\n');
    text.push_str(&shrine_format!(
        "Apply total: {} gold + required materials{}\n",
        "Koszt nasycenia: {} szt. złota i wymagane materiały{}\n",
        offer.gold,
        if offer.requires_premium {
            localized(" (premium required)", " (wymagane konto premium)")
        } else {
            ""
        },
    ));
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
        text.push_str(&shrine_format!(
            "Success: {chance}% — failure: {}%\n",
            "Szansa powodzenia: {chance}% — ryzyko niepowodzenia: {}%\n",
            100u8.saturating_sub(chance)
        ));
    } else {
        // IMBUE_FORGE0 R2: legacy sessions always succeed without protection.
        text.push_str(localized(
            "Success: 100% (standard session rules)\n",
            "Szansa powodzenia: 100% (standardowe zasady sesji)\n",
        ));
    }
    text.push_str(if quote.is_some() {
        localized(
            "Material quantities below are requirements, not your available stock.",
            "Poniżej podano wymagane ilości materiałów. Stan plecaka może być inny.",
        )
    } else if panel.details_pending.is_some() {
        localized(
            "Loading material requirements…",
            "Wczytywanie listy wymaganych materiałów…",
        )
    } else {
        localized(
            "Material requirements are unavailable in this session.",
            "Lista wymaganych materiałów jest niedostępna w tej sesji.",
        )
    });
    text.push('\n');
    text.push_str(&notes(panel));
    text
}

/// What this session does not tell or sell.
fn notes(panel: &ImbuePanel) -> String {
    let mut text = String::new();
    if !panel.affordability_selected {
        text.push_str(localized(
            "Balance: not supplied by this session; affordability is checked by the server.\n",
            "Saldo jest niedostępne w tej sesji. Serwer sprawdzi, czy masz dość złota.\n",
        ));
    }
    text.push_str(localized(
        "Protection: unavailable in this session; no protection charge.",
        "Ochrona jest niedostępna w tej sesji. Nie pobieramy za nią opłaty.",
    ));
    text
}
