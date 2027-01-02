//! The menu of the skills widget under the mouse: hidden and moved rows, over a restart.
//! The skills are those of the server's skill display read (`gameplay_transport`).
use super::*;
use crate::{
    bevy_shell::{
        click_harness::{Client, SIZES, TestResult, options_page::named, scenario},
        game_ui::{GameRegions, hud_panes::context_menu},
        gameplay_dialogs::popup::Item,
        ui::Skins,
    },
    play::SettingsState,
};
use bevy::{
    input::{ButtonState, keyboard::Key},
    ui::UiGlobalTransform,
    ui_widgets::Activate,
};
use std::path::Path;

/// The arrow at the lower end of the widget; with it in view, the whole widget is.
fn arrow(app: &mut App) -> Option<Entity> {
    let world = app.world();
    let mut current = world.resource::<GameRegions>().skills;
    loop {
        current = world.get::<ChildOf>(current)?.parent();
        let found = world.get::<Children>(current)?.iter().find(|part| {
            world
                .get::<Name>(*part)
                .is_some_and(|name| name.as_str() == "Scroll down")
        });
        if found.is_some() {
            return found;
        }
    }
}

/// The names of the skill rows from the top down.
fn rows(app: &mut App) -> Vec<String> {
    let world = app.world_mut();
    let shown: Vec<usize> = world
        .query::<(&Slot, &Node)>()
        .iter(world)
        .filter(|(_, node)| node.display != Display::None)
        .map(|(slot, _)| slot.0)
        .collect();
    let mut rows: Vec<(i32, String)> = world
        .query::<(&Label, &Text, &UiGlobalTransform)>()
        .iter(world)
        .filter(|(label, ..)| shown.contains(&label.0))
        .map(|(_, text, at)| (at.translation.y.round() as i32, text.0.clone()))
        .collect();
    rows.sort_unstable();
    rows.into_iter().map(|(_, name)| name).collect()
}

fn reads(client: &mut Client, expected: &[&str]) -> TestResult {
    client
        .wait("the skill rows", |app| rows(app) == expected)
        .map_err(|error| format!("{error}: {:?}, not {expected:?}", rows(&mut client.app)).into())
}

fn started(path: &Path) -> TestResult<Client> {
    let mut client = Client::new(SIZES[1], |owner, outbox| {
        owner.settings = SettingsState::new(Some(path.into()));
        owner.settings.preferences.tooltips_enabled = false;
        outbox.bevy_hud_skills_fixture()?;
        Ok(())
    })?;
    client.scroll_sidebar_to("the skills widget", arrow)?;
    Ok(client)
}

fn toggle(client: &mut Client, skill: &str) -> TestResult {
    open_menu(client)?;
    client.choose(&format!("Show row: {skill}"))
}

fn open_menu(client: &mut Client) -> TestResult {
    client.player_right_click("the level row", |app| {
        let world = app.world_mut();
        world
            .query::<(Entity, &HeadRow)>()
            .iter(world)
            .find_map(|(entity, row)| (row.0 == SkillsBar::Level).then_some(entity))
    })?;
    client.wait("the menu of the skills", |app| {
        menu_entry(app, "Magic").is_some()
    })
}

/// Whether the bar under the row is drawn.
fn bar(app: &mut App, row: usize) -> bool {
    let world = app.world_mut();
    world
        .query::<(&Track, &ComputedNode)>()
        .iter(world)
        .any(|(track, node)| track.0 == row && node.size().cmpgt(Vec2::ZERO).all())
}

fn head_bar(app: &mut App) -> bool {
    let world = app.world_mut();
    world
        .query::<(&HeadTrack, &ComputedNode)>()
        .iter(world)
        .any(|(track, node)| track.0 == SkillsBar::Level && node.size().cmpgt(Vec2::ZERO).all())
}

#[test]
fn a_hidden_row_stays_hidden_and_two_shown_again_keep_their_place_after_a_restart() -> TestResult {
    scenario(|| {
        let folder = tempfile::tempdir()?;
        let path = folder.path().join("preferences.json");
        let mut client = started(&path)?;
        reads(
            &mut client,
            &[
                "Magic",
                "Fist",
                "Club",
                "Sword",
                "Axe",
                "Distance",
                "Shielding",
                "Fishing",
            ],
        )?;
        open_menu(&mut client)?;
        // One click opens one menu: the zoom menu of the window would cover this one.
        assert!(named(&mut client.app, "window.menu").is_none());
        for state in [ButtonState::Pressed, ButtonState::Released] {
            client.key(KeyCode::Escape, Key::Escape, state)?;
        }
        client.wait("the closed menu", |app| menu_entry(app, "Magic").is_none())?;
        toggle(&mut client, "Sword")?;
        // A row that comes back stands in its own place again.
        for skill in ["Fist", "Axe"] {
            toggle(&mut client, skill)?;
            client.wait("the hidden row", |app| rows(app).len() == 6)?;
            toggle(&mut client, skill)?;
        }
        let expected = [
            "Magic",
            "Fist",
            "Club",
            "Axe",
            "Distance",
            "Shielding",
            "Fishing",
        ];
        reads(&mut client, &expected)?;
        client.wait("the settings saved", |app| {
            let settings = &app.world().non_send::<HostOwner>().settings;
            !settings.preference_save_pending()
        })?;
        drop(client);

        reads(&mut started(&path)?, &expected)
    })
}

#[test]
fn a_click_on_a_skill_hides_its_bar_and_the_menu_marks_it() -> TestResult {
    scenario(|| {
        let folder = tempfile::tempdir()?;
        let mut client = started(&folder.path().join("preferences.json"))?;
        client.wait("the bar of the first skill", |app| bar(app, 0))?;
        let first = |app: &mut App| {
            let world = app.world_mut();
            world
                .query::<(Entity, &Slot)>()
                .iter(world)
                .find_map(|(entity, slot)| (slot.0 == 0).then_some(entity))
        };
        client.click("the first skill", first)?;
        client.wait("no bar", |app| !bar(app, 0))?;
        assert!(bar(&mut client.app, 1));
        client.click("the first skill", first)?;
        client.wait("the bar again", |app| bar(app, 0))?;

        client.click("the level row", |app| {
            let world = app.world_mut();
            world
                .query::<(Entity, &HeadRow)>()
                .iter(world)
                .find_map(|(entity, row)| (row.0 == SkillsBar::Level).then_some(entity))
        })?;
        client.wait("no level bar", |app| !head_bar(app))?;
        // One bar is hidden, so the entry shows all; the next choice hides all.
        open_menu(&mut client)?;
        client.choose("Show all Skill Bars")?;
        client.wait("every bar", |app| {
            head_bar(app) && (0..8).all(|row| bar(app, row))
        })?;
        open_menu(&mut client)?;
        client.choose("Show all Skill Bars")?;
        client.wait("no bar at all", |app| {
            !head_bar(app) && (0..8).all(|row| !bar(app, row))
        })
    })
}

#[test]
fn the_menu_checks_each_bar_and_hidden_bars_stay_after_a_restart() -> TestResult {
    scenario(|| {
        let folder = tempfile::tempdir()?;
        let path = folder.path().join("preferences.json");
        let mut client = started(&path)?;
        open_menu(&mut client)?;
        let menu = client.menu_rows();
        assert_eq!(
            menu.get(..19).ok_or("the entries of OTClient")?,
            [
                "Reset Experience Counter",
                "-",
                "Level [x]",
                "Stamina [x]",
                "Offline Training [x]",
                "Magic [x]",
                "Fist [x]",
                "Club [x]",
                "Sword [x]",
                "Axe [x]",
                "Distance [x]",
                "Shielding [x]",
                "Fishing [x]",
                "-",
                "Offence Stats [x]",
                "Defence Stats [x]",
                "Misc. Stats [x]",
                "-",
                "Show all Skill Bars [x]",
            ]
        );
        client.choose("Level")?;
        for skill in ["Sword", "Axe", "Fist", "Axe"] {
            open_menu(&mut client)?;
            client.choose(skill)?;
        }
        let hidden = |app: &mut App| {
            !head_bar(app) && (0..8).all(|row| bar(app, row) != [1, 3].contains(&row))
        };
        client.wait("the chosen bars", hidden)?;
        client.wait("the settings saved", |app| {
            let settings = &app.world().non_send::<HostOwner>().settings;
            !settings.preference_save_pending()
        })?;
        drop(client);

        started(&path)?.wait("the chosen bars", hidden)
    })
}

#[test]
fn low_hit_points_mana_and_capacity_are_red() -> TestResult {
    use oteryn_session::{
        ActorVitals, AppliedDelta, SessionEvent, inventory_capacity::InventoryCapacity,
    };
    scenario(|| {
        let vitals = |server_sequence, health, mana| {
            SessionEvent::ActorVitals(AppliedDelta {
                server_sequence,
                base_revision: server_sequence - 1,
                new_revision: server_sequence,
                value: ActorVitals {
                    health,
                    max_health: 1000,
                    mana,
                    max_mana: 1000,
                    soul: 1,
                    harmony: 0,
                    serene: false,
                    death_occurrence_id: None,
                },
            })
        };
        let capacity = |server_sequence, free| {
            SessionEvent::InventoryCapacity(AppliedDelta {
                server_sequence,
                base_revision: server_sequence - 1,
                new_revision: server_sequence,
                value: InventoryCapacity {
                    capacity: 100_000,
                    free,
                },
            })
        };
        fn red(app: &mut App) -> Vec<usize> {
            let world = app.world_mut();
            let mut rows: Vec<usize> = world
                .query::<(&ResourceValue, &TextColor)>()
                .iter(world)
                .filter(|(_, tint)| tint.0 == Color::srgb_u8(178, 34, 34))
                .map(|(row, _)| row.0)
                .collect();
            rows.sort_unstable();
            rows
        }
        let mut client = Client::new(SIZES[1], |_, outbox| {
            outbox.push(vec![vitals(2, 299, 1000), capacity(2, 20_001)]);
            Ok(())
        })?;
        client.wait("red hit points", |app| red(app) == [2])?;
        client
            .outbox
            .push(vec![vitals(3, 300, 290), capacity(3, 20_000)]);
        client.wait("red mana and capacity", |app| red(app) == [3, 5])
    })
}

/// `bindAutoPress` of OTClient's scrollbar: a held arrow steps at the press, again after 250 ms
/// and then every 30 ms; the release adds nothing.
#[test]
fn a_held_scroll_arrow_keeps_scrolling() -> TestResult {
    scenario(|| {
        let folder = tempfile::tempdir()?;
        let mut client = started(&folder.path().join("preferences.json"))?;
        let list = {
            let world = client.app.world();
            let mut current = world.resource::<GameRegions>().skills;
            while world.get::<bevy::ui_widgets::ScrollArea>(current).is_none() {
                current = world.get::<ChildOf>(current).ok_or("the list")?.parent();
            }
            current
        };
        let at = |app: &App| app.world().get::<ScrollPosition>(list).map(|place| place.y);
        let start = at(&client.app).ok_or("the place")?;
        let pressed = std::time::Instant::now();
        client.hold_down("the arrow", arrow)?;
        let first = at(&client.app).ok_or("the place")?;
        assert!(first > start, "the press did not scroll");
        client.wait("the next step", |app| at(app).is_some_and(|y| y > first))?;
        assert!(pressed.elapsed() >= std::time::Duration::from_millis(250));
        client.drop_held()?;
        let last = at(&client.app);
        for _ in 0..3 {
            client.app.update();
        }
        assert_eq!(at(&client.app), last, "the arrow scrolls after the release");
        Ok(())
    })
}

/// A menu higher than the window starts at its top edge and scrolls to the last entry.
#[test]
fn the_wheel_reaches_the_last_entry_of_a_menu_higher_than_the_window() -> TestResult {
    scenario(|| {
        for size in SIZES {
            let mut client = Client::new(size, |_, _| Ok(()))?;
            let world = client.app.world_mut();
            let skins = world.resource::<Skins>();
            let look = context_menu::look(skins);
            let items: Vec<_> = (0..90)
                .map(|row| Item::entry(format!("Row {row}")))
                .collect();
            let (menu, layer) = context_menu::spawn(
                &mut world.commands(),
                &look,
                Vec2::splat(300.),
                None,
                &items,
            );
            let last = *menu.entries.last().ok_or("no entries")?;
            world.commands().entity(last).observe(
                move |_: On<Activate>, mut commands: Commands| {
                    commands.entity(layer).try_despawn();
                },
            );
            world.flush();
            let first = *menu.entries.first().ok_or("no entries")?;
            client.shown("the first entry", |_| Some(first))?;
            client.click_scrolled("the last entry", |app| {
                app.world().get_entity(last).is_ok().then_some(last)
            })?;
            client.wait("the closed menu", |app| {
                app.world().get_entity(layer).is_err()
            })?;
        }
        Ok(())
    })
}

/// `setupUIButtons` of OTClient's skills: the title bar has the menu and the Character page.
#[test]
fn the_title_bar_opens_the_menu_and_the_character_page() -> TestResult {
    use crate::bevy_shell::game_ui::hud_panes::SkillsHeader;
    fn header(app: &mut App, wanted: SkillsHeader) -> Option<Entity> {
        let world = app.world_mut();
        world
            .query::<(Entity, &SkillsHeader)>()
            .iter(world)
            .find_map(|(entity, button)| (*button == wanted).then_some(entity))
    }
    scenario(|| {
        let folder = tempfile::tempdir()?;
        let mut client = started(&folder.path().join("preferences.json"))?;
        client.click("the menu button", |app| header(app, SkillsHeader::Menu))?;
        client.wait("the menu of the skills", |app| {
            menu_entry(app, "Offline Training").is_some()
        })?;
        client.choose("Offline Training")?;
        client.wait("no offline training bar", |app| {
            let layout = &app.world().non_send::<HostOwner>().settings.preferences;
            !layout.skills_layout.bar_shown(SkillsBar::OfflineTraining)
        })?;
        client.click("the character button", |app| {
            header(app, SkillsHeader::Character)
        })?;
        client.wait("the Character page", |app| {
            let owner = app.world().non_send::<HostOwner>();
            owner
                .play
                .as_ref()
                .is_some_and(|play| play.link.cyclopedia_character_panel().open)
        })
    })
}

/// The sidebar works beside the open options: its button opens the page and its cross closes.
#[test]
fn the_character_button_and_the_vip_cross_work_beside_the_options() -> TestResult {
    use crate::bevy_shell::ui::Control as Toolbar;
    use crate::bevy_shell::{
        game_ui::{
            LocksInput,
            hud_panes::{SkillsHeader, TitleButton, Widget},
            modal::CapturesKeys,
            options::OptionsDialog,
        },
        ui::toolbar::{grid::ControlButton, open_toolbar},
    };
    scenario(|| {
        let folder = tempfile::tempdir()?;
        let mut client = started(&folder.path().join("preferences.json"))?;
        let mut owner = client.app.world_mut().non_send_mut::<HostOwner>();
        if !owner.settings.preferences.panel_visible("vip") {
            assert!(open_toolbar(&mut owner, Toolbar::Panel("vip")));
        }
        owner.open_graphics();
        assert!(owner.preferences_draft().is_some());
        client.app.update();
        let world = client.app.world_mut();
        let cross = world
            .query::<(Entity, &TitleButton)>()
            .iter(world)
            .find_map(|(entity, button)| {
                (*button == TitleButton::Close(Widget::Vip)).then_some(entity)
            })
            .ok_or("the cross of the VIP list")?;
        let character = world
            .query::<(Entity, &SkillsHeader)>()
            .iter(world)
            .find_map(|(entity, button)| (*button == SkillsHeader::Character).then_some(entity))
            .ok_or("the character button")?;
        let party = world
            .query::<(Entity, &ControlButton)>()
            .iter(world)
            .find_map(|(entity, button)| {
                matches!(button, ControlButton::Grid(Toolbar::Party)).then_some(entity)
            })
            .ok_or("the party button")?;
        // A hotkey page that asks for a key keeps the whole input.
        let window = world
            .query_filtered::<Entity, With<OptionsDialog>>()
            .iter(world)
            .next()
            .ok_or("the options window")?;
        for custom in [true, false] {
            if custom {
                world.entity_mut(window).insert(LocksInput);
            } else {
                world.entity_mut(window).insert(CapturesKeys);
            }
            world.trigger(Activate { entity: party });
            let owner = world.non_send::<HostOwner>();
            let play = owner.play.as_ref().ok_or("play")?;
            assert!(!play.link.party_panel().open, "custom {custom}");
            world
                .entity_mut(window)
                .remove::<(LocksInput, CapturesKeys)>();
        }
        for entity in [cross, character, party] {
            client.app.world_mut().trigger(Activate { entity });
        }
        let owner = client.app.world().non_send::<HostOwner>();
        assert!(!owner.settings.preferences.panel_visible("vip"));
        let play = owner.play.as_ref().ok_or("play")?;
        assert!(play.link.cyclopedia_character_panel().open);
        assert!(play.link.party_panel().open);
        Ok(())
    })
}
