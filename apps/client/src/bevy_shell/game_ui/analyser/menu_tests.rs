//! The menus of the analysers in the whole client: `modules/game_analyser/classes/*.lua`.
use super::*;
use crate::bevy_shell::click_harness::{Client, SIZES, scenario};
use bevy::input::{ButtonState, keyboard::Key};
use oteryn_session::analyser_transport::AnalyserItemCount;

type TestResult<T = ()> = Result<T, Box<dyn std::error::Error>>;

fn header(tool: Tool) -> impl Fn(&mut App) -> Option<Entity> {
    move |app| {
        let world = app.world_mut();
        world
            .query::<(Entity, &menu::Header)>()
            .iter(world)
            .find_map(|(entity, header)| (header.tool == tool).then_some(entity))
    }
}

fn texts(rows: &[&str]) -> Vec<String> {
    rows.iter().map(|row| (*row).to_owned()).collect()
}

/// Opens the analyser alone and its menu with the right button.
fn menu_of(client: &mut Client, tool: Tool) -> TestResult<Vec<String>> {
    open(client.app.world().non_send::<HostOwner>(), tool);
    client.scroll_sidebar_to("the analyser", header(tool))?;
    client.player_right_click("the analyser's header", header(tool))?;
    Ok(client.menu_rows())
}

#[test]
fn each_analyser_offers_reset_first_and_its_own_entries() -> TestResult {
    let gauges = |target: &str, unit: &str| {
        vec![
            target.to_owned(),
            format!("{unit} gauge [x]"),
            format!("{unit} graph [x]"),
        ]
    };
    let hour = |unit: &str| {
        let mut rows = vec![
            format!("Set {unit} Per Hour Target"),
            format!("{unit} Per Hour Gauge [x]"),
            format!("{unit} Per Hour Graph [x]"),
        ];
        rows.splice(0..0, ["Reset Data".to_owned(), "-".to_owned()]);
        rows
    };
    let mut impact = texts(&[
        "Reset Data",
        "Reset All-Time High",
        "Show Session Values",
        "-",
    ]);
    impact.extend(gauges("Set DPS target", "DPS"));
    impact.extend(texts(&["-", "Damage Types [x]", "-"]));
    impact.extend(gauges("Set HPS target", "HPS"));
    let mut xp = hour("XP");
    xp.splice(1..1, texts(&["-", "Show Raw XP [x]"]));
    let expected = [
        (
            Tool::Hunting,
            texts(&[
                "Start New Session",
                "-",
                "Show Raw XP",
                "-",
                "Copy to Clipboard",
                "Save to File",
                "Export to Json",
            ]),
        ),
        (Tool::Impact, impact),
        (
            Tool::Input,
            texts(&[
                "Reset Data",
                "Show Session Values",
                "-",
                "Show Damage Graph [x]",
                "Show Damage Types [x]",
                "Show Damage Sources [x]",
                "-",
                "Copy to Clipboard",
            ]),
        ),
        (Tool::Loot, hour("Loot")),
        (Tool::Supply, hour("Supply")),
        (Tool::Xp, xp),
        (
            Tool::Party,
            texts(&["Copy to Clipboard", "Copy to LootSplitter"]),
        ),
        (
            Tool::Bosses,
            texts(&["sort by cooldown [x]", "sort by name"]),
        ),
        (Tool::LootTracker, texts(&["Drop Tracker Configuration"])),
    ];
    scenario(|| {
        let mut client = Client::new(SIZES[1], |_, outbox| {
            outbox.bevy_analyser_initialize();
            outbox.bevy_bosstiary_initialize();
            Ok(())
        })?;
        for (tool, mut rows) in expected {
            rows.extend(texts(&["-", "Details"]));
            assert_eq!(menu_of(&mut client, tool)?, rows, "{tool:?}");
            client.key(KeyCode::Escape, Key::Escape, ButtonState::Pressed)?;
            client.key(KeyCode::Escape, Key::Escape, ButtonState::Released)?;
            client.wait("the menu closed", |app| {
                let world = app.world_mut();
                world
                    .query_filtered::<Entity, With<menu::Open>>()
                    .iter(world)
                    .next()
                    .is_none()
            })?;
            assert!(client.menu_rows().is_empty(), "{tool:?}");
            assert!(client.link()?.analyser_panel().open_tools.contains(&tool));
            client.link()?.analyser_close();
            client.app.update();
        }
        // The entry names the values that it changes to.
        menu_of(&mut client, Tool::Impact)?;
        client.choose("Show Session Values")?;
        client.wait("the session values", |app| {
            let owner = app.world().non_send::<HostOwner>();
            owner
                .play
                .as_ref()
                .is_some_and(|play| play.link.analyser_panel().display.impact_session)
        })?;
        assert_eq!(
            menu_of(&mut client, Tool::Impact)?
                .get(2)
                .map(String::as_str),
            Some("Show Current Values")
        );
        Ok(())
    })
}

#[test]
fn save_to_file_and_export_to_json_name_the_file_after_the_session() -> TestResult {
    let folder = tempfile::tempdir()?;
    let (mut app, _outbox) = app_at(Some(folder.path().join("client.json")))?;
    select(&mut app, Tool::Hunting)?;
    for (caption, ending, content) in [
        ("Save to File", ".txt", "150 gained"),
        ("Export to Json", ".json", "\"XPGain\": 150"),
    ] {
        choose_from_menu(&mut app, caption)?;
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        let file = loop {
            app.update();
            let mut names = Vec::new();
            for entry in std::fs::read_dir(folder.path())? {
                names.push(entry?.path());
            }
            let saved = app
                .world()
                .non_send::<HostOwner>()
                .play
                .as_ref()
                .and_then(|play| play.link.analyser_panel().feedback)
                == Some("Hunt report saved");
            let named = names.into_iter().find(|path| {
                path.file_name()
                    .and_then(|name| name.to_str())
                    .is_some_and(|name| {
                        name.starts_with("Hunting_Session_") && name.ends_with(ending)
                    })
            });
            if let Some(path) = named.filter(|_| saved) {
                break path;
            }
            if std::time::Instant::now() >= deadline {
                return Err(format!("{caption} saved no file").into());
            }
            std::thread::yield_now();
        };
        assert!(
            std::fs::read_to_string(file)?.contains(content),
            "{caption}"
        );
    }
    Ok(())
}

fn row(item: u32) -> impl Fn(&mut App) -> Option<Entity> {
    move |app| {
        let world = app.world_mut();
        world
            .query::<(Entity, &drop_rows::Row)>()
            .iter(world)
            .find_map(|(entity, row)| (row.0 == item).then_some(entity))
    }
}

#[test]
fn a_right_click_on_a_tracked_item_removes_it_or_all_of_them() -> TestResult {
    scenario(|| {
        let mut client = Client::new(SIZES[1], |owner, outbox| {
            outbox.bevy_hud_fixture(&[], None);
            let mut corpse_items = Vec::new();
            for item in [202, 204, 206] {
                corpse_items.push(AnalyserItemCount {
                    item_type: std::num::NonZeroU32::new(item).ok_or("item")?,
                    count: std::num::NonZeroU16::new(3).ok_or("count")?,
                });
            }
            outbox.push(vec![SessionEvent::AnalyserFacts(AppliedDelta {
                server_sequence: 1,
                base_revision: 1,
                new_revision: 2,
                value: vec![AnalyserFact::KillLoot {
                    race: None,
                    corpse_items,
                    gold: 0,
                }],
            })]);
            open(owner, Tool::LootTracker);
            let play = owner.play.as_ref().ok_or("play")?;
            for item in ["202", "204", "206"] {
                play.link.analyser_track_item(item, true);
            }
            Ok(())
        })?;
        let tracked = |client: &Client| -> TestResult<Vec<u32>> {
            let panel = client.link()?.analyser_panel();
            Ok(panel.loot_tracked.into_iter().collect())
        };
        assert_eq!(tracked(&client)?, [202, 204, 206]);
        client.scroll_sidebar_to("the second item", row(204))?;
        client.player_right_click("the second item", row(204))?;
        assert_eq!(client.menu_rows(), ["Remove", "Remove All"]);
        client.choose("Remove")?;
        assert_eq!(tracked(&client)?, [202, 206]);
        client.wait("the row gone", |app| row(204)(app).is_none())?;
        client.scroll_sidebar_to("the first item", row(202))?;
        client.player_right_click("the first item", row(202))?;
        client.choose("Remove All")?;
        assert!(tracked(&client)?.is_empty());
        Ok(())
    })
}
