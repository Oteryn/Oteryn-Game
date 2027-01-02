//! Timestamps, levels, the saved log and a full tab bar, over the whole client.
use super::{
    super::*,
    batch9_channels::{console, line, local, ready, shows, speech, tab},
};
use crate::bevy_shell::{
    click_harness::{SIZES, TestResult, scenario},
    game_ui::live_client_tests::Live,
};
use commands::Tab;
use oteryn_client_runtime::chat::console::{COMMAND, encode_levels, encode_names};
use oteryn_client_ui::chat::ChannelTab;
use oteryn_session::test_support::wire::chat::{
    self, ChatLine, ChatRoomSet, ChatSpeechMode, line_extended,
};

const CAPABILITIES: [u32; 4] = [
    6,
    chat::CAPABILITY_CHAT_V1,
    line_extended::CAPABILITY_CHAT_PRIVATE_ECHO_V1,
    line_extended::CAPABILITY_CHAT_LINE_SEQUENCE_V1,
];
/// The caption of a tab with messages the player has not read.
const UNREAD: Color = Color::srgb_u8(247, 95, 95);

/// The drawn line with this text.
fn message(app: &App, text: &str) -> Option<(Entity, String)> {
    let world = app.world();
    world
        .resource::<ChatState>()
        .row_entities
        .iter()
        .find_map(|row| {
            let drawn = world.get::<EditableText>(*row)?.value().to_string();
            drawn.contains(text).then_some((*row, drawn))
        })
}

/// `HH:MM ` before the line.
fn stamped(line: &str) -> bool {
    let time = line.as_bytes();
    time.len() > 5
        && time[2] == b':'
        && time[5] == b' '
        && [0, 1, 3, 4].iter().all(|at| time[*at].is_ascii_digit())
}

fn says(live: &mut Live, revision: u64, text: &str) -> TestResult {
    line(live, revision, &speech(ChatSpeechMode::Say, text)?)
}

/// OTClient's `showTimestampsInConsole` and `showLevelsInConsole`: a line shows its time and
/// the level of its speaker only while the options are on.
#[test]
fn timestamps_and_levels_leave_the_lines_when_their_options_go_off() -> TestResult {
    scenario(|| {
        for size in SIZES {
            let mut live = console(size, &CAPABILITIES, ChatRoomSet::default())?;
            // Both are on in a new profile; the shared fixture leaves the levels out.
            let options = ["console.timestamps", "console.levels"];
            live.client.change_options("Console", &options[1..])?;
            says(&mut live, 1, "first words")?;
            // The client asks in the frame that finds the new speaker.
            live.client.wait("the question for the level", |app| {
                Live::play(app)
                    .is_some_and(|play| play.link.chat_panel().console.metadata.pending.is_some())
            })?;
            let names = encode_names(&["Ally".into()]).ok_or("names")?;
            live.server.command(1, COMMAND, &names)?;
            let levels = encode_levels(&[Some(8)]).ok_or("levels")?;
            live.server.accept(1, &levels)?;
            let mut drawn = None;
            let marked = live.client.wait("a line with time and level", |app| {
                drawn = message(app, "first words");
                drawn.as_ref().is_some_and(|(_, line)| {
                    stamped(line) && line.trim_end().ends_with(" Ally [8]: first words")
                })
            });
            marked.map_err(|error| format!("{error}: {drawn:?}"))?;

            // The window opens again on its last page.
            live.client.open_options(&options)?;
            live.client.close_options()?;
            says(&mut live, 2, "second words")?;
            let mut drawn = None;
            live.client.wait("the second line", |app| {
                drawn = message(app, "second words");
                drawn.is_some()
            })?;
            let (_, drawn) = drawn.ok_or("the second line")?;
            assert_eq!(drawn.trim_end(), "Ally: second words");
        }
        Ok(())
    })
}

/// The path field above "Append" and "Overwrite".
fn path_field(app: &mut App) -> Option<Entity> {
    let world = app.world_mut();
    let menu = world
        .query::<(&Text, &ChildOf)>()
        .iter(world)
        .find_map(|(text, parent)| {
            (text.0 == "Log file (absolute path)").then_some(parent.parent())
        })?;
    world
        .get::<Children>(menu)?
        .iter()
        .find(|child| world.get::<EditableText>(*child).is_some())
}

/// Saves Local Chat through the menu of its tab and waits until the file ends with it.
fn save(live: &mut Live, text: &str, path: &std::path::Path, how: &str) -> TestResult {
    let client = &mut live.client;
    client.wait("the line to save", |app| shows(app, text))?;
    client.player_right_click("the tab", |app| tab(app, &local()))?;
    client.choose("Save Messages As…")?;
    client.option_type("the path", path_field, path.to_str().ok_or("path")?)?;
    client.choose(how)?;
    let mut saved = String::new();
    let written = client.wait("the saved log", |app| {
        saved = std::fs::read_to_string(path).unwrap_or_default();
        saved.trim_end().ends_with(text) && app.world().resource::<ChatState>().menu.is_none()
    });
    written.map_err(|error| format!("{error}: {saved:?}").into())
}

/// OTClient's "Save Messages" of the tab menu writes all lines of the tab, the last one
/// included.
#[test]
fn the_saved_channel_log_ends_with_the_last_line() -> TestResult {
    scenario(|| {
        for size in SIZES {
            let folder = tempfile::tempdir()?;
            let path = folder.path().join("channel.txt");
            let mut live = console(size, &CAPABILITIES, ChatRoomSet::default())?;
            says(&mut live, 1, "first words")?;
            says(&mut live, 2, "second words")?;
            save(&mut live, "second words", &path, "Append")?;
            assert!(std::fs::read_to_string(&path)?.contains("Ally: first words"));

            says(&mut live, 3, "third words")?;
            save(&mut live, "third words", &path, "Overwrite")?;
            let saved = std::fs::read_to_string(&path)?;
            for text in ["first words", "second words", "third words"] {
                assert_eq!(saved.matches(text).count(), 1, "{text}: {saved}");
            }
        }
        Ok(())
    })
}

fn caption_colour(app: &mut App, wanted: &Tab) -> Option<Color> {
    let tab = tab(app, wanted)?;
    let world = app.world();
    world
        .get::<Children>(tab)?
        .iter()
        .find_map(|child| world.get::<TextColor>(child).map(|colour| colour.0))
}

/// Clicks the right arrow of the tab bar until the tab is selected.
fn next_to(live: &mut Live, wanted: &Tab) -> TestResult {
    // Server Log, Loot and NPCs come before the first conversation.
    for _ in 0..5 {
        for _ in 0..3 {
            live.client.app.update();
        }
        let app = &mut live.client.app;
        let selected =
            tab(app, wanted).is_some_and(|tab| app.world().get::<bevy::ui::Checked>(tab).is_some());
        if selected {
            return Ok(());
        }
        live.client.click("the next tab", |app| {
            let world = app.world_mut();
            world
                .query::<(Entity, &Control)>()
                .iter(world)
                .find_map(|(entity, control)| {
                    matches!(control.action, Action::NextTab).then_some(entity)
                })
        })?;
    }
    Err(format!("the arrow does not reach {wanted:?}").into())
}

/// Twelve players write to the character: more tabs than the bar has room for. The arrow
/// brings each one into view, as OTClient's `selectNextTab` does.
#[test]
fn the_arrow_brings_each_of_twelve_unread_tabs_into_view() -> TestResult {
    scenario(|| {
        for size in SIZES {
            let mut live = console(size, &CAPABILITIES, ChatRoomSet::default())?;
            live.private_tabs();
            let senders: Vec<String> = ('A'..='L')
                .map(|letter| format!("Distant Companion {letter}"))
                .collect();
            let conversation = |name: &String| Tab::Channel(ChannelTab::Conversation(name.clone()));
            for (revision, name) in (1..).zip(&senders) {
                let private = ChatLine::Private {
                    speaker_name: name.clone(),
                    text: format!("I am {name}"),
                };
                line(&mut live, revision, &private)?;
            }
            live.client.wait("twelve unread tabs", |app| {
                senders
                    .iter()
                    .all(|name| caption_colour(app, &conversation(name)) == Some(UNREAD))
            })?;
            ready(&mut live)?;
            for name in &senders {
                let wanted = conversation(name);
                next_to(&mut live, &wanted)?;
                live.client.reach(name, |app| tab(app, &wanted))?;
                let own = format!("I am {name}");
                live.client.wait(&own, |app| shows(app, &own))?;
                live.client.wait("a read tab", |app| {
                    caption_colour(app, &wanted) == Some(widgets::ACTIVE_TAB)
                })?;
            }
            // Behind the last tab the bar starts again.
            next_to(&mut live, &local())?;
            live.client.reach("Local Chat", |app| tab(app, &local()))?;
        }
        Ok(())
    })
}
