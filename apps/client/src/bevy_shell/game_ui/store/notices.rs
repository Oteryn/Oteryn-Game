//! The boxes over the Store and the steps that follow a server answer without a click.
use super::*;

/// The box that is open, if no question or dialog is.
pub(super) enum Notice {
    Processing,
    /// The server has not settled the purchase: only the same request may go out again.
    Unresolved(String),
    Purchase(String),
    /// True while the same gift may still be confirmed again.
    Gift(String, bool),
}
pub(super) fn current(state: &State, panel: &StorePanel) -> Option<Notice> {
    let feedback = panel.feedback.clone().unwrap_or_default();
    if panel.confirmed_purchase.is_some() {
        if panel.hireling_modal_id.is_some() {
            return None;
        }
        return if panel.pending && !panel.background {
            (!state.processing_hidden).then_some(Notice::Processing)
        } else {
            Some(Notice::Unresolved(feedback))
        };
    }
    if state.bought {
        let mut text = panel
            .purchase
            .as_ref()
            .map(|result| store::purchase_notice(result.code).to_owned())
            .unwrap_or_default();
        if !feedback.is_empty() && feedback != text {
            if !text.is_empty() {
                text.push('\n');
            }
            text.push_str(&feedback);
        }
        if !text.is_empty() {
            return Some(Notice::Purchase(text));
        }
    }
    (state.gift_notice && panel.gift.pending.is_none())
        .then(|| Notice::Gift(feedback, panel.gift.confirmed.is_some()))
}
/// What Escape closes first.
pub(super) fn escape(state: &State) -> Kind {
    if state.confirmation.is_some() || state.dialog != Dialog::None {
        return Kind::Cancel;
    }
    let notice = state
        .seen
        .as_ref()
        .and_then(|seen| current(state, &seen.store));
    match notice {
        None | Some(Notice::Unresolved(_)) => Kind::Close,
        Some(_) => Kind::Dismiss,
    }
}
/// The rename is bought when the server accepts its name, and a gift is confirmed when the
/// server's quote names the same recipient and amount: OTClient asks nothing in between.
pub(super) fn advance(
    owner: &HostOwner,
    state: &mut State,
    panel: &StorePanel,
    fields: &Query<(Entity, &Field, &EditableText)>,
) -> bool {
    let Some(play) = owner
        .play
        .as_ref()
        .filter(|_| idle(panel) && !owner.input_locked())
    else {
        return false;
    };
    if state
        .key
        .is_none_or(|key| key.generation != owner.generation())
    {
        return false;
    }
    if let Some(name) = state.renaming.take() {
        let typed = fields
            .iter()
            .find_map(|(_, field, text)| (field.0 == NEW_NAME).then(|| text.value().to_string()));
        let valid = matches!(&panel.name_input,
            Some((checked, store::NameInputStatus::Valid)) if *checked == name);
        if valid
            && state.dialog == Dialog::Rename
            && typed.as_ref() == Some(&name)
            && store::is_name_change(panel)
            && offers::buy_enabled(panel, &state.fields)
            && let Some(quote) = store::confirmation_quote(panel)
            && play.link.store_confirm_purchase(&quote, "", "", "")
        {
            state.dialog = Dialog::None;
            state.bought = true;
            return true;
        }
    }
    match state.gifting.take() {
        Some(Gifting::Quote) if panel.gift.quote.is_some() && panel.gift_reviewed.is_some() => {
            state.gifting = Some(Gifting::Transfer);
            if play.link.coin_gift_control(1, panel.gift_fields.clone()) {
                return true;
            }
            state.gifting = None;
            state.gift_notice = true;
        }
        Some(_) => state.gift_notice = true,
        None => {}
    }
    false
}
