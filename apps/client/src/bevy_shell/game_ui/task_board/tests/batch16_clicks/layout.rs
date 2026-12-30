//! How the board stands on screen, after `main_taskboard.html` of OTClient: one strip of tabs,
//! framed cards beside each other, buttons as wide as their captions and Close in the footer.
use super::*;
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
    Ok(Rect::from_center_size(place.translation, node.size()))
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
                &["dragon", "0/150 kills", "Gold"],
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
                    button.width() < card.width() * 0.75,
                    "{size:?} {name}: a stretched button"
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

            let tabs = [
                "Bounty Tasks",
                "Weekly",
                "Shop",
                "Bounty Talisman",
                "Preferred / unwanted",
                "Soulseals",
            ];
            let mut before: Option<Rect> = None;
            for name in tabs {
                let tab = captioned(&mut live, name)?;
                assert!(tab.max.y <= page.min.y, "{size:?} {name} over the page");
                if let Some(before) = before {
                    assert!((before.min.y - tab.min.y).abs() < 1., "{size:?} {name}");
                    assert!(before.max.x <= tab.min.x, "{size:?} {name}");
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
            assert!(
                (footer.max.x - close.max.x).abs() < 2.,
                "{size:?} Close at the right"
            );

            press_exactly(&mut live, "Weekly")?;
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
                for english in ["Bounty Tasks", "Select task", "Shop", "Refresh", "Close"] {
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
