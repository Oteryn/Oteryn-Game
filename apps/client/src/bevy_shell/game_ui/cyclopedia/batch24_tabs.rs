//! Every tab of the character window shows its own answer, in the whole client.
use super::{cyclopedia::Group, *};
use crate::bevy_shell::click_harness::{Client, SIZES, TestResult, scenario};
use oteryn_client_runtime::{
    account_achievements::{AccountAchievementRow, AccountAchievementsResult},
    character_info_panel::CharacterTitle,
    cyclopedia_character::{
        Badge, EquippedItem, KillStatus, StoreSummary, achievements::AchievementPage,
        badge_visibility, combat::CombatStat, combat::CombatStats, gallery, items, kill_credits,
        profile::Profile,
    },
    raw_feature::FeatureCommand,
};

const CHARACTER: [u8; 16] = [7; 16];
const REFUSED: &str = "The server refused the character query";

/// The tabs in window order; the kill credits come last, for a session that has them.
fn tabs() -> impl Iterator<Item = Tab> {
    Tab::ALL.into_iter().chain([Tab::KillCredits])
}

/// A line that only this tab's answer gives.
fn line(tab: Tab) -> &'static str {
    match tab {
        Tab::General => "Experience: 987,654",
        Tab::Character(CharacterTab::Offence) => "Chance: + 12.3%",
        Tab::Character(CharacterTab::Defence) => "Armor Value: 37",
        Tab::Character(CharacterTab::Misc) => "Momentum: + 4.56%",
        Tab::Character(CharacterTab::RecentDeaths) => "Died at Level 41 by Dragon",
        Tab::Character(CharacterTab::RecentPvpKills) => "Fallen Rival",
        Tab::Character(CharacterTab::Achievements) => "First Discovery",
        Tab::Items => "sword: 2",
        Tab::Character(CharacterTab::Appearances) => "Shining Nobleman",
        Tab::Mounts => "Armoured War Horse",
        Tab::Familiars => "Skullfrost",
        Tab::Character(CharacterTab::StoreSummary) => "Prey wildcards: 3",
        Tab::Character(CharacterTab::Inspection) => "You are inspecting: Explorer",
        Tab::Badges => "Fledgeling Hero — Earned",
        Tab::Titles => "Admirer of the Crown | Earned",
        Tab::KillCredits => "Victim 51515151",
        Tab::Character(CharacterTab::GeneralStats) => "Level: 42",
    }
}

/// Capability, command type and bytes of the read that the tab sends.
fn read(tab: Tab) -> (u32, u32, &'static [u8]) {
    let bytes: &[u8] = match tab {
        Tab::General | Tab::Character(CharacterTab::GeneralStats) => &[1, 0, 0, 20],
        Tab::Character(CharacterTab::Offence) => &[8, 0, 0, 20],
        Tab::Character(CharacterTab::Defence) => &[9, 0, 0, 148],
        Tab::Character(CharacterTab::Misc) => &[10, 0, 0, 20],
        Tab::Character(CharacterTab::RecentDeaths) => &[2, 0, 0, 20],
        Tab::Character(CharacterTab::RecentPvpKills) => &[3, 0, 0, 20],
        Tab::Character(CharacterTab::Achievements) => &[128, 0],
        Tab::Items => &[130, 0, 0],
        Tab::Character(CharacterTab::Appearances) | Tab::Mounts | Tab::Familiars => &[129, 0, 0],
        Tab::Character(CharacterTab::StoreSummary) => &[6, 0, 0, 20],
        Tab::Character(CharacterTab::Inspection) => &[132],
        Tab::Badges => return (199, 387, &[0xf0, 0]),
        Tab::Titles => return (97, 113, &[0, 0, 0, 1]),
        Tab::KillCredits => return (595, 6354, &[0, 0, 20]),
    };
    (199, 388, bytes)
}

fn general() -> TestResult<Vec<u8>> {
    wire(
        TabView::GeneralStats(GeneralStats {
            level: 42,
            experience: 987_654,
            magic_level: 9,
            skills: [11, 12, 13, 14, 15, 16, 17],
            stamina_minutes: 125,
            offline_training_minutes: 60,
            last_vitals: Some((444, 222)),
        })
        .encode_extended(&TabExtension {
            vocation_id: Some(6),
            deaths: None,
        }),
    )
}

fn combat(tab: CharacterTab, stat: CombatStat, value: i64) -> TestResult<Vec<u8>> {
    let mut stats = wire(CombatStats::new(tab, 1_700_000_000_000, 1, 1))?;
    wire(stats.set(stat, value))?;
    wire(TabView::Combat(stats).encode())
}

fn wire<T, E: std::fmt::Debug>(value: Result<T, E>) -> TestResult<T> {
    value.map_err(|error| format!("{error:?}").into())
}

/// The answers of `cyclopedia_character_wire` of the server, of its character info query (97) and
/// of `player_kill_credits_wire` (595).
fn answer(tab: Tab) -> TestResult<Vec<u8>> {
    match tab {
        Tab::General | Tab::Character(CharacterTab::GeneralStats) => general(),
        Tab::Character(tab @ CharacterTab::Offence) => {
            combat(tab, CombatStat::CriticalChance, 123_000)
        }
        Tab::Character(tab @ CharacterTab::Defence) => combat(tab, CombatStat::Armor, 37),
        Tab::Character(tab @ CharacterTab::Misc) => combat(tab, CombatStat::Momentum, 45_600),
        Tab::Character(CharacterTab::RecentDeaths) => wire(
            TabView::RecentDeaths(vec![(
                1_700_000_000_123,
                "Died at Level 41 by Dragon".into(),
            )])
            .encode_extended(&TabExtension {
                vocation_id: None,
                deaths: Some(vec![DeathDetails {
                    level: 41,
                    killer: "Dragon".into(),
                    most_damage: "Dragon".into(),
                    unjustified: false,
                }]),
            }),
        ),
        Tab::Character(CharacterTab::RecentPvpKills) => wire(
            TabView::RecentPvpKills(vec![(
                1_700_000_000_456,
                KillStatus::Unjustified,
                "Fallen Rival".into(),
            )])
            .encode(),
        ),
        Tab::Character(CharacterTab::Achievements) => wire(
            AchievementPage {
                character: CHARACTER,
                name: "Explorer".into(),
                page: AccountAchievementsResult {
                    total_points: 1,
                    fact_count: 1,
                    page: 0,
                    has_more: false,
                    rows: vec![AccountAchievementRow {
                        key: "oteryn:achievement/first_discovery".into(),
                        name: "First Discovery".into(),
                        description: "A confirmed discovery".into(),
                        grade: 1,
                        points: 1,
                        earned_at: 1_700_000_000_123,
                        secret: false,
                    }],
                },
            }
            .encode(),
        ),
        Tab::Items => wire(
            items::Page {
                offset: 0,
                total: 1,
                rows: vec![items::Row {
                    definition: "oteryn:item/sword".into(),
                    quantities: [2, 0, 0, 0],
                }],
            }
            .encode(),
        ),
        Tab::Character(CharacterTab::Appearances) | Tab::Mounts | Tab::Familiars => wire(
            gallery::Page {
                offset: 0,
                total: 3,
                entries: vec![
                    gallery::Entry {
                        kind: gallery::Kind::Outfit,
                        key: "oteryn:content.outfit.shining_nobleman".into(),
                        look_type: 132,
                    },
                    gallery::Entry {
                        kind: gallery::Kind::Mount,
                        key: "oteryn:content.mount.armoured_war_horse".into(),
                        look_type: 426,
                    },
                    gallery::Entry {
                        kind: gallery::Kind::Familiar,
                        key: "oteryn:content.familiar.skullfrost".into(),
                        look_type: 992,
                    },
                ],
            }
            .encode(),
        ),
        Tab::Character(CharacterTab::StoreSummary) => wire(
            TabView::StoreSummary(StoreSummary {
                blessings: Vec::new(),
                permanent_prey_slots: 1,
                prey_wildcards: 3,
                hirelings: 0,
                purchased_furniture: None,
            })
            .encode(),
        ),
        Tab::Character(CharacterTab::Inspection) => wire(
            Profile {
                character: CHARACTER,
                name: "Explorer".into(),
                badges: Vec::new(),
                equipment: vec![EquippedItem {
                    slot: 5,
                    definition: "oteryn:item/shield".into(),
                    quantity: 1,
                }],
            }
            .encode(),
        ),
        Tab::Badges => wire(
            badge_visibility::Reply {
                earned: vec![Badge::FledgelingHero],
                hidden: Vec::new(),
            }
            .encode(),
        ),
        Tab::Titles => {
            // One earned title and none selected.
            let mut payload = vec![0; 69];
            payload.extend([1, CharacterTitle::AdmirerOfTheCrown.id(), 0]);
            Ok(payload)
        }
        Tab::KillCredits => {
            let mut occurrence = [9; 16];
            occurrence[6] = 0x70;
            occurrence[8] = 0x80;
            kill_credits::encode_reply(&[kill_credits::PlayerKillCredit {
                occurrence,
                victim: [0x51; 16],
                at_unix_ms: 1_700_000_000_789,
                final_blow: true,
            }])
            .ok_or_else(|| "kill credits".into())
        }
    }
}

fn result(status: CommandStatus, payload: Vec<u8>) -> GatedCommandResult {
    GatedCommandResult {
        command_id: 1,
        server_sequence: 1,
        status,
        payload,
    }
}

/// The next read of the window, with exactly the bytes of the tab.
fn requested(client: &mut Client, tab: Tab) -> TestResult<FeatureCommand> {
    let (capability, kind, bytes) = read(tab);
    let outbox = client.outbox.clone();
    // The window's reads wait in its own queue until the session asks for its next command.
    let (_, idle) = tokio::sync::mpsc::unbounded_channel();
    let mut commands = std::mem::replace(&mut client.commands, idle);
    let mut found = None;
    let sent = client.wait(&format!("the read of {tab:?}"), |_| {
        while let Ok(command) = outbox.poll_cyclopedia_command(&mut commands) {
            eprintln!("[DBG] {tab:?} got {command:?}");
            if let PlayCommand::Feature(command) = command
                && (command.capability, command.kind) == (capability, kind)
            {
                let store = Tab::Character(CharacterTab::StoreSummary);
                if tab != store && command.payload == read(store).2 {
                    // The Blessings button of the side panel reads on its own.
                    if let Ok(payload) = answer(store) {
                        outbox.bevy_cyclopedia_result(&result(CommandStatus::Accepted, payload));
                    }
                    continue;
                }
                // The tab before may still ask again; its command has another kind.
                found = Some(command);
                return true;
            }
        }
        false
    });
    client.commands = commands;
    eprintln!("[DBG] {tab:?} ok={} waiting={}", sent.is_ok(), client.link()?.cyclopedia_request_waiting());
    sent?;
    let command = found.ok_or("no character read")?;
    assert_eq!(command.kind, kind, "{tab:?}");
    assert_eq!(command.payload, bytes, "{tab:?}");
    Ok(command)
}

/// Checks the read of the tab and answers it as the server does.
fn serve(client: &mut Client, tab: Tab) -> TestResult {
    let accepted = result(CommandStatus::Accepted, answer(tab)?);
    if tab == Tab::Character(CharacterTab::Achievements) {
        let outbox = client.outbox.clone();
        // Other queued commands come before it.
        let attempt = (0..=client.commands.len())
            .find_map(|_| outbox.take_test_character_read(&mut client.commands))
            .ok_or("no achievement read")?;
        let sent = attempt.command();
        assert_eq!(
            (sent.capability, sent.kind, sent.payload.as_slice()),
            read(tab)
        );
        outbox.finish_test_character_read(attempt, accepted)?;
        return Ok(());
    }
    let command = requested(client, tab)?;
    if tab == Tab::Titles {
        client.outbox.bevy_properties_result(&command, &accepted);
    } else {
        client.outbox.bevy_cyclopedia_result(&accepted);
    }
    if tab == Tab::Character(CharacterTab::StoreSummary)
        && client.link()?.cyclopedia_request_waiting()
    {
        // The Blessings button asked with the same bytes before or after the page.
        requested(client, tab)?;
        client.outbox.bevy_cyclopedia_result(&accepted);
    }
    if tab == Tab::Character(CharacterTab::Misc) {
        // The stamina and training of this page come from a second read.
        requested(client, Tab::General)?;
        let general = result(CommandStatus::Accepted, general()?);
        client.outbox.bevy_cyclopedia_result(&general);
    }
    Ok(())
}

fn control(app: &mut App, kind: Kind) -> Option<Entity> {
    let world = app.world_mut();
    world
        .query_filtered::<(Entity, &Control), Without<bevy::ui::InteractionDisabled>>()
        .iter(world)
        .find_map(|(entity, control)| (control.kind == kind).then_some(entity))
}

/// The one tab that is marked, and the lines of the page under the tabs.
fn shown(app: &mut App) -> (Vec<Tab>, Vec<String>) {
    let world = app.world_mut();
    let marked: Vec<Tab> = world
        .query_filtered::<&Control, With<bevy::ui::Checked>>()
        .iter(world)
        .filter_map(|control| match control.kind {
            Kind::Tab(tab) => Some(tab),
            _ => None,
        })
        .collect();
    let mut lines = Vec::new();
    let mut texts = world.query::<(Entity, Option<&Text>, Option<&Children>)>();
    for (entity, text, children) in texts.iter(world) {
        // A label and its value stand in one line.
        let mut cells = children
            .into_iter()
            .flatten()
            .filter_map(|child| world.get::<Text>(*child));
        let line = match (text, cells.next(), cells.next()) {
            (Some(text), ..) => text.0.clone(),
            (None, Some(label), Some(value)) => format!("{}: {}", label.0, value.0),
            _ => continue,
        };
        let mut parents = std::iter::successors(Some(entity), |entity| {
            world.get::<ChildOf>(*entity).map(ChildOf::parent)
        });
        if parents.any(|entity| {
            world
                .get::<Name>(entity)
                .is_some_and(|name| name.as_str() == "cyclopedia.page")
        }) {
            lines.push(line);
        }
    }
    if marked == [Tab::Titles] {
        // The list draws only the titles in its view.
        lines.extend(super::super::feature_forms::shown_lines(app.world()));
    }
    (marked, lines)
}

/// Whether the line of the tab can be seen, so its group is open.
fn group_open(app: &mut App, tab: Tab) -> bool {
    control(app, Kind::Tab(tab)).is_some_and(|line| {
        std::iter::successors(Some(line), |entity| {
            app.world().get::<ChildOf>(*entity).map(ChildOf::parent)
        })
        .all(|entity| {
            (app.world().get::<Node>(entity)).is_none_or(|node| node.display != Display::None)
        })
    })
}

fn has(lines: &[String], line: &str) -> bool {
    lines.iter().any(|row| row.contains(line))
}

/// Fails when the page of the tab holds a line of another tab.
fn only_own_lines(app: &mut App, tab: Tab) {
    let (marked, lines) = shown(app);
    assert_eq!(marked, [tab]);
    for other in tabs().filter(|other| *other != tab) {
        assert!(
            !has(&lines, line(other)),
            "{tab:?} shows {other:?}: {lines:?}"
        );
    }
}

#[test]
fn every_tab_shows_its_own_rows_and_none_of_the_tab_before() -> TestResult {
    scenario(|| {
        for size in SIZES {
            let mut client = Client::new(size, |_, outbox| {
                outbox.bevy_cyclopedia_initialize(true, true, true);
                outbox.bevy_kill_credits_initialize();
                Ok(())
            })?;
            client.drain();
            open_cyclopedia(&mut client.app)?;
            // The window opens on the general page and reads it at once.
            for tab in tabs() {
                if tab == Tab::Titles {
                    // The banners read the own titles as soon as the session has them.
                    client.outbox.bevy_character_info_selected();
                    serve(&mut client, tab)?;
                }
                if tab != Tab::General {
                    // A tab in a closed group takes a click on the group first.
                    let group = Group::of(tab);
                    if group != Group::Closed && !group_open(&mut client.app, tab) {
                        client.click_scrolled("group", |app| control(app, Kind::Group(group)))?;
                        client.wait("the opened group", |app| group_open(app, tab))?;
                    }
                    client.click_scrolled("tab", |app| control(app, Kind::Tab(tab)))?;
                    client.wait("the clicked tab marked", |app| shown(app).0 == [tab])?;
                    only_own_lines(&mut client.app, tab);
                }
                if tab == Tab::Character(CharacterTab::Defence) {
                    // The server refuses this page once; the rows of Offence stay away.
                    requested(&mut client, tab)?;
                    let refused = result(CommandStatus::Rejected, Vec::new());
                    client.outbox.bevy_cyclopedia_result(&refused);
                    client.wait("the refusal", |app| has(&shown(app).1, REFUSED))?;
                    only_own_lines(&mut client.app, tab);
                    assert!(!has(&shown(&mut client.app).1, line(tab)));
                    client.click_scrolled("Refresh", |app| control(app, Kind::Refresh))?;
                }
                serve(&mut client, tab)?;
                client.wait(line(tab), |app| has(&shown(app).1, line(tab)))?;
                only_own_lines(&mut client.app, tab);
                assert!(!has(&shown(&mut client.app).1, REFUSED));
            }
        }
        Ok(())
    })
}

#[test]
fn an_answer_during_a_press_does_not_take_the_button_from_under_the_pointer() -> TestResult {
    scenario(|| {
        let mut client = Client::new(SIZES[0], |_, outbox| {
            outbox.bevy_cyclopedia_initialize(true, true, true);
            Ok(())
        })?;
        client.drain();
        open_cyclopedia(&mut client.app)?;
        serve(&mut client, Tab::General)?;
        let general = line(Tab::General);
        client.wait(general, |app| has(&shown(app).1, general))?;
        for _ in 0..3 {
            client.app.update();
        }
        let items = |app: &mut App| control(app, Kind::Tab(Tab::Items));
        let pressed = items(&mut client.app).ok_or("the tab")?;
        let mouse = |app: &mut App, down: bool| {
            let mut mouse = app.world_mut().resource_mut::<ButtonInput<MouseButton>>();
            if down {
                mouse.press(MouseButton::Left);
            } else {
                mouse.release(MouseButton::Left);
            }
        };
        mouse(&mut client.app, true);
        // The Blessings button of the side panel learns something in the meantime.
        client.outbox.bevy_blessings_details_initialize();
        client.app.update();
        client.app.update();
        assert_eq!(items(&mut client.app), Some(pressed), "drawn again");
        mouse(&mut client.app, false);
        client.wait("the page drawn again", |app| {
            items(app).is_some_and(|tab| tab != pressed)
        })
    })
}
