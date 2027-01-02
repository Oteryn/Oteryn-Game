//! How the board stands on screen, after `main_taskboard.html` of OTClient: one strip of tabs,
//! framed cards beside each other with a button over their whole width, and Close in the footer.
use super::*;
use crate::bevy_shell::game_ui::live_client_tests::batch36_layout::SCREENS;
use crate::bevy_shell::game_ui::task_board::{
    State, Tab,
    layout::{Footer, Page},
};
use bevy::ui::UiGlobalTransform;

fn rect(app: &App, entity: Entity) -> TestResult<Rect> {
    let world = app.world();
    let node = world.get::<ComputedNode>(entity).ok_or("a laid out node")?;
    let place = world
        .get::<UiGlobalTransform>(entity)
        .ok_or("a placed node")?;
    // In UI pixels: the client draws them smaller in a small window.
    let scale = node.inverse_scale_factor();
    Ok(Rect::from_center_size(
        place.translation * scale,
        node.size() * scale,
    ))
}

fn only<T: Component>(app: &mut App) -> TestResult<Entity> {
    let world = app.world_mut();
    let mut query = world.query_filtered::<Entity, With<T>>();
    let mut found = query.iter(world);
    let entity = found.next().ok_or("the part of the window")?;
    assert!(found.next().is_none(), "the part exists twice");
    Ok(entity)
}

/// `inner` lies in `outer`, up to the rounding of the layout.
fn inside(outer: Rect, inner: Rect) -> bool {
    outer.inflate(1.).contains(inner.min) && outer.inflate(1.).contains(inner.max)
}

fn captioned(live: &mut Live, caption: &str) -> TestResult<Rect> {
    let app = &mut live.client.app;
    let button = button_captioned(app, caption).ok_or_else(|| caption.to_owned())?;
    rect(app, button)
}

#[test]
fn the_board_has_a_tab_strip_cards_in_rows_and_a_footer_with_close() -> TestResult {
    scenario(|| {
        for size in SIZES {
            let mut live = open(size, &board())?;
            let names = ["rotworm: 0/50", "cyclops: 0/75", "dragon: 0/150"];
            shows_card(
                &mut live,
                "dragon: 0/150 | Gold | Available",
                &["Dragon", "0/150 kills", "Gold"],
            )?;
            let app = &mut live.client.app;
            let page = only::<Page>(app)?;
            let page = rect(app, page)?;
            let footer = only::<Footer>(app)?;
            let footer = rect(app, footer)?;

            let mut offers = Vec::new();
            for name in names {
                let nodes = cards(app, |card| card.starts_with(name))
                    .pop()
                    .ok_or(name)?;
                let card = rect(app, *nodes.first().ok_or(name)?)?;
                let button = card_button(app, name).ok_or(name)?;
                let button = rect(app, button)?;
                assert!(inside(card, button), "{size:?} {name}: {card:?} {button:?}");
                assert!(
                    // The original leaves 10 pixels at each side of the button.
                    (button.width() - 276.).abs() <= 1.,
                    "{size:?} {name}: {button:?} in {card:?}"
                );
                offers.push((card, button));
            }
            for pair in offers.windows(2) {
                let [(left, first), (right, second)] = pair else {
                    continue;
                };
                assert!(left.max.x < right.min.x, "{size:?} {left:?} {right:?}");
                assert!((left.min.y - right.min.y).abs() < 1., "{size:?} one row");
                assert!(
                    (first.min.y - second.min.y).abs() < 1.,
                    "{size:?} buttons of one row"
                );
                assert!(right.max.x <= page.max.x, "{size:?} a card over the edge");
            }

            let tabs = ["Bounty Tasks", "Weekly Tasks", "Hunting Task Shop"];
            let mut before: Option<Rect> = None;
            for name in tabs {
                let tab = captioned(&mut live, name)?;
                assert!(tab.max.y <= page.min.y, "{size:?} {name} over the page");
                if let Some(before) = before {
                    assert!((before.min.y - tab.min.y).abs() < 1., "{size:?} {name}");
                    assert!(before.max.x <= tab.min.x + 1., "{size:?} {name}");
                }
                before = Some(tab);
            }

            let close = captioned(&mut live, "Close")?;
            let refresh = captioned(&mut live, "Refresh")?;
            assert!(
                page.max.y <= footer.min.y,
                "{size:?} the page over the footer"
            );
            assert!(inside(footer, close) && inside(footer, refresh), "{size:?}");
            for page in ["Preferred / unwanted", "Soulseals"] {
                let button = captioned(&mut live, page)?;
                assert!(inside(footer, button), "{size:?} {page}");
            }
            assert!(
                (footer.max.x - close.max.x).abs() < 2.,
                "{size:?} Close at the right"
            );

            press_exactly(&mut live, "Weekly Tasks")?;
            live.client.wait("the weekly page", |app| {
                app.world().resource::<State>().tab == Tab::Weekly
            })?;
            press_exactly(&mut live, "Close")?;
            live.client.wait("the closed board", |app| {
                button_captioned(app, "Bounty Tasks").is_none()
            })?;
        }
        Ok(())
    })
}

#[test]
fn a_polish_player_reads_and_uses_the_board_in_polish() -> TestResult {
    use oteryn_client_ui::localization::{Language, with_language};
    scenario(|| {
        with_language(Language::Pl, || {
            for size in SIZES {
                let mut live = open(size, &board())?;
                for caption in ["0/150 zabójstw", "Zlecenia", "Wybierz zadanie"] {
                    live.shows(caption)?;
                }
                press_exactly(&mut live, "Sklep")?;
                live.client.wait("the shop", |app| {
                    app.world().resource::<State>().tab == Tab::Shop
                })?;
                for english in [
                    "Bounty Tasks",
                    "Select task",
                    "Hunting Task Shop",
                    "Refresh",
                    "Close",
                ] {
                    assert!(!live.says(english), "{size:?} {english}");
                }
                press_exactly(&mut live, "Zamknij")?;
                live.client.wait("the closed board", |app| {
                    button_captioned(app, "Zlecenia").is_none()
                })?;
            }
            Ok(())
        })
    })
}

/// A board whose week has begun: one creature to kill and one item to bring.
fn begun() -> Reply {
    use oteryn_client_ui::task_board::task_board::full::{DeliveryTask, KillTask};
    let mut reply = board();
    reply.weekly.started = true;
    reply.weekly.kills = vec![KillTask {
        race: "oteryn:creature.rotworm".into(),
        current: 3,
        required: 50,
    }];
    reply.weekly.deliveries = vec![DeliveryTask {
        item: 42,
        current: 1,
        required: 5,
        delivered: false,
    }];
    reply
}

#[test]
fn the_board_has_the_sizes_of_the_original() -> TestResult {
    scenario(|| {
        for size in SCREENS {
            let mut live = open(size, &begun())?;
            live.shows("Select task")?;
            let window = live.measures("task_board.window", 1000., 632.)?;
            let page = live.measures("task_board.page", 968., 504.)?;
            assert!((page.min.x - window.min.x - 16.).abs() <= 1., "{size:?}");
            assert!((page.min.y - window.min.y - 70.).abs() <= 1., "{size:?}");
            let footer = live.measures("task_board.footer", 968., 32.)?;
            assert!((window.max.y - footer.max.y - 16.).abs() <= 1., "{size:?}");
            let setup = live.measures("task_board.setup", 948., 58.)?;
            let offers = live.measures("task_board.offers", 948., 271.)?;
            assert!((offers.min.y - setup.max.y - 15.).abs() <= 1., "{size:?}");
            let mut edge = offers.min.x + 20.;
            for name in [
                "rotworm: 0/50 | Ordinary | Available",
                "cyclops: 0/75 | Silver | Available",
                "dragon: 0/150 | Gold | Available",
            ] {
                let card = live.measures(name, 296., 251.)?;
                assert!((card.min.x - edge).abs() <= 1., "{size:?} {name}");
                edge = card.max.x + 10.;
            }
            let talisman = live.measures("task_board.talisman", 948., 122.)?;
            assert!(
                (talisman.min.y - offers.max.y - 15.).abs() <= 1.,
                "{size:?}"
            );
            assert!(talisman.max.y <= page.max.y, "{size:?} without scrolling");
            live.texts_fit("task_board.window")?;

            press_exactly(&mut live, "Weekly Tasks")?;
            live.shows("Kill Tasks")?;
            live.measures("task_board.tasks", 465., 347.)?;
            let kill = live.part("rotworm: 3/50")?;
            let delivery = live.part("Item 42: 1/5")?;
            assert!((kill.width() - 144.).abs() <= 1. && kill.height() >= 99.);
            assert!((delivery.width() - 144.).abs() <= 1. && delivery.height() >= 99.);
            assert!((kill.min.x - page.min.x - 20.).abs() <= 1., "{size:?}");
            assert!((delivery.min.x - kill.min.x).abs() >= 480., "{size:?}");
            live.texts_fit("task_board.window")?;

            press_exactly(&mut live, "Hunting Task Shop")?;
            live.shows("Points: 250,000 | Bounty points: 40 | Soulseals: 60")?;
            let mut offers = Vec::new();
            for start in ["Shop 1", "Shop 2", "Shop 3"] {
                let nodes = cards(&mut live.client.app, |name| name.starts_with(start));
                let card = *nodes.first().and_then(|nodes| nodes.first()).ok_or(start)?;
                let card = rect(&live.client.app, card)?;
                assert!((card.width() - 296.).abs() <= 1., "{size:?} {card:?}");
                assert!((card.height() - 146.).abs() <= 1., "{size:?} {card:?}");
                offers.push(card);
            }
            for pair in offers.windows(2) {
                let [left, right] = pair else { continue };
                assert!((right.min.x - left.min.x - 306.).abs() <= 1., "{size:?}");
            }
            live.texts_fit("task_board.window")?;
        }
        Ok(())
    })
}
