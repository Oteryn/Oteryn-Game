//! The magical archives searched by text with the mouse and keyboard in the whole client.
use super::*;
use crate::bevy_shell::{
    click_harness::{Client, SIZES, TestResult, player_keys::button_captioned, scenario},
    ui::toolbar::grid::ControlButton,
};

/// Name, words, level, mana and soul of the conjuring spells in OTClient's
/// modules/gamelib/spells.lua. The index is the spell's place in the server's book.
const RUNES: [(u32, &str, &str, u32, u32, u32); 3] = [
    (7, "Light Magic Missile Rune", "adori min vis", 15, 120, 1),
    (8, "Heavy Magic Missile Rune", "adori vis", 25, 350, 2),
    (21, "Sudden Death Rune", "adori gran mort", 45, 985, 5),
];

fn control(app: &mut App, wanted: impl Fn(Kind) -> bool) -> Option<Entity> {
    let world = app.world_mut();
    world
        .query::<(Entity, &Action)>()
        .iter(world)
        .find_map(|(entity, action)| wanted(action.kind).then_some(entity))
}

fn search_field(app: &mut App) -> Option<Entity> {
    let world = app.world_mut();
    world
        .query::<(Entity, &Field)>()
        .iter(world)
        .find_map(|(entity, field)| (*field == Field::Search).then_some(entity))
}

/// The next request for a page of spells, with its exact bytes.
fn request(client: &mut Client) -> TestResult<Vec<u8>> {
    let outbox = client.outbox.clone();
    let command = client.command("spell list", |command| {
        outbox
            .fixture_feature_command(command)
            .filter(|command| command.kind == 733)
    })?;
    assert_eq!(command.capability, 449);
    Ok(command.payload)
}

/// Version 1, the first page, any vocation, premium, group and level, then the text.
fn searched(text: &str) -> Vec<u8> {
    [&[1][..], &[0; 13][..], text.as_bytes()].concat()
}

/// `spellbook_details_page` in crates/gameplay/dispatch/src/gameplay_transport/spellbook_details.rs
/// answers with the page of the spells that match the query.
fn answer(client: &Client, search: &str) -> TestResult {
    let entries: Vec<_> = RUNES
        .iter()
        .filter(|rune| rune.1.to_lowercase().contains(search))
        .map(
            |&(cast_index, name, words, level, mana, soul)| DetailedSpell {
                spell: oteryn_session::spell_catalog::SpellCatalogEntry {
                    cast_index,
                    name: name.into(),
                    words: words.into(),
                    level,
                    mana,
                    mana_percent: false,
                    soul,
                    learned: true,
                    available: true,
                    cooldown_groups: vec![3],
                    rune_item: None,
                    needs_direction: None,
                    target_or_direction: None,
                },
                vocations: 1 << 3,
                premium: false,
                magic_level: 0,
            },
        )
        .collect();
    let page = Page {
        page: 0,
        total: entries.len().try_into()?,
        entries,
    };
    client
        .outbox
        .bevy_journal_spellbook_result(&result(page.encode().ok_or("no page")?));
    Ok(())
}

fn listed(app: &mut App) -> Vec<u32> {
    let world = app.world_mut();
    let mut ids: Vec<_> = world
        .query::<&Action>()
        .iter(world)
        .filter_map(|action| match action.kind {
            Kind::Spell(id) => Some(id),
            _ => None,
        })
        .collect();
    ids.sort_unstable();
    ids
}

fn lists(client: &mut Client, wanted: &[u32]) -> TestResult {
    let mut ids = Vec::new();
    client
        .wait("the listed spells", |app| {
            ids = listed(app);
            ids == wanted
        })
        .map_err(|error| format!("{error}: {ids:?}, not {wanted:?}").into())
}

/// Types the text, clicks Search and returns the bytes sent for it.
fn search(client: &mut Client, text: &str) -> TestResult<Vec<u8>> {
    client.option_type("the search field", search_field, text)?;
    client.option_press("Search", |app| {
        control(app, |kind| matches!(kind, Kind::Search))
    })?;
    request(client)
}

/// Clicks the spell; its text must then have all of the first parts and none of the others.
fn chosen(client: &mut Client, id: u32, has: &[&str], lacks: &[&str]) -> TestResult {
    client.option_press("the rune", |app| {
        control(
            app,
            |kind| matches!(kind, Kind::Spell(found) if found == id),
        )
    })?;
    let mut shown = String::new();
    client
        .wait("the chosen rune", |app| {
            let world = app.world_mut();
            shown = world
                .query_filtered::<&Text, With<Detail>>()
                .iter(world)
                .map(|text| text.0.as_str())
                .collect();
            has.iter().all(|part| shown.contains(part))
                && !lacks.iter().any(|part| shown.contains(part))
        })
        .map_err(|error| format!("{error}: {shown:?}").into())
}

#[test]
fn a_searched_rune_shows_its_own_words_and_mana() -> TestResult {
    scenario(|| {
        for size in SIZES {
            let mut client = Client::new(size, |owner, outbox| {
                outbox.bevy_journal_spellbook_select();
                // The battle list has a button with the same caption as the dock's.
                owner
                    .settings
                    .preferences
                    .visible_panels
                    .retain(|panel| panel != "battle");
                Ok(())
            })?;
            client.click("the spell list button", |app| {
                let world = app.world_mut();
                world
                    .query::<(Entity, &ControlButton)>()
                    .iter(world)
                    .find_map(|(entity, button)| {
                        matches!(button, ControlButton::Grid(control) if control.id() == "shell.spells")
                            .then_some(entity)
                    })
            })?;
            request(&mut client)?;
            answer(&client, "")?;
            let window = |app: &mut App| button_captioned(app, "=");
            client.scroll_sidebar_to("the window button", window)?;
            client.click("the window button", window)?;
            request(&mut client)?;
            answer(&client, "")?;
            lists(&mut client, &[7, 8, 21])?;

            assert_eq!(search(&mut client, "missile")?, searched("missile"));
            answer(&client, "missile")?;
            lists(&mut client, &[7, 8])?;
            let heavy = [
                "Heavy Magic Missile Rune / adori vis",
                "Level 25",
                "Mana 350",
            ];
            let light = [
                "Light Magic Missile Rune / adori min vis",
                "Level 15",
                "Mana 120",
            ];
            chosen(&mut client, 8, &heavy, &light)?;
            chosen(&mut client, 7, &light, &heavy)?;

            // The server refuses a query it cannot answer; the confirmed runes stay.
            assert_eq!(search(&mut client, "death")?, searched("death"));
            client
                .outbox
                .bevy_journal_spellbook_result(&GatedCommandResult {
                    command_id: 1,
                    server_sequence: 1,
                    status: CommandStatus::Rejected,
                    payload: Vec::new(),
                });
            let mut status = String::new();
            client
                .wait("the refusal", |app| {
                    let world = app.world_mut();
                    status = world
                        .query_filtered::<&Text, With<Status>>()
                        .iter(world)
                        .map(|text| text.0.as_str())
                        .collect();
                    status.contains("The spellbook query failed")
                })
                .map_err(|error| format!("{error}: {status:?}"))?;
            lists(&mut client, &[7, 8])?;
        }
        Ok(())
    })
}
