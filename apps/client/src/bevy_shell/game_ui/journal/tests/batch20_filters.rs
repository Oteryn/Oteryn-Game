//! The spell list opened, filtered and read with the mouse in the whole client.
use super::archive::tests::{details, lists, pick, spell};
use super::*;
use crate::bevy_shell::{
    click_harness::{Client, SIZES, TestResult, player_keys::button_captioned, scenario},
    ui::toolbar::grid::ControlButton,
};

// The content lists each vocation with its promotion.
const DRUID: u16 = 0b11 << 1;
const SORCERER: u16 = 0b11 << 3;
/// The Elder Druid in the server's list of vocations, where 0 is any.
const DRUID_FILTER: u8 = 3;
/// In the order of a page, which has each spell after those with a lower id.
const SPELLS: [(u32, &str, &str, u32, u16); 6] = [
    (1, "Light Healing", "exura", 8, DRUID | SORCERER),
    (13, "Energy Wave", "exevo vis hur", 38, SORCERER),
    (82, "Mass Healing", "exura gran mas res", 36, DRUID),
    (89, "Flame Strike", "exori flam", 14, SORCERER),
    (112, "Ice Strike", "exori frigo", 15, DRUID | SORCERER),
    (118, "Eternal Winter", "exevo gran mas frigo", 60, DRUID),
];

/// Hears the next request for a page and answers with these spells.
fn answers(client: &mut Client, spells: &[&str]) -> TestResult<SpellQuery> {
    let outbox = client.outbox.clone();
    let command = client.command("spell list", |command| {
        outbox
            .fixture_feature_command(command)
            .filter(|command| command.kind == 733)
    })?;
    assert_eq!(command.capability, 449);
    let query = SpellQuery::decode(&command.payload).ok_or("no query")?;
    let entries: Vec<_> = SPELLS
        .iter()
        .filter(|spell| spells.contains(&spell.1))
        .map(
            |&(cast_index, name, words, level, vocations)| DetailedSpell {
                spell: oteryn_session::spell_catalog::SpellCatalogEntry {
                    cast_index,
                    name: name.into(),
                    words: words.into(),
                    level,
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
                vocations,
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
    Ok(query)
}

#[test]
fn the_spell_list_asks_for_the_clicked_vocation_and_levels_and_shows_the_chosen_spell() -> TestResult
{
    scenario(|| {
        for size in SIZES {
            let mut client = Client::new(size, |owner, outbox| {
                outbox.bevy_hud_skills_fixture()?;
                outbox.bevy_journal_spellbook_select();
                // The battle list has a button with the same caption as the dock's.
                owner
                    .settings
                    .preferences
                    .visible_panels
                    .retain(|panel| panel != "battle");
                Ok(())
            })?;
            let all = SPELLS.map(|spell| spell.1);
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
            assert_eq!(answers(&mut client, &all)?, SpellQuery::default());
            let window = |app: &mut App| button_captioned(app, "=");
            client.scroll_sidebar_to("the window button", window)?;
            client.click("the window button", window)?;
            assert_eq!(answers(&mut client, &all)?, SpellQuery::default());
            let by_name = [
                "Energy Wave",
                "Eternal Winter",
                "Flame Strike",
                "Ice Strike",
                "Light Healing",
                "Mass Healing",
            ];
            lists(&mut client, &by_name)?;

            // The filter of a vocation is the one of its promotion, which knows every spell.
            pick(&mut client, "archive.vocation", "Sorcerer")?;
            let sorcerer = ["Energy Wave", "Flame Strike", "Ice Strike", "Light Healing"];
            assert_eq!(answers(&mut client, &sorcerer)?.vocation, 5);
            lists(&mut client, &sorcerer)?;
            pick(&mut client, "archive.vocation", "Druid")?;
            let druid = [
                "Eternal Winter",
                "Ice Strike",
                "Light Healing",
                "Mass Healing",
            ];
            assert_eq!(answers(&mut client, &druid)?.vocation, DRUID_FILTER);
            lists(&mut client, &druid)?;

            // The level of the fixture's character is 30.
            client.option_click("archive.castable")?;
            let filtered = ["Ice Strike", "Light Healing"];
            assert_eq!(
                answers(&mut client, &filtered)?,
                SpellQuery {
                    vocation: DRUID_FILTER,
                    max_level: 30,
                    ..Default::default()
                }
            );
            lists(&mut client, &filtered)?;

            client.option_press("Ice Strike", |app| spell(app, "Ice Strike"))?;
            details(
                &mut client,
                &["Ice Strike", "'exori frigo'", "15", "Druid, Sorcerer"],
                &["Light Healing"],
            )?;
        }
        Ok(())
    })
}
