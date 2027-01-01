//! The Store drawn from the player's own pictures, which these tests make in code.
use super::{super::art, *};
use crate::bevy_shell::{
    game_ui::parts::{LocalPicture, Picture},
    local_art::{LocalArt, tests::write},
};

/// The home of the Store with a service, which the server sends without a picture.
fn window(folder: Option<&std::path::Path>) -> Result<App, Box<dyn std::error::Error>> {
    Ok(shop(folder, "store:character-name-change")?.0)
}
fn shop(
    folder: Option<&std::path::Path>,
    offer: &str,
) -> Result<(App, Receiver, Outbox), Box<dyn std::error::Error>> {
    let mut app = App::new();
    app.add_plugins((MinimalPlugins, bevy::asset::AssetPlugin::default()))
        .init_asset::<Image>()
        .init_asset::<Font>()
        .init_resource::<InputFocus>();
    if let Some(folder) = folder {
        app.insert_resource(LocalArt::at(folder));
    }
    super::super::super::modal::install(&mut app);
    super::super::super::parts::install(&mut app);
    let (link, mut rx, outbox) = play_channel();
    outbox.bevy_store_initialize();
    link.store_set_open(true);
    assert_eq!(command(&mut rx)?.command_type, browse::COMMAND_TYPE);
    let mut page = page(250);
    page.products[0].offer.offer_key = offer.into();
    page.products[0].artwork = browse::Artwork::default();
    reply(
        &outbox,
        page.encode().map_err(|e| format!("{e:?}"))?,
        CommandStatus::Accepted,
    );
    let mut app = store_app(app, link)?;
    app.update();
    Ok((app, rx, outbox))
}
/// The sizes of the pictures of the folder that are drawn.
fn drawn(app: &mut App) -> Vec<(f32, f32)> {
    app.world_mut()
        .query::<&ImageNode>()
        .iter(app.world())
        .filter_map(|image| image.rect)
        .map(|rect| (rect.width(), rect.height()))
        .collect()
}
fn service() -> Option<LocalPicture> {
    match art::product("store:character-name-change") {
        Picture::Local(picture, _) => Some(picture),
        _ => None,
    }
}

#[test]
fn the_folder_dresses_the_categories_and_a_service() -> ResultTest {
    let folder = tempfile::tempdir()?;
    let home = art::category("featured").ok_or("home")?;
    for picture in [home, art::FOLDED, service().ok_or("service")?] {
        write(folder.path(), picture.art)?;
    }
    let mut app = window(Some(folder.path()))?;
    let shown = drawn(&mut app);
    // The home, the folded cosmetics and the name change; the other files are absent.
    for size in [(13., 13.), (7., 7.), (64., 64.)] {
        assert!(shown.contains(&size), "{size:?} of {shown:?}");
    }
    assert!(text(&mut app).contains("Cosmetics"));
    Ok(())
}

#[test]
fn the_built_in_store_stays_without_the_folder() -> ResultTest {
    let mut app = window(None)?;
    assert_eq!(drawn(&mut app), vec![]);
    assert!(text(&mut app).contains("Cosmetics"));
    Ok(())
}

#[test]
fn only_a_certain_key_has_a_picture() {
    let file = |key| art::category(key).map(|picture| picture.art.file);
    assert_eq!(
        file("consumables.blessings"),
        Some("store/Category_Blessings.png")
    );
    assert_eq!(file("extras.useful-things"), None);
    assert_eq!(art::product("store:prey-wildcard"), Picture::Unknown);
}

/// The part of the gift's strip that is drawn.
fn gift_picture(app: &mut App) -> Option<Rect> {
    app.world_mut()
        .query::<&ImageNode>()
        .iter(app.world())
        .filter_map(|image| image.rect)
        .find(|rect| rect.height() == 108.)
}

/// `onParseStoreGetPurchaseStatus`: a click opens the gift and the Store comes back.
#[test]
fn the_gift_of_a_purchase_opens_with_a_click_and_the_store_comes_back() -> ResultTest {
    use bevy::time::TimeUpdateStrategy;
    use oteryn_client_runtime::cui3::store as wire;
    let folder = tempfile::tempdir()?;
    write(
        folder.path(),
        crate::bevy_shell::local_art::Art::new("images/purchase_animation.png", 1404, 108),
    )?;
    let (mut app, mut rx, outbox) = shop(Some(folder.path()), "store:test")?;
    app.insert_resource(TimeUpdateStrategy::ManualDuration(
        std::time::Duration::from_millis(120),
    ));
    click(&mut app, Kind::Buy)?;
    click(&mut app, Kind::Confirm)?;
    let sent = command(&mut rx)?;
    let request = wire::decode_purchase_request(&sent.payload).map_err(|e| format!("{e:?}"))?;
    let done = wire::encode_purchase_result(&wire::StorePurchaseResult {
        code: wire::StorePurchaseCode::Accepted,
        order_id: Some(request.purchase_request_id),
        operation_id: Some(request.purchase_request_id),
    })
    .map_err(|e| format!("{e:?}"))?;
    reply(&outbox, done, CommandStatus::Accepted);
    for _ in 0..3 {
        app.update();
    }
    assert!(text(&mut app).contains("Transaction successful"));
    // The closed gift waits for the click.
    assert_eq!(gift_picture(&mut app), Some(Rect::new(0., 0., 108., 108.)));
    let gift = app
        .world_mut()
        .query_filtered::<Entity, With<extensions::Gift>>()
        .iter(app.world())
        .next()
        .ok_or("the gift")?;
    app.world_mut().trigger(Activate { entity: gift });
    for _ in 0..5 {
        app.update();
    }
    let opening = gift_picture(&mut app).ok_or("the opening gift")?;
    assert!(opening.min.x >= 4. * 108., "{opening:?}");
    for _ in 0..16 {
        app.update();
    }
    assert!(!text(&mut app).contains("Transaction successful"));
    assert_eq!(gift_picture(&mut app), None);
    Ok(())
}

/// The coin stands behind a price and behind each amount of the history.
#[test]
fn the_history_shows_the_coin_behind_its_amounts() -> ResultTest {
    use oteryn_client_runtime::discovery::store::{
        StoreHistoryEntry, StoreHistoryPage, encode_history_page,
    };
    let folder = tempfile::tempdir()?;
    write(
        folder.path(),
        crate::bevy_shell::local_art::Art::new("images/icon-tibiacoin.png", 12, 12),
    )?;
    let (mut app, mut rx, outbox) = shop(Some(folder.path()), "store:test")?;
    click(&mut app, Kind::History(false))?;
    assert_eq!(command(&mut rx)?.command_type, 501);
    let entry = |number: u8, currency: &str| {
        let mut order_id = [number; 16];
        order_id[6] = 0x70;
        order_id[8] = 0x80;
        StoreHistoryEntry {
            order_id,
            offer_key: "store:test".into(),
            catalog_revision: "1".into(),
            price: 100,
            currency: currency.into(),
            purchased_at_unix_ms: 1234,
        }
    };
    let page = StoreHistoryPage {
        total_pages: None,
        entries: vec![entry(2, "TIBIA_COIN"), entry(1, "COSMETIC_TOKEN")],
        next_page_cursor: String::new(),
    };
    outbox.bevy_purchase_history_reply(&ServerMechanicResponse {
        command_id: 2,
        server_sequence: 2,
        status: CommandStatus::Accepted,
        payload: encode_history_page(&page).map_err(|e| format!("{e:?}"))?,
    });
    app.update();
    app.update();
    let world = app.world_mut();
    let signs: Vec<bool> = world
        .query::<(&Name, &Children)>()
        .iter(world)
        .filter(|(name, _)| name.as_str() == "store.history.row")
        .map(|(_, children)| {
            children.iter().any(|part| {
                world
                    .get::<Name>(part)
                    .is_some_and(|name| name.as_str() == "store.history.coin")
                    && world.get::<Children>(part).is_some()
            })
        })
        .collect();
    // The heading, the purchase with coins and the one with tokens.
    assert_eq!(signs, [false, true, false]);
    assert!(drawn(&mut app).contains(&(12., 12.)));
    Ok(())
}
