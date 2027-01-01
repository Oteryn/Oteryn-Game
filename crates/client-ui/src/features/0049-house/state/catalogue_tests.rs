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

const WORLD: [u8; 16] = [1, 1, 1, 1, 1, 1, 0x71, 1, 0x81, 1, 1, 1, 1, 1, 1, 1];

fn one_house(capabilities: &[u32]) -> Panel {
    let mut panel = Panel::default();
    panel.admitted(WORLD, capabilities);
    panel.town = "oteryn:content.area.city.thais".into();
    panel.page.rows.push(house::Row {
        house: "oteryn:house.test".into(),
        acl_revision: 7,
        ..Default::default()
    });
    panel
}

fn settle(panel: &mut Panel, command: &FeatureCommand, status: CommandStatus, payload: Vec<u8>) {
    panel.apply(
        command,
        &GatedCommandResult {
            command_id: 1,
            server_sequence: 1,
            status,
            payload,
        },
    );
}

/// A saved member list raises the access revision; the loaded guild selectors stay savable.
#[test]
fn crv10_guild_selectors_save_directly_after_a_member_save() -> Result<(), &'static str> {
    let mut panel = one_house(&[
        49,
        house::CAPABILITY_HOUSE_GUILD_ACL_V1,
        house::CAPABILITY_HOUSE_GUILD_ACL_SNAPSHOT_V1,
    ]);
    let read = super::super::read_acl(&mut panel, house::HouseAclSelector::Guest)?;
    let snapshot = house::encode_house_acl_snapshot(&house::HouseAclSnapshot {
        member_names: Vec::new(),
        revision: 8,
        members: vec![WORLD],
        guild_selectors: Some(Vec::new()),
    })
    .map_err(|_| "snapshot encoding")?;
    settle(&mut panel, &read, CommandStatus::Accepted, snapshot);
    assert_eq!(panel.page.rows[0].acl_revision, 8);
    let save = super::super::request(&mut panel, Some(&house::Action::Guests(vec![WORLD])), false)?;
    // HouseResult Ok (field 1) with the next access revision (field 2).
    settle(
        &mut panel,
        &save,
        CommandStatus::Accepted,
        vec![8, 1, 16, 9],
    );
    assert_eq!(panel.page.rows[0].acl_revision, 9);
    let guild = super::super::replace_guild_acl(&mut panel, false, &["*@Test Guild"])?;
    assert_eq!(panel.pending, Some(guild));

    // A snapshot the save did not start from stays stale.
    panel.pending = None;
    panel.pending_acl = false;
    panel.page.rows[0].acl_revision = 12;
    let save = super::super::request(&mut panel, Some(&house::Action::Guests(vec![WORLD])), false)?;
    settle(
        &mut panel,
        &save,
        CommandStatus::Accepted,
        vec![8, 1, 16, 13],
    );
    assert!(super::super::replace_guild_acl(&mut panel, false, &["*@Test Guild"]).is_err());
    Ok(())
}

/// The list refresh behind an accepted bid is not what the player asked for.
#[test]
fn crv10_refused_bid_refresh_keeps_the_accepted_bid_message() -> Result<(), &'static str> {
    for (status, payload) in [
        (CommandStatus::Rejected, Vec::new()),
        // HouseResult Rejected instead of a page.
        (CommandStatus::Accepted, vec![8, 2, 16, 0]),
    ] {
        let mut panel = one_house(&[49]);
        let bid = super::super::request(&mut panel, Some(&house::Action::Bid(500)), false)?;
        settle(&mut panel, &bid, CommandStatus::Accepted, vec![8, 1, 16, 2]);
        let accepted = panel.feedback.clone();
        assert_eq!(accepted, "House updated");
        let refresh = super::super::query(&mut panel, false)?;
        panel.bid_refresh = Some(("oteryn:house.test".into(), refresh.clone()));
        settle(&mut panel, &refresh, status, payload);
        assert_eq!(panel.feedback, accepted, "{status:?}");
        assert!(panel.pending.is_none());
    }
    Ok(())
}
