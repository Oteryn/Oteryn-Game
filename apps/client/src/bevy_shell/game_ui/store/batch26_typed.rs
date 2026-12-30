//! Purchases with typed details: a hireling's name and sex, and a new character name.
use super::*;
use wire::{CHARACTER_NAME_CHANGE_OFFER, COMMAND_TYPE_NAME_INPUT, StoreRefusalReason};

const NAME_INPUT: u32 = 587;
const REFUSAL_REASON: u32 = 802;

/// The Store page of the small offer and this one, which only its details make sellable.
fn page_with(key: &str, title: &str, total: u64) -> TestResult<Vec<u8>> {
    let mut shown = page(total);
    let mut offer = shown.products.first().ok_or("a product")?.clone();
    offer.offer.offer_key = key.into();
    offer.offer.title = title.into();
    offer.offer.price = 150;
    shown.products.push(offer);
    shown.encode().map_err(|error| format!("{error:?}").into())
}

/// The Store of the session on that page.
fn opened(size: [u32; 2], products: &[u8]) -> TestResult<Live> {
    let mut live = Live::new(size, &[STORE, NAME_INPUT, REFUSAL_REASON], &[])?;
    live.client.wait("the Store of the session", |app| {
        Live::play(app).is_some_and(|play| play.link.store_panel().selected)
    })?;
    live.client.press_chord("CTRL+SHIFT+S")?;
    let (id, _) = live.request(browse::COMMAND_TYPE)?;
    live.reply(id, CommandStatus::Accepted, products)?;
    live.reads("Coin balance: 500", window)?;
    Ok(live)
}

/// Scrolls to the field and types over its text.
fn enter(live: &mut Live, what: &str, index: usize, text: &str) -> TestResult {
    live.client.click_scrolled(what, field(index))?;
    live.client.option_type(what, field(index), text)
}

fn press(live: &mut Live, what: &str, kind: Kind) -> TestResult {
    live.client.click_scrolled(what, action(kind))
}

/// The next command is the purchase; returns its number and content.
fn purchase(
    live: &mut Live,
) -> TestResult<(
    u64,
    wire::StorePurchaseRequest,
    Option<wire::StoreHirelingCustomization>,
)> {
    let (id, payload) = live.request(PURCHASE)?;
    let (request, details) = wire::decode_purchase_request_with_hireling(&payload)
        .map_err(|error| format!("{error:?}"))?;
    Ok((id, request, details))
}

/// `purchase_reply` of `dispatch-store` (`gameplay_transport/store.rs`) names the reason; the
/// client then reads the balance again, so a second copy of the purchase would be met first.
fn refuses(live: &mut Live, id: u64, reason: StoreRefusalReason, products: &[u8]) -> TestResult {
    live.reply(
        id,
        CommandStatus::Accepted,
        &wire::encode_refused_purchase(reason),
    )?;
    let (id, _) = live.request(browse::COMMAND_TYPE)?;
    live.reply(id, CommandStatus::Accepted, products)
}

/// `game_store.lua` sends the hireling's name and sex of the purchase dialog.
#[test]
fn a_hireling_is_bought_once_with_the_typed_name_and_the_clicked_sex() -> TestResult {
    scenario(|| {
        for size in SIZES {
            let products = page_with(HIRE_OFFER, "Hireling Apprentice", 500)?;
            let mut live = opened(size, &products)?;
            press(&mut live, "the hireling", Kind::Product(1))?;
            live.reads("Price: 150 TIBIA_COIN", window)?;
            enter(&mut live, "the hireling's name", 0, "Bella Donna")?;
            press(&mut live, "Male", Kind::HirelingSex(1))?;
            press(&mut live, "Female", Kind::HirelingSex(2))?;
            press(&mut live, "the Buy button", Kind::Buy)?;
            live.reads("Name: Bella Donna; sex: Female;", window)?;

            // Cancel keeps the details and sends nothing: the next command is the purchase.
            press(&mut live, "the Cancel button", Kind::Cancel)?;
            press(&mut live, "the Buy button", Kind::Buy)?;
            live.reads("Name: Bella Donna; sex: Female;", window)?;
            press(&mut live, "the Confirm button", Kind::Confirm)?;
            let (id, request, details) = purchase(&mut live)?;
            assert_eq!(
                (
                    request.offer_key.as_str(),
                    request.price,
                    request.requested_name
                ),
                (HIRE_OFFER, 150, None)
            );
            let details = details.ok_or("the hireling's details")?;
            assert_eq!(
                (details.hireling_id, details.name.as_deref(), details.sex),
                (None, Some("Bella Donna"), Some(2))
            );
            refuses(&mut live, id, StoreRefusalReason::LimitReached, &products)?;
            live.reads("This purchase does not fit under your limit.", window)?;
        }
        Ok(())
    })
}

/// Checks the typed name with the server, which only knows its syntax.
fn check(live: &mut Live, name: &str, valid: bool) -> TestResult {
    enter(live, "the new name", 4, name)?;
    press(live, "Check name", Kind::ValidateName)?;
    let (id, payload) = live.request(COMMAND_TYPE_NAME_INPUT)?;
    assert_eq!(payload, name.as_bytes());
    live.reply(id, CommandStatus::Accepted, &[u8::from(valid)])?;
    let shown = if valid {
        "Name syntax is valid"
    } else {
        "Name has invalid syntax"
    };
    live.reads(shown, window)
}

/// Buys the name change after its confirmation; returns the number of the purchase.
fn rename(live: &mut Live, name: &str) -> TestResult<u64> {
    press(live, "the Buy button", Kind::Buy)?;
    live.reads(&format!("New character name: {name}"), window)?;
    press(live, "the Confirm button", Kind::Confirm)?;
    let (id, request, details) = purchase(live)?;
    assert_eq!(
        (
            request.offer_key.as_str(),
            request.requested_name.as_deref(),
            details
        ),
        (CHARACTER_NAME_CHANGE_OFFER, Some(name), None)
    );
    Ok(id)
}

#[test]
fn a_malformed_name_cannot_be_bought_and_a_taken_one_is_replaced_by_the_next() -> TestResult {
    scenario(|| {
        for size in SIZES {
            let products = page_with(CHARACTER_NAME_CHANGE_OFFER, "Character Name Change", 500)?;
            let mut live = opened(size, &products)?;
            press(&mut live, "Character Name Change", Kind::NameChange)?;
            check(&mut live, "Al  Dric", false)?;
            let app = &mut live.client.app;
            let buy = action(Kind::Buy)(app).ok_or("the Buy button")?;
            assert!(app.world().get::<InteractionDisabled>(buy).is_some());

            check(&mut live, "Al Dric", true)?;
            let id = rename(&mut live, "Al Dric")?;
            refuses(
                &mut live,
                id,
                StoreRefusalReason::NameUnavailable,
                &products,
            )?;
            live.reads("The name is taken, reserved or not allowed.", window)?;

            check(&mut live, "Bo Dric", true)?;
            let id = rename(&mut live, "Bo Dric")?;
            let done = wire::encode_purchase_result(&wire::StorePurchaseResult {
                code: wire::StorePurchaseCode::Accepted,
                order_id: Some(QUOTE),
                operation_id: Some(QUOTE),
            })
            .map_err(|error| format!("{error:?}"))?;
            live.reply(id, CommandStatus::Accepted, &done)?;
            live.request(browse::COMMAND_TYPE)?;
            live.reads("Purchase completed.", window)?;
        }
        Ok(())
    })
}
