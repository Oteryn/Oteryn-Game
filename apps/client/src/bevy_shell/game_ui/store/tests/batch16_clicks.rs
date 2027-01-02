//! The Store opened over a real session: its home, a category, a search and a refused category.
use super::super::{Field, Overlay};
use crate::bevy_shell::{
    click_harness::{
        SIZES, TestResult,
        player_keys::{PlayerKey, button_captioned},
        scenario,
    },
    game_ui::live_client_tests::Live,
};
use bevy::{prelude::*, text::EditableText};
use oteryn_client_runtime::cui3::{
    refusal_detail::{
        CAPABILITY_COMMAND_REFUSAL_DETAIL_V1, CAPABILITY_REFUSAL_DETAIL_V1, RefusalDetail,
        append_command_refusal_detail,
    },
    store::{
        CAPABILITY_STORE_V1, StoreOffer,
        browse::{
            Artwork, Banners, CAPABILITY_HOME_V1, COMMAND_TYPE, COMMAND_TYPE_BANNERS,
            COMMAND_TYPE_RECENT, Category, Page, Product,
        },
    },
};

pub(super) const CAPABILITIES: [u32; 4] = [
    CAPABILITY_REFUSAL_DETAIL_V1,
    CAPABILITY_STORE_V1,
    CAPABILITY_HOME_V1,
    CAPABILITY_COMMAND_REFUSAL_DETAIL_V1,
];

/// The query of a first page in the order of popularity, written out byte by byte.
fn query(category: &str, search: &str) -> TestResult<Vec<u8>> {
    let mut bytes = b"SBQ2".to_vec();
    for text in [category, search] {
        bytes.extend(u16::try_from(text.len())?.to_le_bytes());
        bytes.extend(text.as_bytes());
    }
    // The order and an empty cursor.
    bytes.extend([0, 0, 0]);
    Ok(bytes)
}

/// An offer of `rulesets/economy/store` with its artwork: an item is of kind 1, a mount of 3.
fn product(category: &str, key: &str, title: &str, price: u64, artwork: (u8, u32)) -> Product {
    Product {
        details: None,
        category: category.into(),
        revision: "1".into(),
        offer: StoreOffer {
            offer_key: format!("store:{key}"),
            title: title.into(),
            price,
            currency: "TIBIA_COIN".into(),
        },
        artwork: Artwork {
            kind: artwork.0,
            looks: [artwork.1; 2],
        },
    }
}

fn skull() -> Product {
    let art = (3, 1687);
    product(
        "cosmetics.mounts",
        "mount:corpsefire-skull",
        "Corpsefire Skull",
        750,
        art,
    )
}

fn potion() -> Product {
    let art = (1, 266);
    product(
        "consumables.potions",
        "health-potion-125",
        "125x Health Potion",
        6,
        art,
    )
}

fn weapons() -> [Product; 2] {
    [
        ("exercise-axe", "Exercise Axe", 25, 28_553),
        ("lasting-exercise-rod", "Lasting Exercise Rod", 720, 35_289),
    ]
    .map(|(key, title, price, look)| {
        let category = "consumables.exercise-weapons";
        product(category, key, title, price, (1, look))
    })
}

/// `dispatch-store`, `gameplay_transport/store/browse.rs`, sends the categories of the products
/// it knows together with those that the query found.
fn page(products: Vec<Product>) -> TestResult<Vec<u8>> {
    let categories = [
        ("featured", "", "Home"),
        ("boosts", "", "Boosts"),
        ("consumables", "", "Consumables"),
        (
            "consumables.exercise-weapons",
            "consumables",
            "Exercise Weapons",
        ),
        ("consumables.potions", "consumables", "Potions"),
        ("cosmetics", "", "Cosmetics"),
        ("cosmetics.mounts", "cosmetics", "Mounts"),
        ("extras", "", "Extras"),
        ("premium-time", "", "Premium Time"),
    ]
    .map(|(key, parent, title)| Category {
        key: key.into(),
        parent: parent.into(),
        title: title.into(),
    })
    .to_vec();
    let page = Page {
        categories,
        products,
        next: String::new(),
        total: 250,
        transferable: 0,
        transferable_known: false,
    };
    Ok(page.encode().map_err(|error| format!("{error:?}"))?)
}

/// The home asks for the recent offers and then for its pictures.
fn home(live: &mut Live) -> TestResult {
    home_in(live, "Recently Added", "750 coins")
}

/// The home with its heading and the price in the player's language.
pub(super) fn home_in(live: &mut Live, heading: &str, price: &str) -> TestResult {
    let recent = query("featured", "")?;
    let id = live.asks_for("the recent offers", COMMAND_TYPE_RECENT, &recent)?;
    live.server.accept(id, &page(vec![skull()])?)?;
    let id = live.asks_for("the pictures", COMMAND_TYPE_BANNERS, &[])?;
    // `banners` of the same server file, from `content/services/hireling-artwork.json`.
    let banners = Banners {
        delay_seconds: 10,
        images: vec![
            "home/banner_armouredarcher.png".into(),
            "home/banner_podiumoftenacity.png".into(),
        ],
    };
    let banners = banners.encode().map_err(|error| format!("{error:?}"))?;
    live.server.accept(id, &banners)?;
    live.shows(heading)?;
    live.shows("Corpsefire Skull")?;
    live.shows(price)
}

fn press(live: &mut Live, caption: &str) -> TestResult {
    live.client
        .click_scrolled(caption, |app| button_captioned(app, caption))
}

/// Whether the Store window itself shows a text with this part. A refusal is also a screen
/// message and a chat line, and those stay.
fn window_says(app: &mut App, part: &str) -> bool {
    let world = app.world_mut();
    let mut open: Vec<Entity> = world
        .query_filtered::<Entity, With<Overlay>>()
        .iter(world)
        .collect();
    while let Some(entity) = open.pop() {
        if world
            .get::<Text>(entity)
            .is_some_and(|text| text.0.contains(part))
        {
            return true;
        }
        if let Some(children) = world.get::<Children>(entity) {
            open.extend(children.iter());
        }
    }
    false
}

/// The search field above the products.
fn search_field(app: &mut App) -> Option<Entity> {
    let world = app.world_mut();
    world
        .query::<(Entity, &Field)>()
        .iter(world)
        .find_map(|(entity, field)| (field.0 == super::super::SEARCH).then_some(entity))
}

#[test]
fn a_category_and_a_search_replace_the_rows_and_home_brings_the_recent_offers_back() -> TestResult {
    scenario(|| {
        for size in SIZES {
            let mut live = Live::opened_by(size, "store", &CAPABILITIES, &[])?;
            home(&mut live)?;
            live.shows("Coin balance: 250")?;

            press(&mut live, "Consumables")?;
            let category = query("consumables", "")?;
            let id = live.asks_for("the consumables", COMMAND_TYPE, &category)?;
            let [axe, rod] = weapons();
            live.server.accept(id, &page(vec![axe, potion(), rod])?)?;
            live.shows("Health Potion")?;
            live.shows("125x  6 coins")?;
            assert!(!live.says("Recently Added"), "the heading of the home");
            assert!(!live.says("Corpsefire Skull"), "an offer of the home");

            live.client
                .option_type("the search", search_field, "exercise")?;
            // Enter searches, and a search looks through the whole Store.
            live.client.player_key(PlayerKey::ENTER)?;
            let found = query("featured", "exercise")?;
            let id = live.asks_for("the found offers", COMMAND_TYPE, &found)?;
            live.server.accept(id, &page(weapons().to_vec())?)?;
            live.client.wait("the potion has gone", |app| {
                !window_says(app, "Health Potion")
            })?;
            live.shows("Lasting Exercise Rod")?;
            live.shows("720 coins")?;

            // A category shows all of its products again.
            press(&mut live, "Boosts")?;
            let boosts = query("boosts", "")?;
            let id = live.asks_for("the boosts", COMMAND_TYPE, &boosts)?;
            let mut refusal = Vec::new();
            append_command_refusal_detail(
                &mut refusal,
                &CAPABILITIES,
                RefusalDetail::CatalogueUnavailable,
            );
            live.server.refuse(id, &refusal)?;
            live.shows("The Store catalogue is currently unavailable")?;
            live.client.wait("the refusal in the window", |app| {
                window_says(app, "The Store catalogue is currently unavailable")
            })?;

            press(&mut live, "Home")?;
            home(&mut live)?;
            assert!(!live.says("Lasting Exercise Rod"), "an offer of the search");
            assert!(
                !window_says(&mut live.client.app, "currently unavailable"),
                "the refusal of the last query"
            );
            let field = search_field(&mut live.client.app).ok_or("the search")?;
            let typed = live.client.app.world().get::<EditableText>(field);
            assert!(
                typed.is_some_and(|field| field.value().to_string().is_empty()),
                "the old search"
            );
        }
        Ok(())
    })
}
