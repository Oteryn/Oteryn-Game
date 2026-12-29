//! The spell list opened, filtered and read with the mouse in the whole client.
use super::*;
use crate::bevy_shell::{
    click_harness::{Client, SIZES, TestResult, player_keys::button_captioned, scenario},
    ui::toolbar::grid::ControlButton,
};

const DRUID: u16 = 1 << 1;
const SORCERER: u16 = 1 << 3;
/// The place of the druid in the client's list of vocations, where 0 is any.
const DRUID_FILTER: u8 = 2;
const MASS_HEALING: u32 = 82;
/// In the order of a page, which has each spell after those with a lower id.
const SPELLS: [(u32, &str, &str, u32, u16); 6] = [
    (1, "Light Healing", "exura", 8, DRUID | SORCERER),
    (13, "Energy Wave", "exevo vis hur", 38, SORCERER),
    (
        MASS_HEALING,
        "Mass Healing",
        "exura gran mas res",
        36,
        DRUID,
    ),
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

fn control(app: &mut App, wanted: impl Fn(Kind) -> bool) -> Option<Entity> {
    let world = app.world_mut();
    world
        .query::<(Entity, &Action)>()
        .iter(world)
        .find_map(|(entity, action)| wanted(action.kind).then_some(entity))
}

fn field(app: &mut App, wanted: Field) -> Option<Entity> {
    let world = app.world_mut();
    world
        .query::<(Entity, &Field)>()
        .iter(world)
        .find_map(|(entity, field)| (*field == wanted).then_some(entity))
}

fn lists(client: &mut Client, spells: &[&str]) -> TestResult {
    let mut wanted: Vec<u32> = SPELLS
        .iter()
        .filter(|spell| spells.contains(&spell.1))
        .map(|spell| spell.0)
        .collect();
    wanted.sort_unstable();
    let mut listed = Vec::new();
    client
        .wait("the spells", |app| {
            let world = app.world_mut();
            listed = world
                .query::<&Action>()
                .iter(world)
                .filter_map(|action| match action.kind {
                    Kind::Spell(id) => Some(id),
                    _ => None,
                })
                .collect();
            listed.sort_unstable();
            listed == wanted
        })
        .map_err(|error| format!("{error}: {listed:?}, not {wanted:?}").into())
}

#[test]
fn the_spell_list_asks_for_the_clicked_vocation_and_levels_and_shows_the_chosen_spell() -> TestResult
{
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
            lists(&mut client, &all)?;

            // Each click goes on to the next vocation; nobody here is without one.
            let vocation = |app: &mut App| control(app, |kind| matches!(kind, Kind::Vocation));
            client.option_press("the vocation", vocation)?;
            assert_eq!(answers(&mut client, &[])?.vocation, 1);
            lists(&mut client, &[])?;
            client.option_press("the vocation", vocation)?;
            let druid = [
                "Light Healing",
                "Ice Strike",
                "Mass Healing",
                "Eternal Winter",
            ];
            assert_eq!(answers(&mut client, &druid)?.vocation, DRUID_FILTER);
            lists(&mut client, &druid)?;

            for (wanted, text) in [(Field::Minimum, "10"), (Field::Maximum, "40")] {
                client.option_type("the level", |app| field(app, wanted), text)?;
            }
            client.option_press("Search", |app| {
                control(app, |kind| matches!(kind, Kind::Search))
            })?;
            let filtered = ["Ice Strike", "Mass Healing"];
            assert_eq!(
                answers(&mut client, &filtered)?,
                SpellQuery {
                    vocation: DRUID_FILTER,
                    min_level: 10,
                    max_level: 40,
                    ..Default::default()
                }
            );
            lists(&mut client, &filtered)?;

            client.option_press("Mass Healing", |app| {
                control(app, |kind| matches!(kind, Kind::Spell(MASS_HEALING)))
            })?;
            let mut shown = String::new();
            client
                .wait("the chosen spell", |app| {
                    let world = app.world_mut();
                    shown = world
                        .query_filtered::<&Text, With<Detail>>()
                        .iter(world)
                        .map(|text| text.0.as_str())
                        .collect();
                    [
                        "Mass Healing / exura gran mas res",
                        "Level 36",
                        "Vocations: Druid",
                    ]
                    .iter()
                    .all(|part| shown.contains(part))
                })
                .map_err(|error| format!("{error}: {shown:?}"))?;
        }
        Ok(())
    })
}
