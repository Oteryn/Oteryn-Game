use super::{PlayerTradePanel, player_trade};

/// Retain the full authoritative trade projection for presentation and bound actions.
pub fn apply_projection(panel: &mut PlayerTradePanel, state: &player_trade::State) {
    if matches!(state.phase, 1..=3)
        && !panel
            .state
            .as_ref()
            .is_some_and(|state| matches!(state.phase, 1..=3))
    {
        panel.show_requested = true;
    }
    panel.state = Some(state.clone());
    panel.feedback = None;
    if matches!(state.phase, 1..=3) {
        panel.partner = state.partner;
        // A choice made for another partner must not be offered into this trade.
        if panel
            .offer
            .is_some_and(|(partner, _)| Some(partner) != state.partner)
        {
            panel.offer = None;
        }
    } else {
        panel.offer = None;
        panel.partner = None;
    }
}

#[cfg(test)]
#[test]
fn gap_0590_player_trade_artwork_retains_both_offers_and_contents() {
    let own = player_trade::Offer {
        definition: 17,
        count: 1,
        sub_type: 7,
        appearance_id: std::num::NonZeroU16::new(3031),
    };
    let counter = player_trade::Offer {
        appearance_id: std::num::NonZeroU16::new(3035),
        ..own
    };
    let state = player_trade::State {
        phase: 2,
        reason: 0,
        trade_id: Some([3; 16]),
        partner: Some(super::EntityRef {
            identity: [4; 16],
            generation: 1,
        }),
        own: Some(own),
        counter: Some(counter),
        contents: [
            vec![player_trade::ContentsItem {
                item: own,
                parent: None,
                name: "gold coin".into(),
            }],
            vec![player_trade::ContentsItem {
                item: counter,
                parent: None,
                name: "platinum coin".into(),
            }],
        ],
        ..Default::default()
    };
    let mut panel = PlayerTradePanel::default();
    apply_projection(&mut panel, &state);
    assert!(panel.show_requested);
    assert_eq!(panel.state.as_ref(), Some(&state));
}

#[cfg(test)]
#[test]
fn an_active_trade_drops_an_offer_chosen_for_another_partner() {
    let entity = |id| super::EntityRef {
        identity: [id; 16],
        generation: 1,
    };
    let state = player_trade::State {
        phase: 1,
        partner: Some(entity(4)),
        ..Default::default()
    };
    let mut panel = PlayerTradePanel {
        offer: Some((entity(5), 1)),
        ..Default::default()
    };
    apply_projection(&mut panel, &state);
    assert_eq!(panel.offer, None);
    panel.offer = Some((entity(4), 1));
    apply_projection(&mut panel, &state);
    assert_eq!(panel.offer, Some((entity(4), 1)));
}
