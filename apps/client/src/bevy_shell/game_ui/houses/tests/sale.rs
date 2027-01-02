//! The transfer and the move-out of an own house and the answers to an offered one.
use super::*;

/// The day after `NOW`, which the forms offer first, to its last second.
const TOMORROW: i64 = 1_800_143_999_000;
const BUYER: &str = "Mira Vale";
const OWNER: &str = "cyclopedia.houses.owner";
const PRICE: &str = "cyclopedia.houses.price";
const DAY: &str = "cyclopedia.houses.day";
const OWN_NAME: &str = "Fibula Village 3";

/// The house another player offers to this one.
fn offered() -> HouseSaleRow {
    HouseSaleRow {
        house: TOWER.into(),
        name: "Demon Tower".into(),
        revision: 4,
        owner: "Elara Vale".into(),
        recipient: "Tomas Reed".into(),
        transfer_state: 1,
        due_at_unix_ms: TOMORROW,
        price: 5_000,
        rent: 100_000,
        allowed: 96,
        move_out_state: 0,
    }
}
fn action(action: u8, house: &str, revision: u64) -> HouseSaleRequest {
    HouseSaleRequest {
        action,
        house: house.into(),
        expected_revision: revision,
        due_at_unix_ms: 0,
        recipient: String::new(),
        price: 0,
        after_house: String::new(),
    }
}
fn offer() -> HouseSaleRequest {
    HouseSaleRequest {
        due_at_unix_ms: TOMORROW,
        recipient: BUYER.into(),
        price: 200_000,
        ..action(3, VILLAGE_3, 7)
    }
}
/// The own list with the offered house first and the own house chosen.
fn own_chosen(size: [u32; 2]) -> TestResult<Live> {
    let mut live = opened(size, vec![offered(), own(7)])?;
    lists(&mut live, &["Demon Tower", OWN_NAME])?;
    choose(&mut live, OWN_NAME)?;
    Ok(live)
}
/// Fills the transfer form and asks; the first question is answered with No.
fn asked(size: [u32; 2]) -> TestResult<Live> {
    let mut live = own_chosen(size)?;
    press(&mut live, Act::Transfer)?;
    live.reads("Field must be completed.", window)?;
    assert!(is_disabled(&mut live.client.app, Act::Submit));
    typed(&mut live, OWNER, BUYER)?;
    typed(&mut live, PRICE, "200000")?;
    press(&mut live, Act::Submit)?;
    answer(
        &mut live,
        "You have set the transfer price to 200,000.",
        false,
    )?;
    press(&mut live, Act::Submit)?;
    live.reads("to Mira Vale?", |app| named(app, "Question"))?;
    Ok(live)
}

#[test]
fn a_transfer_offers_the_second_house_on_the_reviewed_terms() -> TestResult {
    scenario(|| {
        for size in SIZES {
            let mut live = asked(size)?;
            answer(&mut live, "2027-01-16, 23:59 UTC", true)?;
            let id = sale(&mut live, &offer())?;
            let promised = HouseSaleRow {
                recipient: BUYER.into(),
                transfer_state: 1,
                due_at_unix_ms: TOMORROW,
                price: 200_000,
                allowed: 16,
                ..own(8)
            };
            own_houses(&mut live, id, vec![offered(), promised], false)?;
            noticed(
                &mut live,
                "You have successfully initiated the transfer of your house.",
            )?;
            live.reads("Pending Transfer", window)?;
            // The offer the server now holds is the one the window takes back.
            press(&mut live, Act::Cancel)?;
            press(&mut live, Act::Submit)?;
            answer(&mut live, "no longer transfer the house to Mira Vale", true)?;
            let id = sale(&mut live, &action(4, VILLAGE_3, 8))?;
            own_houses(&mut live, id, vec![offered(), own(9)], false)?;
            noticed(&mut live, "You have successfully cancelled the transfer.")?;
            assert!(act(&mut live.client.app, Act::Cancel).is_none());
        }
        Ok(())
    })
}

#[test]
fn a_refused_transfer_is_named_and_not_sent_again() -> TestResult {
    scenario(|| {
        for size in SIZES {
            let mut live = asked(size)?;
            answer(&mut live, OWN_NAME, true)?;
            let id = sale(&mut live, &offer())?;
            // `HouseSaleReply::Rejected` of `house_sale_wire`: a recipient without Premium.
            live.reply(id, CommandStatus::Rejected, &[])?;
            noticed(&mut live, "The server refused the action")?;
            // The refusal took the list away, so the tab reads it again by itself.
            let id = sale(&mut live, &HouseSaleRequest::catalogue(String::new()))?;
            own_houses(&mut live, id, vec![offered(), own(7)], false)?;
            lists(&mut live, &["Demon Tower", OWN_NAME])?;
        }
        Ok(())
    })
}

#[test]
fn an_own_house_is_left_and_kept_only_after_the_confirmation() -> TestResult {
    scenario(|| {
        for size in SIZES {
            let mut live = own_chosen(size)?;
            press(&mut live, Act::MoveOut)?;
            let question = "Click on 'Yes' to move out on 2027-01-16, 23:59 UTC.";
            press(&mut live, Act::Submit)?;
            answer(&mut live, question, false)?;
            press(&mut live, Act::Submit)?;
            answer(&mut live, question, true)?;
            let wanted = HouseSaleRequest {
                due_at_unix_ms: TOMORROW,
                ..action(1, VILLAGE_3, 7)
            };
            let id = sale(&mut live, &wanted)?;
            let leaving = HouseSaleRow {
                due_at_unix_ms: TOMORROW,
                allowed: 4,
                move_out_state: 1,
                ..own(8)
            };
            own_houses(&mut live, id, vec![offered(), leaving], false)?;
            noticed(&mut live, "You have successfully initiated your move out.")?;
            // `cancelMoveOut` asks at once, without a form.
            press(&mut live, Act::KeepHouse)?;
            answer(&mut live, "You will no longer move out on", true)?;
            let id = sale(&mut live, &action(2, VILLAGE_3, 8))?;
            own_houses(&mut live, id, vec![offered(), own(9)], false)?;
            noticed(&mut live, "You will keep the house.")?;
            assert!(act(&mut live.client.app, Act::KeepHouse).is_none());
        }
        Ok(())
    })
}

#[test]
fn an_offered_house_is_accepted_and_given_back_after_the_confirmation() -> TestResult {
    scenario(|| {
        for size in SIZES {
            let mut live = opened(size, vec![offered(), own(7)])?;
            choose(&mut live, "Demon Tower")?;
            // The house of another player cannot be left.
            assert!(act(&mut live.client.app, Act::MoveOut).is_none());
            press(&mut live, Act::Accept)?;
            press(&mut live, Act::Submit)?;
            answer(&mut live, "offered by Elara Vale", true)?;
            let id = sale(&mut live, &action(5, TOWER, 4))?;
            let accepted = HouseSaleRow {
                revision: 5,
                transfer_state: 2,
                allowed: 64,
                move_out_state: 1,
                ..offered()
            };
            own_houses(&mut live, id, vec![accepted, own(7)], false)?;
            noticed(&mut live, "You have successfully accepted the transfer.")?;
            press(&mut live, Act::Reject)?;
            press(&mut live, Act::Submit)?;
            answer(&mut live, "reject the transfer", true)?;
            let id = sale(&mut live, &action(6, TOWER, 5))?;
            own_houses(&mut live, id, vec![own(7)], false)?;
            lists(&mut live, &[OWN_NAME])?;
        }
        Ok(())
    })
}

/// The tab opens with the player's own houses and turns their pages by the lines of the list.
#[test]
fn house_browser_opens_owned_and_incoming_catalogue() -> TestResult {
    scenario(|| {
        for size in SIZES {
            let mut live = admitted(size)?;
            open(&mut live);
            let first = HouseSaleRequest::catalogue(String::new());
            let id = sale(&mut live, &first)?;
            own_houses(&mut live, id, vec![offered()], true)?;
            lists(&mut live, &["Demon Tower", "Next houses"])?;
            assert_eq!(chosen(&mut live.client.app, TOWNS), "Own Houses");
            choose(&mut live, "Next houses")?;
            let id = sale(&mut live, &HouseSaleRequest::catalogue(TOWER.into()))?;
            own_houses(&mut live, id, vec![own(7)], false)?;
            lists(&mut live, &["Previous houses", OWN_NAME])?;
            choose(&mut live, "Previous houses")?;
            sale(&mut live, &first)?;
        }
        Ok(())
    })
}

/// A day that is over, or that the month does not have, is named and cannot be sent.
#[test]
fn house_browser_reviews_and_confirms_transfer() -> TestResult {
    let [year, month, day] = [0, 1, 30];
    let date = Date {
        base: 2027,
        year,
        month,
        day,
    };
    assert_eq!(date.text(), "2027-02-31 23:59:59 UTC");
    assert!(date.due(NOW).is_none());
    scenario(|| {
        let mut live = own_chosen(SIZES[0])?;
        press(&mut live, Act::Transfer)?;
        typed(&mut live, OWNER, BUYER)?;
        typed(&mut live, PRICE, "200000")?;
        pick(&mut live, DAY, "15")?;
        live.reads("Select a date in the future!", window)?;
        assert!(is_disabled(&mut live.client.app, Act::Submit));
        pick(&mut live, DAY, "20")?;
        live.client.wait("a date that can be sent", |app| {
            !is_disabled(app, Act::Submit)
        })?;
        press(&mut live, Act::Submit)?;
        answer(&mut live, "2027-01-20, 23:59 UTC", true)?;
        let wanted = HouseSaleRequest {
            due_at_unix_ms: TOMORROW + 4 * 24 * HOUR,
            ..offer()
        };
        sale(&mut live, &wanted)?;
        Ok(())
    })
}

/// Another town closes the form of a transfer; nothing of it is sent.
#[test]
fn pr3822_house_catalogue_next_disarms_a_reviewed_transfer() -> TestResult {
    scenario(|| {
        let mut live = own_chosen(SIZES[0])?;
        press(&mut live, Act::Transfer)?;
        typed(&mut live, OWNER, BUYER)?;
        pick(&mut live, TOWNS, "Thais")?;
        town(&mut live, &[auction(TOWER)])?;
        assert!(act(&mut live.client.app, Act::Submit).is_none());
        lists(&mut live, &["Demon Tower"])?;
        pick(&mut live, TOWNS, "Own Houses")?;
        sale(&mut live, &HouseSaleRequest::catalogue(String::new()))?;
        Ok(())
    })
}

#[test]
fn house_browser_clears_ownership_error_on_reopen() -> TestResult {
    scenario(|| {
        let mut live = asked(SIZES[0])?;
        answer(&mut live, OWN_NAME, true)?;
        let id = sale(&mut live, &offer())?;
        live.reply(id, CommandStatus::Rejected, &[])?;
        noticed(&mut live, "The server refused the action")?;
        let query = HouseSaleRequest::catalogue(String::new());
        let id = sale(&mut live, &query)?;
        own_houses(&mut live, id, vec![own(7)], false)?;
        live.client
            .option_press("Close", |app| button_captioned(app, "Close"))?;
        live.client
            .wait("the closed window", |app| window(app).is_none())?;
        open(&mut live);
        let id = sale(&mut live, &query)?;
        own_houses(&mut live, id, vec![own(7)], false)?;
        lists(&mut live, &[OWN_NAME])?;
        assert_eq!(reads(&mut live.client.app, NOTICE), "");
        Ok(())
    })
}

/// A house that the boxes above the list leave out is still owned.
#[test]
fn a_filter_never_says_that_the_player_owns_no_house() -> TestResult {
    scenario(|| {
        let mut live = opened(SIZES[0], vec![own(7)])?;
        lists(&mut live, &[OWN_NAME])?;
        pick(&mut live, STATE, "Auctioned")?;
        live.reads("No houses found.", window)
    })
}

/// The server refuses the first list of the player's own houses.
#[test]
fn a_refused_list_of_own_houses_says_so() -> TestResult {
    scenario(|| {
        let mut live = admitted(SIZES[0])?;
        open(&mut live);
        let id = sale(&mut live, &HouseSaleRequest::catalogue(String::new()))?;
        live.reply(id, CommandStatus::Rejected, &[])?;
        live.reads("The server refused the action", window)
    })
}
