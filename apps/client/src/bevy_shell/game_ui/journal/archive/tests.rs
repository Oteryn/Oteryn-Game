//! The Magical Archives tab used with the mouse and the keyboard in the whole client.
use super::{super::super::cyclopedia_frame::tests as frame, *};
use crate::{
    bevy_shell::{
        click_harness::{
            Client, SIZES, TestResult,
            options_page::named,
            player_keys::{PlayerKey, button_captioned},
            scenario,
        },
        game_ui::{cyclopedia_navigation::Subject, parts::Cell},
    },
    combat_input::{CombatCommand, PlayCommand},
};
use oteryn_client_runtime::spell_catalog::spellbook_details::{DetailedSpell, Query as SpellQuery};
use oteryn_session::{CommandStatus, GatedCommandResult};

const HINT: &str = "select a spell to view detailed information.";

/// Chooses an entry of a combo box by its text.
pub(in crate::bevy_shell::game_ui::journal) fn pick(
    client: &mut Client,
    combo: &str,
    option: &str,
) -> TestResult {
    client.option_press(combo, |app| named(app, combo))?;
    client.option_press(option, |app| {
        let menu = named(app, "Combo box menu")?;
        let world = app.world();
        let frame = *world.get::<Children>(menu)?.first()?;
        let entries = *world.get::<Children>(frame)?.first()?;
        world
            .get::<Children>(entries)?
            .iter()
            .find(|entry| texts(world, *entry).iter().any(|text| text == option))
    })
}

/// Every text below an entity in the order of the window.
fn texts(world: &World, entity: Entity) -> Vec<String> {
    let own = world.get::<Text>(entity).map(|text| text.0.clone());
    let below = world.get::<Children>(entity).into_iter().flatten();
    own.into_iter()
        .chain(below.flat_map(|child| texts(world, *child)))
        .collect()
}

/// The lines of the list on the screen, from the top.
fn cells(app: &mut App) -> Vec<(String, Entity)> {
    let world = app.world_mut();
    let mut cells: Vec<_> = world
        .query::<(Entity, &Cell, &InheritedVisibility)>()
        .iter(world)
        .filter_map(|(entity, cell, shown)| Some((cell.index().filter(|_| shown.get())?, entity)))
        .collect();
    cells.sort_unstable();
    cells
        .into_iter()
        .filter_map(|(_, entity)| Some((texts(app.world(), entity).into_iter().next()?, entity)))
        .collect()
}

/// The line of a spell.
pub(in crate::bevy_shell::game_ui::journal) fn spell(app: &mut App, name: &str) -> Option<Entity> {
    cells(app)
        .into_iter()
        .find_map(|(found, entity)| (found == name).then_some(entity))
}

/// Waits until the list has exactly these spells in this order.
pub(in crate::bevy_shell::game_ui::journal) fn lists(
    client: &mut Client,
    names: &[&str],
) -> TestResult {
    let mut last = Vec::new();
    client
        .wait("the spells in their order", |app| {
            last = cells(app).into_iter().map(|cell| cell.0).collect();
            last == names
        })
        .map_err(|error| format!("{error}: wanted {names:?}, the list has {last:?}").into())
}

/// Waits until the details have all of the first texts and none of the others.
pub(in crate::bevy_shell::game_ui::journal) fn details(
    client: &mut Client,
    has: &[&str],
    lacks: &[&str],
) -> TestResult {
    let mut shown = Vec::new();
    client
        .wait("the details of the spell", |app| {
            shown = named(app, "archive.details")
                .map(|area| texts(app.world(), area))
                .unwrap_or_default();
            has.iter().all(|part| shown.iter().any(|text| text == part))
                && !lacks
                    .iter()
                    .any(|part| shown.iter().any(|text| text == part))
        })
        .map_err(|error| format!("{error}: wanted {has:?}, shown {shown:?}").into())
}

fn detailed(cast_index: u32, name: &str, words: &str) -> DetailedSpell {
    DetailedSpell {
        spell: SpellCatalogEntry {
            cast_index,
            name: name.into(),
            words: words.into(),
            level: 8,
            mana: 20,
            mana_percent: false,
            soul: 0,
            learned: true,
            available: true,
            cooldown_groups: vec![2],
            rune_item: None,
            needs_direction: None,
            target_or_direction: None,
        },
        vocations: 0b11 << 1,
        premium: false,
        magic_level: 0,
    }
}

fn asked(client: &mut Client) -> TestResult<SpellQuery> {
    let outbox = client.outbox.clone();
    let command = client.command("a page of the spellbook", |command| {
        outbox
            .fixture_feature_command(command)
            .filter(|command| command.kind == 733)
    })?;
    Ok(SpellQuery::decode(&command.payload).ok_or("no query")?)
}

fn reply(client: &Client, status: CommandStatus, payload: Vec<u8>) {
    client
        .outbox
        .bevy_journal_spellbook_result(&GatedCommandResult {
            command_id: 1,
            server_sequence: 1,
            status,
            payload,
        });
}

fn answer(client: &Client, page: u16, total: usize, entries: Vec<DetailedSpell>) -> TestResult {
    let page = Page {
        page,
        total: total.try_into()?,
        entries,
    };
    reply(
        client,
        CommandStatus::Accepted,
        page.encode().ok_or("no page")?,
    );
    Ok(())
}

/// The server's order is the one of the numbers.
fn book() -> Vec<DetailedSpell> {
    vec![
        detailed(1, "Light Healing", "exura"),
        detailed(2, "Cure Poison", "exana pox"),
        detailed(3, "Haste", "utani hur"),
    ]
}

/// Opens the Cyclopedia and its Magical Archives; returns the first question to the server.
fn archives(client: &mut Client) -> TestResult<SpellQuery> {
    frame::open(client)?;
    // The button opens the page that was shown last.
    if !client.link()?.spellbook_window_open() {
        frame::go(client, Subject::Character, Subject::MagicalArchive)?;
    }
    asked(client)
}

fn join(size: [u32; 2]) -> TestResult<Client> {
    Client::new(size, |_, outbox| {
        outbox.bevy_journal_spellbook_select();
        Ok(())
    })
}

fn disabled(app: &mut App, caption: &str) -> bool {
    button_captioned(app, caption)
        .is_some_and(|button| app.world().get::<InteractionDisabled>(button).is_some())
}

#[test]
fn a_spell_is_found_by_vocation_and_typing_read_and_cast() -> TestResult {
    scenario(|| {
        for size in SIZES {
            let mut client = join(size)?;
            assert_eq!(archives(&mut client)?, SpellQuery::default());
            answer(&client, 0, 3, book())?;
            lists(&mut client, &["Cure Poison", "Haste", "Light Healing"])?;
            // Nothing is chosen for the player.
            details(&mut client, &[HINT], &[])?;
            client.wait("Cast without a spell", |app| disabled(app, "Cast"))?;

            pick(&mut client, "archive.vocation", "Druid")?;
            assert_eq!(asked(&mut client)?.vocation, 3);
            answer(&client, 0, 3, book())?;

            client.option_type("the search", |app| named(app, "archive.search"), "ha")?;
            let mut query = asked(&mut client)?;
            if query.search == "h" {
                answer(&client, 0, 2, vec![book().remove(0), book().remove(2)])?;
                query = asked(&mut client)?;
            }
            assert_eq!((query.search.as_str(), query.vocation), ("ha", 3));
            answer(&client, 0, 1, vec![book().remove(2)])?;
            lists(&mut client, &["Haste"])?;

            client.option_press("Haste", |app| spell(app, "Haste"))?;
            let haste = [
                "Haste",
                "'utani hur'",
                "Vocation:",
                "Druid",
                "Type:",
                "Instant",
                "20 / 0",
            ];
            details(&mut client, &haste, &[HINT])?;
            client.wait("Cast with a spell", |app| !disabled(app, "Cast"))?;
            client.option_press("Cast", |app| button_captioned(app, "Cast"))?;
            let cast = client.command("the cast", |command| match command {
                PlayCommand::Combat(CombatCommand::Cast(id)) => Some(id.get()),
                _ => None,
            })?;
            assert_eq!(cast, 3);

            // A refused search says so and leaves the list and the chosen spell.
            pick(&mut client, "archive.vocation", "Knight")?;
            assert_eq!(asked(&mut client)?.vocation, 7);
            reply(&client, CommandStatus::Rejected, Vec::new());
            client.option_reads("The spellbook query failed")?;
            lists(&mut client, &["Haste"])?;
            details(&mut client, &haste, &[HINT])?;
        }
        Ok(())
    })
}

#[test]
fn the_archives_open_anew_without_the_last_vocation_and_search() -> TestResult {
    scenario(|| {
        for size in SIZES {
            let mut client = join(size)?;
            archives(&mut client)?;
            answer(&client, 0, 3, book())?;
            lists(&mut client, &["Cure Poison", "Haste", "Light Healing"])?;
            pick(&mut client, "archive.vocation", "Druid")?;
            assert_eq!(asked(&mut client)?.vocation, 3);
            answer(&client, 0, 3, book())?;
            client.option_press("Haste", |app| spell(app, "Haste"))?;
            details(&mut client, &["Haste"], &[HINT])?;

            client.player_key(PlayerKey::ESCAPE)?;
            client.wait("no window", |app| named(app, "archive.details").is_none())?;
            assert_eq!(archives(&mut client)?, SpellQuery::default());
            answer(&client, 0, 3, book())?;
            details(&mut client, &[HINT], &["Haste"])?;
            client.wait("every vocation", |app| {
                named(app, "archive.vocation")
                    .and_then(|combo| app.world().get::<Combo>(combo))
                    .is_some_and(|combo| combo.selected == 0)
            })?;
        }
        Ok(())
    })
}

/// The window closes and opens before the answer to its last filter: that answer is not the list
/// of the new window.
#[test]
fn archives_opened_during_a_filtered_request_ask_for_every_spell() -> TestResult {
    scenario(|| {
        for size in SIZES {
            let mut client = join(size)?;
            archives(&mut client)?;
            answer(&client, 0, 3, book())?;
            lists(&mut client, &["Cure Poison", "Haste", "Light Healing"])?;
            pick(&mut client, "archive.vocation", "Druid")?;
            assert_eq!(asked(&mut client)?.vocation, 3);

            client.player_key(PlayerKey::ESCAPE)?;
            client.wait("no window", |app| named(app, "archive.details").is_none())?;
            frame::open(&mut client)?;
            frame::go(&mut client, Subject::Character, Subject::MagicalArchive)?;
            client.wait("the new window", |app| {
                named(app, "archive.details").is_some()
            })?;
            answer(&client, 0, 1, vec![book().remove(1)])?;
            assert_eq!(asked(&mut client)?, SpellQuery::default());
            answer(&client, 0, 3, book())?;
            lists(&mut client, &["Cure Poison", "Haste", "Light Healing"])?;
        }
        Ok(())
    })
}

#[test]
fn the_whole_book_joins_the_list_page_by_page() -> TestResult {
    scenario(|| {
        let mut client = join(SIZES[0])?;
        archives(&mut client)?;
        // The names fall while the numbers rise, so the second page belongs at the top.
        let spells: Vec<_> = (1..=40)
            .map(|id| detailed(id, &format!("Spell {:02}", 41 - id), "test"))
            .collect();
        answer(&client, 0, 40, spells[..PAGE_SIZE].to_vec())?;
        assert_eq!(asked(&mut client)?.page, 1);
        client.option_press("the first line", |app| spell(app, "Spell 09"))?;
        answer(&client, 1, 40, spells[PAGE_SIZE..].to_vec())?;
        client.wait("both pages", |app| {
            let state = app.world().resource::<State>();
            state.archive.shown.len() == 40
                && state.archive.shown.first() == Some(&40)
                && state.selected_spell == Some(32)
        })?;
        details(&mut client, &["Spell 09"], &[])
    })
}
