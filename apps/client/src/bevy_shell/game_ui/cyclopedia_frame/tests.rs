//! The Cyclopedia window as the player uses it: its tab icons, Back, Close and the balances.
use super::super::{
    bosstiary::TabButton,
    cyclopedia_navigation::{Destination, SubjectButton},
};
use super::*;
use crate::{
    bevy_shell::{
        click_harness::{
            Client, SIZES, TestResult, options_page::named, player_keys::button_captioned, scenario,
        },
        owner::{BossTab, HostOwner},
        ui::{Control, toolbar::grid::ControlButton},
    },
    combat_input::PlayCommand,
};
use bevy::ui::InteractionDisabled;
use oteryn_client_runtime::npc_shop::resources;
use oteryn_session::{CommandStatus, GatedCommandResult};

const WINDOW: &str = "cyclopedia.window";

/// Clicks the Cyclopedia button of the control bar.
pub(in crate::bevy_shell::game_ui) fn open(client: &mut Client) -> TestResult {
    client.click("the Cyclopedia button", |app| {
        let world = app.world_mut();
        world
            .query::<(Entity, &ControlButton)>()
            .iter(world)
            .find_map(|(entity, button)| {
                matches!(button, ControlButton::Grid(Control::Shortcut("cyclopedia")))
                    .then_some(entity)
            })
    })
}

/// Clicks a tab icon of the open tab `from`.
pub(in crate::bevy_shell::game_ui) fn go(
    client: &mut Client,
    from: Subject,
    to: Subject,
) -> TestResult {
    client.click(&format!("the {to:?} icon"), |app| {
        let world = app.world_mut();
        world
            .query::<(Entity, &SubjectButton)>()
            .iter(world)
            .find_map(|(entity, button)| {
                (button.from == from && button.to == Destination::Open(to)).then_some(entity)
            })
    })?;
    client.wait("the tab", |app| open_tab(app) == Some(to))
}

/// The entity of the icon that opens this page inside the boss window.
fn boss_page(app: &mut App, page: BossTab) -> Option<Entity> {
    let world = app.world_mut();
    world
        .query::<(Entity, &TabButton)>()
        .iter(world)
        .find_map(|(entity, button)| (button.1 == page).then_some(entity))
}

/// The tab whose Close button is in the only Cyclopedia window.
fn open_tab(app: &mut App) -> Option<Subject> {
    let world = app.world_mut();
    let tabs: Vec<Subject> = world
        .query::<&Close>()
        .iter(world)
        .map(|close| close.from)
        .collect();
    match tabs[..] {
        [tab] => Some(tab),
        _ => None,
    }
}

fn back(client: &Client, app_back: Entity) -> bool {
    client
        .app
        .world()
        .get::<InteractionDisabled>(app_back)
        .is_none()
}

/// The text of a balance the player sees.
fn balance(app: &mut App, wanted: Balance) -> Option<String> {
    let world = app.world_mut();
    world
        .query::<(&Balance, &Text, &ComputedNode)>()
        .iter(world)
        .find(|(balance, _, node)| **balance == wanted && node.size().cmpgt(Vec2::ZERO).all())
        .map(|(_, text, _)| text.0.clone())
}

#[test]
fn every_tab_opens_in_the_same_window() -> TestResult {
    scenario(|| {
        for size in SIZES {
            let mut client = Client::new(size, |_, outbox| {
                outbox.bevy_journal_spellbook_select();
                Ok(())
            })?;
            open(&mut client)?;
            let (_, place) = client.shown(WINDOW, |app| named(app, WINDOW))?;
            // A small window draws the whole interface smaller.
            let scale = client.app.world().resource::<UiScale>().0;
            assert!(
                place.size().abs_diff_eq(Vec2::new(700., 538.) * scale, 1.),
                "{size:?}: {place:?}"
            );
            let button = |app: &mut App| button_captioned(app, "Back");
            let (entity, _) = client.shown("Back", button)?;
            assert!(!back(&client, entity), "Back without a tab to go back to");
            let visits = [
                Subject::Character,
                Subject::Bestiary,
                Subject::Charms,
                Subject::Bosstiary,
                Subject::Items,
                Subject::Map,
                Subject::Houses,
                Subject::MagicalArchive,
            ];
            for step in visits.windows(2) {
                let [from, to] = step else { continue };
                go(&mut client, *from, *to)?;
                let (_, now) = client.shown(WINDOW, |app| named(app, WINDOW))?;
                assert_eq!(now, place, "{to:?} moved the window");
            }
            for step in visits.windows(2).rev() {
                let [from, _] = step else { continue };
                client.click("Back", button)?;
                client.wait("the tab before", |app| open_tab(app) == Some(*from))?;
            }
            let (entity, _) = client.shown("Back", button)?;
            client.wait("Back without a tab to go back to", |app| {
                app.world().get::<InteractionDisabled>(entity).is_some()
            })?;
            // Close ends the window, and the next one starts without a history.
            go(&mut client, Subject::Character, Subject::Items)?;
            client.click("Close", |app| {
                let world = app.world_mut();
                world
                    .query_filtered::<Entity, With<Close>>()
                    .iter(world)
                    .next()
            })?;
            client.wait("no window", |app| named(app, WINDOW).is_none())?;
            assert!(!client.link()?.inspection_panel().catalogue_open);
            open(&mut client)?;
            client.wait("the page that was shown last", |app| {
                open_tab(app) == Some(Subject::Items)
            })?;
            let (entity, _) = client.shown("Back", button)?;
            assert!(!back(&client, entity), "the closed window kept its history");
        }
        Ok(())
    })
}

#[test]
fn back_opens_the_page_of_the_boss_window_that_was_left() -> TestResult {
    scenario(|| {
        for size in SIZES {
            let mut client = Client::new(size, |_, _| Ok(()))?;
            open(&mut client)?;
            go(&mut client, Subject::Character, Subject::Bosstiary)?;
            for page in [BossTab::Slots, BossTab::Encounter] {
                let shown = |app: &mut App| app.world().non_send::<HostOwner>().boss_tab == page;
                client.click("the boss page", |app| boss_page(app, page))?;
                client.wait("the boss page", shown)?;
                go(&mut client, Subject::Bosstiary, Subject::Map)?;
                client.click("Back", |app| button_captioned(app, "Back"))?;
                client.wait("the boss window", |app| {
                    open_tab(app) == Some(Subject::Bosstiary)
                })?;
                assert!(
                    shown(&mut client.app),
                    "Back opened another page than {page:?}"
                );
            }
        }
        Ok(())
    })
}

#[test]
fn back_walks_through_the_pages_of_the_boss_window() -> TestResult {
    scenario(|| {
        for size in SIZES {
            let mut client = Client::new(size, |_, _| Ok(()))?;
            open(&mut client)?;
            go(&mut client, Subject::Character, Subject::Bosstiary)?;
            let first = client.app.world().non_send::<HostOwner>().boss_tab;
            let shown = |app: &App, page| app.world().non_send::<HostOwner>().boss_tab == page;
            // Each of the three boss icons of the strip opens the window at its own page.
            let other = if first == BossTab::Slots {
                BossTab::Catalogue
            } else {
                BossTab::Slots
            };
            client.click("the other boss page", |app| boss_page(app, other))?;
            client.wait("the other boss page", |app| shown(app, other))?;
            client.click("Back", |app| button_captioned(app, "Back"))?;
            client.wait("the page before the other", |app| shown(app, first))?;
            assert_eq!(open_tab(&mut client.app), Some(Subject::Bosstiary));
            client.click("Back", |app| button_captioned(app, "Back"))?;
            client.wait("the tab before the boss window", |app| {
                open_tab(app) == Some(Subject::Character)
            })?;
        }
        Ok(())
    })
}

#[test]
fn the_window_and_its_character_tab_have_the_sizes_of_the_original() -> TestResult {
    use super::super::market::tests::window_sizes::{SCREENS, measures, place, texts_fit};
    scenario(|| {
        for size in SCREENS {
            let mut client = Client::new(size, |_, outbox| {
                outbox.bevy_journal_spellbook_select();
                Ok(())
            })?;
            open(&mut client)?;
            client.shown(WINDOW, |app| named(app, WINDOW))?;
            client.shown("the header", |app| named(app, "cyclopedia.header"))?;
            let app = &mut client.app;
            measures(app, WINDOW, [700., 538.])?;
            measures(app, "cyclopedia.strip", [668., 36.])?;
            measures(app, "cyclopedia.body", [668., 415.])?;
            measures(app, "cyclopedia.footer", [668., 20.])?;
            measures(app, "cyclopedia.tabs", [164., 415.])?;
            measures(app, "cyclopedia.header", [164., 123.])?;
            measures(app, "cyclopedia.menu", [164., 287.])?;
            measures(app, "cyclopedia.page", [494., 415.])?;
            let window = place(app, WINDOW)?;
            let strip = place(app, "cyclopedia.strip")?;
            let body = place(app, "cyclopedia.body")?;
            let footer = place(app, "cyclopedia.footer")?;
            for (what, found, wanted) in [
                ("the left edge", strip.min.x - window.min.x, 16.),
                ("the top edge", strip.min.y - window.min.y, 29.),
                ("below the tabs", body.min.y - strip.max.y, 5.),
                ("above the footer", footer.min.y - body.max.y, 17.),
                ("the bottom edge", window.max.y - footer.max.y, 16.),
            ] {
                assert!((found - wanted).abs() <= 1., "{what}: {found}");
            }
            for part in ["cyclopedia.strip", "cyclopedia.tabs", "cyclopedia.footer"] {
                texts_fit(app, part)?;
            }
        }
        Ok(())
    })
}

#[test]
fn escape_closes_every_tab_once() -> TestResult {
    use bevy::input::{ButtonState, keyboard::Key};
    scenario(|| {
        for size in SIZES {
            for tab in [
                Subject::Bestiary,
                Subject::Charms,
                Subject::Bosstiary,
                Subject::Items,
                Subject::Map,
                Subject::Houses,
                Subject::MagicalArchive,
            ] {
                let mut client = Client::new(size, |_, outbox| {
                    outbox.bevy_journal_spellbook_select();
                    Ok(())
                })?;
                open(&mut client)?;
                go(&mut client, Subject::Character, tab)?;
                for state in [ButtonState::Pressed, ButtonState::Released] {
                    client.key(KeyCode::Escape, Key::Escape, state)?;
                }
                client.wait(&format!("{tab:?} closed by Escape"), |app| {
                    named(app, WINDOW).is_none()
                })?;
                // A second close in the same press would have opened it again.
                client.app.update();
                client.app.update();
                assert!(named(&mut client.app, WINDOW).is_none(), "{tab:?}");
                assert!(!client.link()?.cyclopedia_character_panel().open);
            }
        }
        Ok(())
    })
}

#[test]
fn a_tab_opened_from_outside_replaces_the_open_one() -> TestResult {
    scenario(|| {
        for size in SIZES {
            let mut client = Client::new(size, |_, _| Ok(()))?;
            open(&mut client)?;
            client.shown(WINDOW, |app| named(app, WINDOW))?;
            // As a link of another window does.
            client.link()?.cyclopedia_atlas_open();
            client.wait("the map in the window", |app| {
                open_tab(app) == Some(Subject::Map)
            })?;
            assert!(!client.link()?.cyclopedia_character_panel().open);
            client.click("Back", |app| button_captioned(app, "Back"))?;
            client.wait("the character again", |app| {
                open_tab(app) == Some(Subject::Character)
            })?;
        }
        Ok(())
    })
}

#[test]
fn the_footer_asks_for_the_gold_and_shows_it() -> TestResult {
    scenario(|| {
        for size in SIZES {
            let mut client = Client::new(size, |_, outbox| {
                outbox.bevy_market_resources_selected();
                Ok(())
            })?;
            client.drain();
            open(&mut client)?;
            let gold = |command: PlayCommand| match command {
                PlayCommand::Feature(query)
                    if query.kind == resources::COMMAND_TYPE_ATELIER_RESOURCES_QUERY =>
                {
                    Some(())
                }
                _ => None,
            };
            client.command("balance", gold)?;
            assert_eq!(
                balance(&mut client.app, Balance::Gold(Subject::Character)),
                None,
                "a balance the server has not sent"
            );
            client.outbox.market_funds_result(&GatedCommandResult {
                command_id: 1,
                server_sequence: 1,
                status: CommandStatus::Accepted,
                payload: resources::encode_reply(&resources::ResourceBalances {
                    bank_gold: 1_000_000,
                    carried_gold: 234_567,
                    ..default()
                }),
            });
            client.wait("the gold", |app| {
                balance(app, Balance::Gold(Subject::Character)).as_deref() == Some("1,234,567")
            })?;
            // The items tab shows none; the map asks again and keeps the last value meanwhile.
            go(&mut client, Subject::Character, Subject::Items)?;
            assert_eq!(
                client
                    .app
                    .world_mut()
                    .query::<&Balance>()
                    .iter(client.app.world())
                    .count(),
                0
            );
            client.drain();
            go(&mut client, Subject::Items, Subject::Map)?;
            client.command("balance", gold)?;
            client.wait("the gold on the map", |app| {
                balance(app, Balance::Gold(Subject::Map)).as_deref() == Some("1,234,567")
            })?;
        }
        Ok(())
    })
}

#[test]
fn gold_is_written_with_commas() {
    for (value, text) in [
        (0, "0"),
        (999, "999"),
        (1_000, "1,000"),
        (12_345_678, "12,345,678"),
    ] {
        assert_eq!(comma(value), text);
    }
}
