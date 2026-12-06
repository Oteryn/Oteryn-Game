use super::*;

#[test]
fn house_catalogue_refusal_reaches_player_feedback() -> Result<(), &'static str> {
    catalogue_refusal(false)
}

#[test]
fn auction_catalogue_refusal_reaches_player_feedback() -> Result<(), &'static str> {
    catalogue_refusal(true)
}

fn catalogue_refusal(auction_order: bool) -> Result<(), &'static str> {
    let mut panel = Panel::default();
    panel.admitted(
        [1, 1, 1, 1, 1, 1, 0x71, 1, 0x81, 1, 1, 1, 1, 1, 1, 1],
        &[49, house::CAPABILITY_HOUSE_AUCTION_ORDER_V1],
    );
    panel.town = "oteryn:content.area.city.thais".into();
    panel.collecting = true;
    let previous_page = panel.page.clone();
    let command = super::super::query(&mut panel, auction_order)?;
    panel.apply(
        &command,
        &GatedCommandResult {
            command_id: 1,
            server_sequence: 1,
            status: CommandStatus::Accepted,
            // HouseResult with Rejected (field 1) and revision zero (field 2).
            payload: vec![8, 2, 16, 0],
        },
    );
    assert_eq!(panel.feedback, "Server refused catalogue");
    assert!(panel.pending.is_none());
    assert!(!panel.collecting);
    assert_eq!(panel.page, previous_page);
    Ok(())
}
