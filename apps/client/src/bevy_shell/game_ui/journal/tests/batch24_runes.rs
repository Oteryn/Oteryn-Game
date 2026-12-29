//! The magical archives searched by text with the mouse and keyboard in the whole client.
use super::archive::tests::{details, lists, spell};
use super::*;
use crate::bevy_shell::{
    click_harness::{
        Client, SIZES, TestResult, options_page::named, player_keys::button_captioned, scenario,
    },
    ui::toolbar::grid::ControlButton,
};

/// Name, words, level, mana and soul of the conjuring spells in OTClient's
/// modules/gamelib/spells.lua. The index is the spell's place in the server's book.
const RUNES: [(u32, &str, &str, u32, u32, u32); 3] = [
    (7, "Light Magic Missile Rune", "adori min vis", 15, 120, 1),
    (8, "Heavy Magic Missile Rune", "adori vis", 25, 350, 2),
    (21, "Sudden Death Rune", "adori gran mort", 45, 985, 5),
];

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

/// Types the text and returns the bytes sent for it, once the typing rests.
fn search(client: &mut Client, text: &str) -> TestResult<Vec<u8>> {
    client.option_type("the search field", |app| named(app, "archive.search"), text)?;
    loop {
        let sent = request(client)?;
        // A slow machine may rest in the middle of the word.
        let part = SpellQuery::decode(&sent).ok_or("no query")?.search;
        if part == text {
            return Ok(sent);
        }
        assert!(
            text.starts_with(&part),
            "{part:?} is not a part of {text:?}"
        );
        answer(client, &part)?;
    }
}

/// Clicks the spell; its details must then have all of the first texts and none of the others.
fn chosen(client: &mut Client, name: &str, has: &[&str], lacks: &[&str]) -> TestResult {
    client.option_press(name, |app| spell(app, name))?;
    details(client, has, lacks)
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
            let missiles = ["Heavy Magic Missile Rune", "Light Magic Missile Rune"];
            lists(
                &mut client,
                &[missiles[0], missiles[1], "Sudden Death Rune"],
            )?;

            assert_eq!(search(&mut client, "missile")?, searched("missile"));
            answer(&client, "missile")?;
            lists(&mut client, &missiles)?;
            let heavy = ["Heavy Magic Missile Rune", "'adori vis'", "25", "350 / 2"];
            let light = [
                "Light Magic Missile Rune",
                "'adori min vis'",
                "15",
                "120 / 1",
            ];
            chosen(&mut client, missiles[0], &heavy, &light)?;
            chosen(&mut client, missiles[1], &light, &heavy)?;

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
            lists(&mut client, &missiles)?;
        }
        Ok(())
    })
}
