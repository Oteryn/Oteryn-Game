//! The Store as OTClient's `game_store` shows it, with the pointer and the keyboard on a real
//! session: folded categories, pictures, amounts of one product, the order and the boxes.
use super::{super::offers, *};
use crate::bevy_shell::{
    click_harness::{SIZES, TestResult, player_keys::button_captioned, scenario},
    game_ui::{live_client_tests::Live, parts::HoverText, projection::ItemArtwork},
};

const STORE: u32 = 154;
const PURCHASE: u32 = 185;
/// Tibia's health potion.
const POTION: u16 = 266;
const RED: Color = Color::srgb_u8(211, 60, 60);

pub(super) fn action(kind: Kind) -> impl Fn(&mut App) -> Option<Entity> {
    move |app| {
        let world = app.world_mut();
        world
            .query::<(Entity, &Action)>()
            .iter(world)
            .find_map(|(entity, action)| (action.kind == kind).then_some(entity))
    }
}

/// Two amounts of one potion, the larger one too dear, and an outfit.
fn stock() -> browse::Page {
    let mut stock = page(1_250);
    let Some(first) = stock.products.pop() else {
        return stock;
    };
    for (key, title, price, kind, look) in [
        (
            "store:potion-125",
            "125x Health Potion",
            6,
            1,
            u32::from(POTION),
        ),
        (
            "store:potion-300",
            "300x Health Potion",
            9_000,
            1,
            u32::from(POTION),
        ),
        ("store:outfit:mage", "Full Mage Outfit", 1_000, 2, 130),
    ] {
        let mut product = first.clone();
        product.offer.offer_key = key.into();
        product.offer.title = title.into();
        product.offer.price = price;
        product.artwork = browse::Artwork {
            kind,
            looks: [look; 2],
        };
        stock.products.push(product);
    }
    stock
}

fn encoded(page: &browse::Page) -> TestResult<Vec<u8>> {
    page.encode().map_err(|error| format!("{error:?}").into())
}

/// The next query of the products, answered with the page.
fn browsed(live: &mut Live, page: &browse::Page) -> TestResult<browse::Query> {
    let (id, payload) = live.request(browse::COMMAND_TYPE)?;
    live.reply(id, CommandStatus::Accepted, &encoded(page)?)?;
    browse::Query::decode(&payload).map_err(|error| format!("{error:?}").into())
}

pub(super) fn opened(size: [u32; 2]) -> TestResult<Live> {
    let mut live = Live::opened_by(size, "store", &[STORE], &[])?;
    browsed(&mut live, &stock())?;
    live.shows("Coin balance: 1,250")?;
    Ok(live)
}

fn press(live: &mut Live, caption: &str) -> TestResult {
    live.client
        .click_scrolled(caption, |app| button_captioned(app, caption))
}

fn color_of(app: &mut App, words: &str) -> Option<Color> {
    let world = app.world_mut();
    world
        .query::<(&Text, &TextColor)>()
        .iter(world)
        .find_map(|(text, color)| (text.0 == words).then_some(color.0))
}

#[test]
fn a_product_shows_its_picture_and_its_amounts_without_any_key() -> TestResult {
    scenario(|| {
        for size in SIZES {
            let mut live = opened(size)?;
            for part in ["Health Potion", "125x  6 coins", "300x  9,000 coins"] {
                live.shows(part)?;
            }
            let app = &mut live.client.app;
            assert_eq!(color_of(app, "125x  6 coins"), Some(Color::WHITE));
            assert_eq!(color_of(app, "300x  9,000 coins"), Some(RED));
            let world = app.world_mut();
            let potions = world
                .query::<&ItemArtwork>()
                .iter(world)
                .filter(|item| item.key.0 == POTION)
                .count();
            assert!(potions >= 2, "the picture in the list and in the details");
            for hidden in ["store:", "server-revision", "TIBIA_COIN"] {
                assert!(!live.says(hidden), "{hidden}");
            }
            // The amount that costs too much cannot be bought, and says why.
            let app = &mut live.client.app;
            let dear = action(Kind::BuyOther(1))(app).ok_or("the larger amount")?;
            assert!(app.world().get::<InteractionDisabled>(dear).is_some());
            let reason = app.world().get::<HoverText>(dear).ok_or("a reason")?;
            assert_eq!(reason.0, "You don't have enough coins");
        }
        Ok(())
    })
}

#[test]
fn a_purchase_asks_waits_and_reports_in_boxes_that_ok_closes() -> TestResult {
    scenario(|| {
        for size in SIZES {
            let mut live = opened(size)?;
            press(&mut live, "Buy 125x")?;
            live.shows("Do you want to buy the product \"Health Potion\" for 6 regular coins?")?;
            // Cancel sends nothing: the next command is the purchase of the second question.
            press(&mut live, "Cancel")?;
            live.client.wait("the question has gone", |app| {
                action(Kind::Confirm)(app).is_none()
            })?;
            press(&mut live, "Buy 125x")?;
            live.client
                .click_scrolled("the Buy of the question", action(Kind::Confirm))?;
            live.shows("Your purchase is being processed")?;
            let (id, payload) = live.request(PURCHASE)?;
            let request =
                wire::decode_purchase_request(&payload).map_err(|error| format!("{error:?}"))?;
            assert_eq!(request.offer_key, "store:potion-125");
            let done = wire::encode_purchase_result(&wire::StorePurchaseResult {
                code: wire::StorePurchaseCode::Accepted,
                order_id: Some(request.purchase_request_id),
                operation_id: Some(request.purchase_request_id),
            })
            .map_err(|error| format!("{error:?}"))?;
            live.reply(id, CommandStatus::Accepted, &done)?;
            let mut poorer = stock();
            poorer.total = 1_244;
            poorer.transferable = 1_244;
            browsed(&mut live, &poorer)?;
            live.shows("Coin balance: 1,244")?;
            live.shows("Transaction successful")?;
            press(&mut live, "Ok")?;
            live.client.wait("the message has gone", |app| {
                action(Kind::Dismiss)(app).is_none()
            })?;
        }
        Ok(())
    })
}

#[test]
fn categories_unfold_and_the_order_is_chosen_in_a_box() -> TestResult {
    scenario(|| {
        for size in SIZES {
            let mut live = opened(size)?;
            let outfits = |app: &mut App| button_captioned(app, "Outfits");
            assert!(outfits(&mut live.client.app).is_none(), "a folded child");
            press(&mut live, "Cosmetics")?;
            assert_eq!(browsed(&mut live, &stock())?.category, "cosmetics");
            press(&mut live, "Outfits")?;
            assert_eq!(browsed(&mut live, &stock())?.category, "cosmetics.outfits");
            // The parent of the chosen category stays open.
            live.client.wait("the child of the open category", |app| {
                outfits(app).is_some()
            })?;

            press(&mut live, "Most Popular First")?;
            press(&mut live, "Lowest Price First")?;
            let sorted = browsed(&mut live, &stock())?;
            assert_eq!(
                (sorted.category.as_str(), sorted.sort),
                ("cosmetics.outfits", 3)
            );
            press(&mut live, "Home")?;
            assert_eq!(browsed(&mut live, &stock())?.category, "featured");
            live.client
                .wait("the folded child", |app| outfits(app).is_none())?;
        }
        Ok(())
    })
}

/// `transferpoints.otui`: too few letters send nothing, and the slider starts at one pack.
#[test]
fn the_transfer_window_needs_a_recipient_and_cancel_closes_it() -> TestResult {
    scenario(|| {
        for size in SIZES {
            let mut live = opened(size)?;
            press(&mut live, "Transfer coins")?;
            live.shows("Transferable Tibia Coins: 1,250")?;
            live.shows("Amount to gift: 25")?;
            press(&mut live, "Gift")?;
            live.shows("Recipient:")?;
            press(&mut live, "Cancel")?;
            live.client.wait("the window has gone", |app| {
                action(Kind::GiftControl(0))(app).is_none()
            })?;
            // Nothing was asked of the server: the next command is this one.
            press(&mut live, "Cosmetics")?;
            assert_eq!(browsed(&mut live, &stock())?.category, "cosmetics");
        }
        Ok(())
    })
}

#[test]
fn only_amounts_of_one_product_share_a_row() {
    assert_eq!(offers::stack("125x Health Potion"), (125, "Health Potion"));
    assert_eq!(offers::stack("20 Prey Wildcards"), (20, "Prey Wildcards"));
    assert_eq!(offers::stack("30 Days of VIP"), (1, "30 Days of VIP"));
    assert_eq!(offers::stack("Mage Outfit"), (1, "Mage Outfit"));
    let groups: Vec<_> = offers::groups(&stock().products)
        .into_iter()
        .map(|group| (group.title, group.members))
        .collect();
    assert_eq!(
        groups,
        [
            ("Health Potion".to_owned(), vec![0, 1]),
            ("Full Mage Outfit".to_owned(), vec![2]),
        ]
    );
}

#[test]
fn history_dates_and_names_are_words_for_the_player() {
    assert_eq!(offers::date(0), "1970-01-01, 00:00:00");
    assert_eq!(offers::date(951_782_399), "2000-02-28, 23:59:59");
    assert_eq!(offers::date(951_868_800), "2000-03-01, 00:00:00");
    assert_eq!(offers::date(1_700_000_000_000), "2023-11-14, 22:13:20");
    let titles = BTreeMap::from([("store:a".to_owned(), "Known".to_owned())]);
    assert_eq!(offers::title(&titles, "store:a"), "Known");
    assert_eq!(
        offers::title(&titles, "store:mount:corpsefire-skull"),
        "Mount Corpsefire Skull"
    );
}

#[test]
fn a_polish_player_reads_and_uses_the_store_in_polish() -> TestResult {
    use oteryn_client_ui::localization::{Language, with_language};
    scenario(|| {
        with_language(Language::Pl, || {
            for size in SIZES {
                let mut home = Live::opened_by(size, "store", &batch16_clicks::CAPABILITIES, &[])?;
                batch16_clicks::home_in(&mut home, "Ostatnio dodane", "750 monet")?;
                assert!(!home.says("Recently Added"), "{size:?}");
                drop(home);
                let mut live = Live::opened_by(size, "store", &[STORE], &[])?;
                browsed(&mut live, &stock())?;
                live.shows("6 monet")?;
                for caption in ["Szukaj", "Historia"] {
                    live.shows(caption)?;
                }
                press(&mut live, "Cosmetics")?;
                browsed(&mut live, &stock())?;
                press(&mut live, "Najpopularniejsze")?;
                press(&mut live, "Najtańsze")?;
                assert_eq!(browsed(&mut live, &stock())?.sort, 3);
                for english in ["Search", "History", "Recently Added", "Lowest Price"] {
                    assert!(!live.says(english), "{size:?} {english}");
                }
            }
            Ok(())
        })
    })
}
