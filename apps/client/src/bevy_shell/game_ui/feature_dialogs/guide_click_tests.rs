//! Every category, article and topic of the player guide under the mouse in the whole client.
use super::super::notices::NoticeText;
use super::{Browse, Topic};
use crate::bevy_shell::{
    HostOwner,
    click_harness::{Client, SIZES, TestResult, scenario},
    ui::toolbar::grid::ControlButton,
};
use bevy::prelude::*;

/// Each category, its articles and what only that article says.
const PAGES: [(&str, [(&str, &str); 2]); 4] = [
    (
        "Major Updates",
        [
            ("Daily rewards", "grants the day's rewards in one step"),
            ("Weapon Proficiency", "introduced weapon proficiency"),
        ],
    ),
    (
        "Client Features",
        [
            ("Outfit editor", "to change your appearance"),
            ("Battle List", "shows nearby creatures"),
        ],
    ),
    (
        "Useful Info",
        [
            ("Event calendar", "choose Calendar"),
            ("The Store", "before confirming a purchase"),
        ],
    ),
    (
        "Support",
        [
            ("Support tickets", "about an account or game issue"),
            ("Bug Reporting", "what you expected to happen"),
        ],
    ),
];

/// The topics of the first category and what only that topic says.
const TOPICS: [(&str, &str); 4] = [
    ("Movement", "click a reachable map tile to move"),
    ("Combat", "Choose attack, balanced or defensive stance"),
    ("Inventory", "Drag items to move them"),
    ("Quests and help", "Open Journal with Ctrl+J"),
];

/// The guide's shown buttons of this kind with their captions, in their order.
fn buttons<Kind: Component>(app: &mut App) -> Vec<(Entity, String)> {
    let world = app.world_mut();
    world
        .query_filtered::<(Entity, &Node, &Children), With<Kind>>()
        .iter(world)
        .filter(|(_, node, _)| node.display != Display::None)
        .filter_map(|(entity, _, children)| {
            let caption = children.iter().find_map(|child| world.get::<Text>(child))?;
            Some((entity, caption.0.clone()))
        })
        .collect()
}

fn press<Kind: Component>(client: &mut Client, caption: &str) -> TestResult {
    client.click_scrolled(caption, |app| {
        buttons::<Kind>(app)
            .into_iter()
            .find_map(|(entity, text)| (text == caption).then_some(entity))
    })
}

fn text(app: &mut App) -> String {
    let world = app.world_mut();
    world
        .query_filtered::<&Text, With<NoticeText>>()
        .iter(world)
        .map(|text| text.0.as_str())
        .collect()
}

/// The page begins with these lines and says this.
fn page(client: &mut Client, begins: &str, says: &str) -> TestResult {
    client.wait(begins, |app| {
        let text = text(app);
        text.starts_with(begins) && text.contains(says)
    })
}

/// The articles that the window offers.
fn articles(app: &mut App) -> Vec<String> {
    buttons::<Browse>(app)
        .into_iter()
        .filter(|(entity, _)| {
            app.world()
                .get::<Browse>(*entity)
                .is_some_and(|browse| matches!(browse, Browse::Article(_)))
        })
        .map(|(_, caption)| caption)
        .collect()
}

fn opened(size: [u32; 2]) -> TestResult<Client> {
    let mut client = Client::new(size, |_, _| Ok(()))?;
    client.click("the guide's button", |app| {
        let world = app.world_mut();
        world
            .query::<(Entity, &ControlButton)>()
            .iter(world)
            .find_map(|(entity, button)| {
                matches!(button, ControlButton::Extra(extra) if extra.id() == "tibia.player_guide")
                    .then_some(entity)
            })
    })?;
    client.wait("the guide", |app| text(app).starts_with("Guide — 0 / 4"))?;
    Ok(client)
}

#[test]
fn every_category_offers_and_opens_its_own_articles() -> TestResult {
    scenario(|| {
        for size in SIZES {
            let mut client = opened(size)?;
            for (category, pages) in PAGES {
                press::<Browse>(&mut client, category)?;
                // The first article is open at once.
                let (first, says) = pages[0];
                page(&mut client, &format!("{category}\n\n{first}\n\n"), says)?;
                let mut offered = articles(&mut client.app);
                offered.sort_unstable();
                let mut titles = pages.map(|(title, _)| title);
                titles.sort_unstable();
                assert_eq!(offered, titles, "{category}");
                for (title, says) in pages {
                    press::<Browse>(&mut client, title)?;
                    page(&mut client, &format!("{category}\n\n{title}\n\n"), says)?;
                }
            }
            press::<Browse>(&mut client, "Player Guide")?;
            for (read, (title, says)) in TOPICS.into_iter().enumerate() {
                press::<Topic>(&mut client, title)?;
                let read = read + 1;
                page(&mut client, &format!("Guide — {read} / 4"), says)?;
            }
            assert_eq!(articles(&mut client.app), Vec::<String>::new());
        }
        Ok(())
    })
}

#[test]
fn the_link_of_the_support_article_opens_the_ticket_page_once() -> TestResult {
    scenario(|| {
        let folder = tempfile::tempdir()?;
        let origin = "https://support.example.test";
        let mut config = crate::reentry::Reentry::device_test_config(folder.path().into(), origin)?;
        let (sent, received) = std::sync::mpsc::channel();
        config.open_browser = std::sync::Arc::new(move |uri| sent.send(uri.to_owned()).is_ok());
        let mut client = opened(SIZES[0])?;
        let configured = client
            .app
            .world_mut()
            .non_send_mut::<HostOwner>()
            .configure_test_web_link(config);
        assert!(configured);
        press::<Browse>(&mut client, "Support")?;
        press::<Browse>(&mut client, "Support tickets")?;
        press::<Browse>(&mut client, "Open support tickets")?;
        let mut uris: Vec<String> = Vec::new();
        client.wait("the page in the browser", |_| {
            uris.extend(received.try_iter());
            !uris.is_empty()
        })?;
        assert_eq!(uris.len(), 1, "one page for one click: {uris:?}");
        // The site's language stands between the two.
        assert!(
            uris[0].starts_with(origin) && uris[0].ends_with("/support/tickets"),
            "{uris:?}"
        );
        Ok(())
    })
}

#[test]
fn the_news_category_shows_the_published_news() -> TestResult {
    scenario(|| {
        for size in SIZES {
            let mut client = opened(size)?;
            client
                .app
                .world_mut()
                .non_send_mut::<HostOwner>()
                .bulletin
                .replace(r#"{"news":[{"title":"Harvest feast","body":"The mills open at dawn."}],"events":[]}"#)?;
            press::<Browse>(&mut client, "News")?;
            page(
                &mut client,
                "News\n\nHarvest feast",
                "The mills open at dawn.",
            )?;
            assert_eq!(articles(&mut client.app), Vec::<String>::new());
            press::<Browse>(&mut client, "Player Guide")?;
            page(&mut client, "Guide — 0 / 4", "")?;
        }
        Ok(())
    })
}
