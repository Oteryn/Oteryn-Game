use super::*;
#[path = "batch17_charms.rs"]
mod batch17_charms;
#[path = "charm_price_cases.rs"]
mod charm_price_cases;
#[path = "rebuild_cases.rs"]
mod rebuild_cases;
#[path = "tracker_snapshot.rs"]
mod tracker_snapshot;
#[path = "window_cases.rs"]
mod window_cases;
use crate::{
    bevy_shell::game_ui::cyclopedia_navigation::CharmPage,
    combat_input::PlayCommand,
    play::{PlayView, play_channel},
};
use oteryn_client_runtime::{
    charm_progression::{self as progression, catalogue as wire},
    raw_feature::{FeatureCommand, GatedCommandResult},
};
type Result<T = ()> = std::result::Result<T, Box<dyn std::error::Error>>;
fn command(
    receiver: &mut tokio::sync::mpsc::UnboundedReceiver<PlayCommand>,
) -> Result<FeatureCommand> {
    let PlayCommand::Feature(command) = receiver.try_recv()? else {
        return Err("feature command required".into());
    };
    Ok(command)
}
/// The control that does this.
pub(super) fn control(app: &mut App, act: &Act) -> Option<Entity> {
    let world = app.world_mut();
    world
        .query::<(Entity, &Does)>()
        .iter(world)
        .find_map(|(entity, does)| (does.0 == *act).then_some(entity))
}
/// The Close button of the Cyclopedia window.
pub(super) fn close(app: &mut App) -> Option<Entity> {
    let world = app.world_mut();
    world
        .query_filtered::<Entity, With<super::super::cyclopedia_frame::Close>>()
        .iter(world)
        .next()
}
pub(super) fn click(app: &mut App, act: &Act) -> Result {
    let entity = control(app, act).ok_or_else(|| format!("no control for {act:?}"))?;
    app.world_mut().trigger(Activate { entity });
    Ok(())
}
pub(super) fn enabled(app: &mut App, act: &Act) -> bool {
    control(app, act).is_some_and(|entity| app.world().get::<InteractionDisabled>(entity).is_none())
}
pub(super) fn labels(app: &mut App) -> String {
    let world = app.world_mut();
    world
        .query::<&Text>()
        .iter(world)
        .map(|text| text.0.as_str())
        .collect::<Vec<_>>()
        .join("\n")
}
pub(super) fn hints(app: &mut App) -> String {
    let world = app.world_mut();
    world
        .query::<&HoverText>()
        .iter(world)
        .map(|hint| hint.0.as_str())
        .collect::<Vec<_>>()
        .join("\n")
}
/// Whether one line of the window is exactly this text.
pub(super) fn line(app: &mut App, text: &str) -> bool {
    labels(app).lines().any(|line| line == text)
}
/// Types into the search beside the charm's creatures.
fn type_target(app: &mut App, text: &str) -> Result {
    let world = app.world_mut();
    let source = world
        .query_filtered::<Entity, With<TargetSearch>>()
        .single(world)?;
    world.trigger(ValueChange {
        source,
        value: text.to_owned(),
        is_final: false,
    });
    app.update();
    Ok(())
}
/// Presses Yes or No in the open question.
fn reply(app: &mut App, word: &str) -> Result {
    let world = app.world_mut();
    let entity = world
        .query::<(&Text, &ChildOf)>()
        .iter(world)
        .find_map(|(text, parent)| (text.0 == word).then_some(parent.parent()))
        .ok_or_else(|| format!("no button {word}"))?;
    world.trigger(Activate { entity });
    app.update();
    Ok(())
}

/// The real charm catalogue, served in two pages: names, categories and effect descriptions.
fn charm_page(after: u16) -> wire::Page {
    let card = |race: u16, name: &str, category: &str, detail: &str| wire::Card {
        race,
        name: name.into(),
        category: category.into(),
        detail: detail.into(),
        ..Default::default()
    };
    if after == 0 {
        wire::Page {
            next: Some(1),
            categories: vec!["Major".into()],
            cards: vec![card(
                1,
                "Dodge",
                "Major",
                "Avoid a qualifying creature attack.",
            )],
        }
    } else {
        wire::Page {
            next: None,
            categories: vec!["Minor".into()],
            cards: vec![card(2, "Gut", "Minor", "More creature products.")],
        }
    }
}

fn creature(race: u16, name: &str) -> wire::Card {
    wire::Card {
        race,
        name: name.into(),
        category: "Amphibic".into(),
        outfit_look_type: 226,
        ..Default::default()
    }
}

/// A server of the Bestiary: two creatures on a page of its list.
struct Book {
    kills: u32,
    cards: Vec<wire::Card>,
    detail: &'static str,
    /// The cursor after each part of a detail.
    parts: u16,
    progress: Vec<u8>,
}
impl Book {
    fn new(kills: u32) -> Result<Self> {
        let mut book = Self {
            kills,
            cards: vec![
                creature(7, "Toad"),
                creature(9, "Frog"),
                creature(10, "Salamander"),
            ],
            detail: "Health: 20\r\nLoot (base content chances, before session modifiers):\r\n\
                     Gold coin: 1-2, 300000 ppm\r\nFrog leg: 1-1, 60000 ppm\r\n\
                     Frog charm: 1-1, 9000 ppm\r\n",
            parts: 0,
            progress: Vec::new(),
        };
        book.killed(kills)?;
        Ok(book)
    }
    fn killed(&mut self, kills: u32) -> Result {
        self.kills = kills;
        let reply = progression::CharmProgressionReply {
            totals: None,
            outcome: progression::CharmProgressionOutcome::Query,
            fee_gold: 0,
            // The server lists only creatures the player has killed.
            bestiary: match kills {
                0 => Vec::new(),
                _ => vec![progression::bestiary::BestiaryRaceProgress {
                    race: std::num::NonZeroU32::new(9).ok_or("race")?,
                    kill_count: kills,
                    kill_thresholds: [10, 20, 30],
                }],
            },
            charms: Default::default(),
        };
        self.progress =
            progression::encode_charm_progression_reply(&reply).map_err(|e| format!("{e:?}"))?;
        Ok(())
    }
    fn answer(&self, payload: &[u8]) -> Result<Vec<u8>> {
        let page = match payload.first() {
            Some(255) => {
                let request = wire::decode_request(payload).map_err(|e| format!("{e:?}"))?;
                self.page(request)
            }
            Some(254) => {
                charm_page(wire::decode_charm_request(payload).map_err(|e| format!("{e:?}"))?)
            }
            _ => return Ok(self.progress.clone()),
        };
        Ok(wire::encode_page(&page).map_err(|e| format!("{e:?}"))?)
    }
    fn page(&self, request: wire::Request) -> wire::Page {
        let categories = vec!["Amphibic".into()];
        if request.race == 0 {
            let mut cards: Vec<_> = (self.cards.iter())
                .filter(|card| card.race > request.after)
                .cloned()
                .collect();
            let more = cards.len() > 2;
            cards.truncate(2);
            return wire::Page {
                next: cards.last().map(|card| card.race).filter(|_| more),
                categories,
                cards,
            };
        }
        let cards = (self.cards.iter())
            .filter(|card| card.race == request.race)
            .map(|card| wire::Card {
                detail: self.detail.into(),
                tracker_key: Some(format!("oteryn:creature.{}", card.name.to_lowercase())),
                ..card.clone()
            })
            .collect();
        wire::Page {
            next: (request.after < self.parts).then_some(request.after + 1),
            categories,
            cards,
        }
    }
}

type Receiver = tokio::sync::mpsc::UnboundedReceiver<PlayCommand>;
struct Fixture {
    app: App,
    receiver: Receiver,
    outbox: crate::play::Outbox,
}
impl Fixture {
    /// The window of a session that has the Bestiary and its tracker, before its first frame.
    fn new() -> Result<Self> {
        let mut owner = HostOwner::new(None)?;
        let (link, receiver, outbox) = play_channel();
        link.use_shared_frontend();
        outbox.bevy_bestiary_initialize();
        tracker_snapshot::initialize_empty(&outbox)?;
        let mut view = PlayView::new(oteryn_renderer::TileCoord::new(100, 100), 7, &[])?;
        view.use_shared_frontend();
        link.charm_progression_open();
        owner.play = Some(ActivePlay { view, link });
        owner.phase = Phase::Playing;
        let mut app = App::new();
        app.add_plugins((
            MinimalPlugins,
            bevy::asset::AssetPlugin::default(),
            source::GlobalUiPlugin,
        ))
        .init_asset::<Image>()
        .init_asset::<Font>()
        .init_resource::<InputFocus>()
        .insert_non_send(owner)
        .add_systems(Startup, crate::bevy_shell::ui::setup);
        super::super::modal::install(&mut app);
        parts::install(&mut app);
        install(&mut app);
        Ok(Self {
            app,
            receiver,
            outbox,
        })
    }
    fn link(&self) -> Result<&crate::play::PlayLink> {
        let owner = self.app.world().non_send::<HostOwner>();
        Ok(&owner.play.as_ref().ok_or("play")?.link)
    }
    fn result(&self, command: &FeatureCommand, payload: Vec<u8>) {
        self.outbox.bevy_bestiary_result(
            command,
            &GatedCommandResult {
                command_id: 1,
                server_sequence: 1,
                status: oteryn_session::CommandStatus::Accepted,
                payload,
            },
        );
    }
    /// Runs frames in which the server answers the Bestiary, and returns what the client sent.
    fn settle(&mut self, book: &Book) -> Result<Vec<FeatureCommand>> {
        let mut sent = Vec::new();
        for _ in 0..16 {
            self.app.update();
            while let Ok(PlayCommand::Feature(command)) = self.receiver.try_recv() {
                if (command.capability, command.kind) == (67, 84) {
                    self.result(&command, book.answer(&command.payload)?);
                }
                sent.push(command);
            }
        }
        Ok(sent)
    }
    /// Clicks, then lets the server answer.
    fn go(&mut self, act: &Act, book: &Book) -> Result<Vec<FeatureCommand>> {
        click(&mut self.app, act)?;
        self.settle(book)
    }
    /// Closes and opens the window, which asks for the kills again.
    fn reopen(&mut self, book: &Book) -> Result<Vec<FeatureCommand>> {
        let entity = close(&mut self.app).ok_or("close")?;
        self.app.world_mut().trigger(Activate { entity });
        self.app.update();
        self.link()?.charm_progression_open();
        self.settle(book)
    }
}
/// The creature pages among these commands: the race, zero for the list, and the cursor.
fn pages(sent: &[FeatureCommand]) -> Vec<(u16, u16)> {
    sent.iter()
        .filter(|command| command.payload.first() == Some(&255))
        .filter_map(|command| wire::decode_request(&command.payload).ok())
        .map(|request| (request.race, request.after))
        .collect()
}

#[test]
fn bestiary_catalogue_selection_details_and_close_use_retained_owner() -> Result {
    let mut book = Book::new(12)?;
    let mut fixture = Fixture::new()?;
    let sent = fixture.settle(&book)?;
    assert!(labels(&mut fixture.app).contains("Bestiary"));
    // The kills, the first creatures, both pages of charms, the other creatures.
    assert_eq!(sent.len(), 5);
    assert!(progression::decode_charm_progression_request(&sent[0].payload).is_ok());
    assert_eq!(pages(&sent), [(0, 0), (0, 9)]);
    let charms: Vec<_> = sent
        .iter()
        .filter(|command| command.payload.first() == Some(&254))
        .filter_map(|command| wire::decode_charm_request(&command.payload).ok())
        .collect();
    assert_eq!(charms, [0, 1]);

    // The categories come first, then the creatures of one.
    let app = &mut fixture.app;
    for text in ["Amphibic", "Total: 3", "Known: 1", "1 / 1"] {
        assert!(line(app, text), "no {text} in {}", labels(app));
    }
    assert!(!labels(app).contains("Frog"));
    let sent = fixture.go(&Act::Category("Amphibic".into()), &book)?;
    assert!(sent.is_empty(), "the client holds the list");
    let app = &mut fixture.app;
    for text in ["Frog", "1 / 3", "Unknown", "?"] {
        assert!(line(app, text), "no {text} in {}", labels(app));
    }
    assert!(!labels(app).contains("Toad"));
    assert!(enabled(app, &Act::Creature(9)));
    assert!(control(app, &Act::Creature(7)).is_none(), "not killed yet");
    let looks: Vec<_> = {
        let world = app.world_mut();
        world
            .query::<&crate::bevy_shell::game_ui::portraits::Portrait>()
            .iter(world)
            .copied()
            .collect()
    };
    let portrait = crate::bevy_shell::game_ui::portraits::Portrait::new(false, 226);
    assert!(looks.contains(&portrait), "the frog in its colours");
    assert!(
        looks.contains(&portrait.shadow()),
        "the others as an outline"
    );

    // A search that finds one creature opens it.
    let world = fixture.app.world_mut();
    let mut editor = world.query_filtered::<&mut EditableText, With<CreatureSearch>>();
    *editor.single_mut(world)? = EditableText::new("FRO");
    assert!(!enabled(&mut fixture.app, &Act::Find));
    fixture.app.update();
    book.parts = 1;
    let sent = fixture.go(&Act::Find, &book)?;
    assert_eq!(pages(&sent), [(9, 0), (9, 1)]);
    let app = &mut fixture.app;
    for text in ["Frog", "Health:", "20", "12", "Track Kills"] {
        assert!(line(app, text), "no {text} in {}", labels(app));
    }
    let hint = hints(app);
    for text in [" 12 / 10 ", " 12 / 20 ", " 12 / 30 ", "Physical: ?"] {
        assert!(hint.contains(text), "no {text} in {hint}");
    }
    // The first stage tells the common loot alone.
    assert_eq!(hint.matches("Gold coin (1-2)").count(), 2, "{hint}");
    for hidden in ["Frog leg", "Frog charm"] {
        assert!(!hint.contains(hidden), "{hidden} shows too early: {hint}");
    }

    let checkbox = batch24_stage::track_box(app).ok_or("Track Kills")?;
    let world = app.world_mut();
    world.trigger(ValueChange {
        source: checkbox,
        value: true,
        is_final: true,
    });
    let track = command(&mut fixture.receiver)?;
    assert_eq!((track.capability, track.kind), (197, 383));
    use oteryn_client_runtime::cyclopedia_tracker as tracker;
    assert_eq!(
        tracker::decode_request(&track.payload),
        Some(tracker::TrackerRequest::Change {
            action: tracker::TrackerAction::Add,
            creature_key: "oteryn:creature.frog".into(),
        })
    );

    // Back leads to the search, then to the categories.
    fixture.go(&Act::Back, &book)?;
    assert!(enabled(&mut fixture.app, &Act::Creature(9)));
    assert!(!line(&mut fixture.app, "Unknown"));
    fixture.go(&Act::Back, &book)?;
    assert!(enabled(&mut fixture.app, &Act::Category("Amphibic".into())));

    // The second stage adds the uncommon loot.
    book.killed(20)?;
    fixture.reopen(&book)?;
    fixture.go(&Act::Category("Amphibic".into()), &book)?;
    fixture.go(&Act::Creature(9), &book)?;
    let hint = hints(&mut fixture.app);
    assert!(hint.contains("Frog leg (1)"), "{hint}");
    assert!(!hint.contains("Frog charm"), "{hint}");

    // A finished creature shows its loot, all of its parts, and cannot be tracked.
    book.killed(30)?;
    fixture.reopen(&book)?;
    fixture.go(&Act::Category("Amphibic".into()), &book)?;
    let sent = fixture.go(&Act::Creature(9), &book)?;
    assert_eq!(pages(&sent), [(9, 0), (9, 1)]);
    let app = &mut fixture.app;
    assert_eq!(hints(app).matches("Gold coin (1-2)").count(), 2);
    assert!(hints(app).contains("Frog charm (1)"));
    let track = batch24_stage::track_box(app).ok_or("Track Kills")?;
    assert!(app.world().get::<InteractionDisabled>(track).is_some());

    let focused = close(app).ok_or("close")?;
    app.world_mut()
        .resource_mut::<InputFocus>()
        .set(focused, bevy::input_focus::FocusCause::Navigated);
    app.world_mut().trigger(Activate { entity: focused });
    app.update();
    assert!(app.world().resource::<InputFocus>().get().is_none());
    assert!(close(app).is_none());
    Ok(())
}

#[test]
fn a_page_holds_fifteen_creatures_and_the_arrows_turn_it() -> Result {
    let mut book = Book::new(12)?;
    book.cards = (1..=16)
        .map(|race| creature(race, &format!("Creature{race}")))
        .collect();
    let mut fixture = Fixture::new()?;
    for _ in 0..3 {
        fixture.settle(&book)?;
    }
    fixture.go(&Act::Category("Amphibic".into()), &book)?;
    let app = &mut fixture.app;
    assert!(line(app, "1 / 2"));
    assert_eq!(labels(app).matches("Unknown").count(), 14);
    assert!(!enabled(app, &Act::Page { forward: false }));
    fixture.go(&Act::Page { forward: true }, &book)?;
    let app = &mut fixture.app;
    assert!(line(app, "2 / 2"));
    assert_eq!(labels(app).matches("Unknown").count(), 1);
    assert!(!enabled(app, &Act::Page { forward: true }));
    // Each stage starts on its first page.
    fixture.go(&Act::Back, &book)?;
    assert!(line(&mut fixture.app, "1 / 1"));
    Ok(())
}

pub(super) fn charm_reply(
    outcome: progression::CharmProgressionOutcome,
    fee_gold: u64,
    first: (u8, Option<u32>, u32),
    second_race: Option<u32>,
) -> Result<Vec<u8>> {
    use progression::charm::{CharmKind, CharmState, CharmView};
    let id = |value: u32| std::num::NonZeroU32::new(value).ok_or("nonzero");
    let (stage, race, cost) = first;
    Ok(
        progression::encode_charm_progression_reply(&progression::CharmProgressionReply {
            totals: None,
            outcome,
            fee_gold,
            bestiary: vec![progression::bestiary::BestiaryRaceProgress {
                race: id(9)?,
                kill_count: 30,
                kill_thresholds: [10, 20, 30],
            }],
            charms: CharmView {
                charms: vec![
                    CharmState {
                        charm: id(1)?,
                        kind: CharmKind::Major,
                        unlocked_stage: stage,
                        assigned_race: race.map(id).transpose()?,
                        next_stage_cost: cost,
                        effect_active: true,
                    },
                    CharmState {
                        charm: id(2)?,
                        kind: CharmKind::Minor,
                        unlocked_stage: 1,
                        assigned_race: second_race.map(id).transpose()?,
                        next_stage_cost: 50,
                        effect_active: false,
                    },
                ],
                charm_points_available: 500,
                minor_charm_echoes_available: 60,
                assignment_slot_limit: Some(id(2)?),
            },
        })
        .map_err(|e| format!("{e:?}"))?,
    )
}
/// The Charms page with this first charm, everything loaded.
fn charms(first: (u8, Option<u32>, u32), second: Option<u32>) -> Result<(Fixture, Book)> {
    let mut book = Book::new(30)?;
    book.progress = charm_reply(
        progression::CharmProgressionOutcome::Query,
        0,
        first,
        second,
    )?;
    let mut fixture = Fixture::new()?;
    fixture.app.insert_resource(CharmPage(true));
    fixture.settle(&book)?;
    Ok((fixture, book))
}
/// The one charm command after a question, which the server answers with `payload`.
fn acted(fixture: &mut Fixture, payload: Vec<u8>) -> Result<progression::CharmProgressionAction> {
    fixture.app.update();
    let sent = command(&mut fixture.receiver)?;
    let action = progression::decode_charm_progression_request(&sent.payload)
        .map_err(|e| format!("{e:?}"))?;
    fixture.result(&sent, payload);
    fixture.app.update();
    Ok(action)
}

#[test]
fn bestiary_charms_unlock_assign_remove_and_reset_through_the_progression_owner() -> Result {
    use progression::{
        CharmProgressionAction as Action, CharmProgressionOutcome as Outcome,
        CharmRemoveDisposition as Removed,
        charm::{CharmAssignDisposition, CharmUnlockDisposition},
    };
    let charm = std::num::NonZeroU32::MIN;
    let (mut fixture, book) = charms((0, None, 100), Some(7))?;
    let app = &mut fixture.app;
    // The first charm is chosen; the price stands under its button.
    for text in [
        "Dodge",
        "Avoid a qualifying creature attack.",
        "Unlock",
        "100",
        "500",
        "60",
    ] {
        assert!(line(app, text), "no {text} in {}", labels(app));
    }
    assert!(!labels(app).contains("Gut"));
    assert!(!enabled(app, &Act::Ask(Question::Assign)));

    let sent = fixture.go(&Act::Kind { minor: true }, &book)?;
    assert!(sent.is_empty(), "choosing a charm is local");
    let app = &mut fixture.app;
    for text in ["Gut", "More creature products.", "Upgrade", "Not active"] {
        assert!(line(app, text), "no {text} in {}", labels(app));
    }
    assert!(!labels(app).contains("Dodge"));
    fixture.go(&Act::Kind { minor: false }, &book)?;

    click(&mut fixture.app, &Act::Ask(Question::Unlock))?;
    fixture.app.update();
    let question = "Do you want to unlock the Charm Dodge? This will cost you 100 Charm Points?";
    assert!(line(&mut fixture.app, question));
    assert!(fixture.receiver.try_recv().is_err());
    reply(&mut fixture.app, "Yes")?;
    let unlocked = charm_reply(
        Outcome::Unlock(CharmUnlockDisposition::Unlocked),
        0,
        (1, None, 200),
        Some(7),
    )?;
    assert_eq!(
        acted(&mut fixture, unlocked)?,
        Action::Unlock {
            charm,
            expected_stage: 0
        }
    );
    for text in ["Charm unlocked.", "Upgrade", "200"] {
        let app = &mut fixture.app;
        assert!(line(app, text), "no {text} in {}", labels(app));
    }

    // The player picks the finished creature from the list beside the charm.
    let world = fixture.app.world_mut();
    let list = world
        .query_filtered::<Entity, With<TargetList>>()
        .single(world)?;
    world.trigger(ValueChange {
        source: list,
        value: 0_usize,
        is_final: true,
    });
    fixture.app.update();
    assert!(enabled(&mut fixture.app, &Act::Ask(Question::Assign)));
    // A search that drops the picked creature from the list drops the choice too.
    for (text, enabled_after) in [("dragon", false), ("", false)] {
        type_target(&mut fixture.app, text)?;
        assert_eq!(
            enabled(&mut fixture.app, &Act::Ask(Question::Assign)),
            enabled_after
        );
    }
    let world = fixture.app.world_mut();
    let list = world
        .query_filtered::<Entity, With<TargetList>>()
        .single(world)?;
    world.trigger(ValueChange {
        source: list,
        value: 0_usize,
        is_final: true,
    });
    fixture.app.update();
    click(&mut fixture.app, &Act::Ask(Question::Assign))?;
    fixture.app.update();
    let question = "Do you want to use the Charm Dodge for this creature?";
    assert!(line(&mut fixture.app, question));
    // A refresh for the screenshots runs beside the open question, answered or refused.
    for status in [
        oteryn_session::CommandStatus::Accepted,
        oteryn_session::CommandStatus::Rejected,
    ] {
        assert!(fixture.link()?.refresh_capture_bestiary());
        let capture = command(&mut fixture.receiver)?;
        assert_eq!(
            progression::decode_charm_progression_request(&capture.payload)
                .map_err(|e| format!("{e:?}"))?,
            Action::Query,
        );
        fixture.outbox.bevy_bestiary_result(
            &capture,
            &GatedCommandResult {
                command_id: 1,
                server_sequence: 1,
                status,
                payload: charm_reply(Outcome::Query, 0, (1, None, 200), Some(7))?,
            },
        );
        fixture.app.update();
        assert!(line(&mut fixture.app, question));
    }
    let refused = "The server refused the Bestiary capture refresh.";
    assert!(line(&mut fixture.app, refused));
    reply(&mut fixture.app, "Yes")?;
    let assigned = charm_reply(
        Outcome::Assign(CharmAssignDisposition::Assigned),
        0,
        (1, Some(9), 200),
        Some(7),
    )?;
    let race = std::num::NonZeroU32::new(9).ok_or("race")?;
    assert_eq!(
        acted(&mut fixture, assigned)?,
        Action::Assign { charm, race }
    );
    assert!(line(&mut fixture.app, "Frog"));

    // Without the character's level there is no price and nothing to confirm.
    assert!(!enabled(&mut fixture.app, &Act::Ask(Question::Clear)));
    assert!(!enabled(&mut fixture.app, &Act::Ask(Question::ResetAll)));
    click(&mut fixture.app, &Act::Ask(Question::Clear))?;
    fixture.app.update();
    assert!(!labels(&mut fixture.app).contains("Do you want to"));
    fixture.outbox.bevy_hud_skills_fixture()?;
    fixture.app.update();
    assert!(line(&mut fixture.app, "3,000"));
    assert!(line(&mut fixture.app, "100,000"));
    click(&mut fixture.app, &Act::Ask(Question::Clear))?;
    fixture.app.update();
    assert!(line(
        &mut fixture.app,
        "Do you want to remove the Charm Dodge from this creature? \
         This will cost you 3,000 gold pieces."
    ));
    reply(&mut fixture.app, "Yes")?;
    let removed = charm_reply(
        Outcome::Remove(Removed::Removed),
        3000,
        (1, None, 200),
        None,
    )?;
    assert_eq!(acted(&mut fixture, removed)?, Action::Remove { charm });
    assert!(labels(&mut fixture.app).contains("Charm assignment removed. Paid 3000 gold."));

    // No charm is assigned, but unlocked stages remain to be refunded.
    let question = "Do you want to reset all Charms? This will cost you 100,000 gold?";
    for word in ["No", "Yes"] {
        click(&mut fixture.app, &Act::Ask(Question::ResetAll))?;
        fixture.app.update();
        assert!(line(&mut fixture.app, question));
        assert!(fixture.receiver.try_recv().is_err());
        reply(&mut fixture.app, word)?;
        assert!(!line(&mut fixture.app, question));
        if word == "No" {
            fixture.app.update();
            assert!(fixture.receiver.try_recv().is_err(), "No sends nothing");
        }
    }
    let reset = charm_reply(
        Outcome::ResetAll(Removed::Removed),
        100_000,
        (1, None, 200),
        None,
    )?;
    assert_eq!(acted(&mut fixture, reset)?, Action::ResetAll);
    assert!(labels(&mut fixture.app).contains("All charm assignments reset. Paid 100000 gold."));
    Ok(())
}

/// A charm catalogue whose `next` cursor returns to an earlier page (0, 1, 2, 1) stops: the
/// progression reducer refuses a page whose `next` is not beyond its own cursor.
#[test]
fn bestiary_charm_paging_stops_on_a_cyclic_cursor() -> Result {
    let book = Book::new(0)?;
    let mut fixture = Fixture::new()?;
    let mut asked = Vec::new();
    for _ in 0..16 {
        fixture.app.update();
        while let Ok(sent) = command(&mut fixture.receiver) {
            let mut payload = book.answer(&sent.payload)?;
            if sent.payload.first() == Some(&254) {
                let after =
                    wire::decode_charm_request(&sent.payload).map_err(|e| format!("{e:?}"))?;
                asked.push(after);
                let mut page = charm_page(after);
                page.next = Some(if after == 1 { 2 } else { 1 });
                payload = wire::encode_page(&page).map_err(|e| format!("{e:?}"))?;
            }
            fixture.result(&sent, payload);
        }
    }
    assert_eq!(asked, [0, 1, 2], "a visited charm page was requested again");
    Ok(())
}

#[test]
fn cgap_0001_bestiary_charms() -> Result {
    bestiary_charms_unlock_assign_remove_and_reset_through_the_progression_owner()
        .map_err(|error| format!("{error:?}"))?;
    crate::registration_tests::assert_handler("0001-bestiary-charms", "retired", &[4, 5])
}

mod batch24_stage;
mod tracking;
