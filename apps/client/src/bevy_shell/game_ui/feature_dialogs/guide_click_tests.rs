//! Every category and article of the Compendium under the mouse in the whole client.
use super::{ArticlePage, Browse};
use crate::bevy_shell::{
    HostOwner,
    click_harness::{Client, SIZES, TestResult, scenario},
    ui::toolbar::grid::ControlButton,
};
use bevy::{prelude::*, ui::Checked};

/// A category in the order of the window, some of its articles and what only that article says.
/// An article stands under a heading that must be opened first, or is listed at once.
type Page = (&'static str, &'static str, &'static str);
const PAGES: [(&str, &[Page]); 5] = [
    (
        "Major Updates",
        &[
            ("", "Daily rewards", "grants the day's rewards in one step"),
            (
                "Summer Update",
                "Weapon Proficiency",
                "introduced weapon proficiency",
            ),
        ],
    ),
    (
        "Player Guide",
        &[
            ("", "Movement", "click a reachable map tile to move"),
            (
                "Fighting",
                "Combat",
                "Choose attack, balanced or defensive stance",
            ),
            ("Items and trade", "Inventory", "Drag items to move them"),
        ],
    ),
    (
        "Client Features",
        &[
            ("", "Outfit editor", "to change your appearance"),
            ("Controls", "Battle List", "shows nearby creatures"),
            (
                "Helpful windows",
                "Quests and help",
                "Open Journal with Ctrl+J",
            ),
        ],
    ),
    (
        "Useful Info",
        &[
            ("", "Event calendar", "choose Calendar"),
            ("", "The Store", "before confirming a purchase"),
        ],
    ),
    (
        "Support",
        &[
            ("", "Support tickets", "about an account or game issue"),
            ("", "Bug Reporting", "what you expected to happen"),
        ],
    ),
];

/// The shown buttons of the Compendium with their captions, in their order.
fn buttons(app: &mut App) -> Vec<(Entity, Browse, String)> {
    let world = app.world_mut();
    world
        .query::<(Entity, &Browse, &Node, &Children)>()
        .iter(world)
        .filter(|(_, _, node, _)| node.display != Display::None)
        .filter_map(|(entity, browse, _, children)| {
            let caption = children.iter().find_map(|child| world.get::<Text>(child))?;
            Some((entity, *browse, caption.0.clone()))
        })
        .collect()
}

fn press(client: &mut Client, caption: &str) -> TestResult {
    client.click_scrolled(caption, |app| {
        buttons(app)
            .into_iter()
            .find_map(|(entity, _, text)| (text == caption).then_some(entity))
    })
}

/// Everything that the right side says, each text on lines of its own.
pub(crate) fn text(app: &mut App) -> String {
    fn collect(world: &World, entity: Entity, texts: &mut Vec<String>) {
        if let Some(text) = world.get::<Text>(entity) {
            texts.push(text.0.clone());
        }
        for child in world.get::<Children>(entity).into_iter().flatten() {
            collect(world, *child, texts);
        }
    }
    let world = app.world_mut();
    let pages: Vec<Entity> = world
        .query_filtered::<Entity, With<ArticlePage>>()
        .iter(world)
        .collect();
    let mut texts = Vec::new();
    for page in pages {
        collect(world, page, &mut texts);
    }
    texts.join("\n\n")
}

/// The page begins with these lines and says this.
fn page(client: &mut Client, begins: &str, says: &str) -> TestResult {
    client.wait(begins, |app| {
        let text = text(app);
        text.starts_with(begins) && text.contains(says)
    })
}

/// The articles that the list shows.
fn articles(app: &mut App) -> Vec<String> {
    buttons(app)
        .into_iter()
        .filter(|(_, browse, _)| matches!(browse, Browse::Article(_)))
        .map(|(.., caption)| caption)
        .collect()
}

/// The pressed category and the marked article.
fn chosen(app: &mut App) -> Vec<String> {
    buttons(app)
        .into_iter()
        .filter(|(entity, ..)| app.world().get::<Checked>(*entity).is_some())
        .map(|(.., caption)| caption)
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
    // It opens on the first article of the first category.
    client.wait("the guide", |app| {
        text(app).starts_with("Daily rewards\n\n")
    })?;
    Ok(client)
}

#[test]
fn every_category_offers_and_opens_its_own_articles() -> TestResult {
    scenario(|| {
        for size in SIZES {
            let mut client = opened(size)?;
            for (category, pages) in PAGES {
                press(&mut client, category)?;
                // The first article is open at once.
                let (_, first, says) = pages[0];
                page(&mut client, &format!("{first}\n\n"), says)?;
                for (heading, title, says) in pages {
                    if !heading.is_empty() {
                        assert!(!articles(&mut client.app).contains(&title.to_string()));
                        press(&mut client, heading)?;
                        client.wait(heading, |app| articles(app).contains(&title.to_string()))?;
                    }
                    press(&mut client, title)?;
                    page(&mut client, &format!("{title}\n\n"), says)?;
                    client.wait("the marks", |app| {
                        let mut marks = chosen(app);
                        marks.sort_unstable();
                        let mut wanted = [category.to_owned(), title.to_string()];
                        wanted.sort_unstable();
                        marks == wanted
                    })?;
                }
                let others = PAGES.iter().filter(|(name, _)| *name != category);
                let offered = articles(&mut client.app);
                for (_, title, _) in others.flat_map(|(_, pages)| pages.iter()) {
                    assert!(!offered.contains(&title.to_string()), "{title}: {category}");
                }
            }
        }
        Ok(())
    })
}

/// The categories stand over the list, and the list stands left of the text.
#[test]
fn the_categories_are_above_the_list_and_the_text_is_beside_it() -> TestResult {
    scenario(|| {
        for size in SIZES {
            let mut client = opened(size)?;
            let find = |caption: &'static str| {
                move |app: &mut App| {
                    buttons(app)
                        .into_iter()
                        .find_map(|(entity, _, text)| (text == caption).then_some(entity))
                }
            };
            let (_, category) = client.shown("a category", find("Major Updates"))?;
            let (_, last) = client.shown("the last category", find("News"))?;
            let (_, article) = client.shown("an article", find("Daily rewards"))?;
            let (_, page) = client.shown("the text", |app| {
                let world = app.world_mut();
                world
                    .query_filtered::<Entity, With<ArticlePage>>()
                    .iter(world)
                    .next()
            })?;
            assert_eq!(category.min.y, last.min.y, "one row");
            assert!(category.max.x < last.min.x);
            assert!(category.max.y < article.min.y, "{category:?} {article:?}");
            assert!(article.max.x < page.min.x, "{article:?} {page:?}");
            assert!(page.width() > article.width() && page.height() > 300.);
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
        press(&mut client, "Support")?;
        press(&mut client, "Support tickets")?;
        press(&mut client, "Open support tickets")?;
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
                .replace(
                    r#"{"news":[{"title":"Harvest feast","body":"The mills open at dawn."},{"title":"New roads","body":"Two bridges are built."}],"events":[]}"#,
                )?;
            press(&mut client, "News")?;
            page(
                &mut client,
                "News\n\nHarvest feast\n\nThe mills open at dawn.\n\nNew roads\n\nTwo bridges",
                "No events published.",
            )?;
            assert_eq!(articles(&mut client.app), Vec::<String>::new());
            press(&mut client, "Player Guide")?;
            page(&mut client, "Movement\n\n", "")?;
        }
        Ok(())
    })
}
