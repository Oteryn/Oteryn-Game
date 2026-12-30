//! What the player does in the Weapon Proficiency window with the mouse and the keyboard, as in
//! OTClient's `game_proficiency`.
use super::super::{Kind, State, filters, parts};
use crate::bevy_shell::{
    click_harness::{SIZES, TestResult, scenario},
    game_ui::live_client_tests::batch17_script::{Answer, Played, visible_texts},
};
use bevy::{
    input::{ButtonState, keyboard::Key},
    prelude::*,
    text::EditableText,
    ui::{Checked, InteractionDisabled},
};
use oteryn_client_runtime::weapon_proficiency::{
    COMMAND_TYPE_PROFICIENCY_CATALOGUE, COMMAND_TYPE_PROFICIENCY_SELECT_PERK,
    ProficiencyCatalogueEntry, ProficiencyCatalogueLevel, ProficiencyCataloguePage,
    SelectPerkReply, SelectPerkRequest, SelectPerkResult,
};

/// Clicks the control once it is enabled.
pub(super) fn tap(played: &mut Played, kind: Kind) -> TestResult {
    played
        .client
        .option_press(&format!("{kind:?}"), |app| find(app, kind))
}
fn find(app: &mut App, kind: Kind) -> Option<Entity> {
    super::press::control(app, |shown| shown == kind)
}

/// The weapons of the list, in its order.
pub(super) fn listed(app: &App) -> Vec<String> {
    let state = app.world().resource::<State>();
    let page = state
        .snapshot
        .as_ref()
        .and_then(|panel| panel.catalogue.as_ref());
    let entry = |row: &usize| page?.entries.get(*row);
    state
        .order
        .iter()
        .filter_map(entry)
        .map(|entry| entry.name.clone())
        .collect()
}
/// How many cells of the list show a weapon.
pub(super) fn cells(app: &mut App) -> usize {
    let list = list(app);
    let world = app.world_mut();
    world
        .query::<&parts::Cell>()
        .iter(world)
        .filter(|cell| Some(cell.list()) == list && cell.index().is_some())
        .count()
}
fn list(app: &App) -> Option<Entity> {
    let window = app.world().resource::<State>().window.as_ref()?;
    Some(window.list())
}
/// Clicks the picture of the weapon in the grid and waits until the window shows it.
pub(super) fn weapon(played: &mut Played, name: &str) -> TestResult {
    played.client.click(name, |app| {
        let row = listed(app).iter().position(|weapon| weapon == name)?;
        let list = list(app)?;
        let world = app.world_mut();
        world
            .query::<(Entity, &parts::Cell)>()
            .iter(world)
            .find(|(_, cell)| cell.list() == list && cell.index() == Some(row))
            .map(|(entity, _)| entity)
    })?;
    shows(played, name)
}
fn shows(played: &mut Played, name: &str) -> TestResult {
    played.wait(&format!("the window shows {name}"), |app| {
        let state = app.world().resource::<State>();
        let panel = state.snapshot.as_ref();
        state.wanted.is_none()
            && panel
                .and_then(|panel| panel.weapon_entry())
                .is_some_and(|entry| entry.name == name)
    })
}
/// Opens the combo box and clicks its option.
pub(super) fn category(played: &mut Played, option: &str) -> TestResult {
    played.client.click("the categories", |app| {
        let world = app.world_mut();
        world
            .query::<(Entity, &parts::Combo)>()
            .iter(world)
            .find(|(_, combo)| combo.options.len() == filters::CATEGORIES.len())
            .map(|(entity, _)| entity)
    })?;
    played.press(option)
}

/// Two weapons of level one with a free choice there. The sword has more experience.
struct Tracks {
    selections: [[Option<u8>; 2]; 2],
    /// How many of the next changes the server refuses.
    refusals: u8,
}
const NAMES: [&str; 2] = ["Sun Blade", "Frost Axe"];
const EXPERIENCE: [u32; 2] = [700, 550];
const PERKS: [&[&str]; 2] = [
    &["life leech (value: 1/100)", "defence (value: 3)"],
    &["attack damage (value: 2)"],
];
impl Tracks {
    fn answer(&mut self, kind: u32, payload: &[u8]) -> Result<Answer, String> {
        let reply = match kind {
            COMMAND_TYPE_PROFICIENCY_CATALOGUE => ProficiencyCataloguePage {
                offset: 0,
                total: 2,
                entries: (0..2)
                    .map(|weapon| ProficiencyCatalogueEntry {
                        definition: weapon as u32 + 1,
                        weapon: format!("oteryn:item.tibia.i{}", 3264 + weapon),
                        name: NAMES[weapon].into(),
                        experience: EXPERIENCE[weapon],
                        thresholds: [100, 1500, 4000, 9000, 18000, 32000, 50000, 80000, 90000],
                        levels: PERKS
                            .iter()
                            .zip(self.selections[weapon])
                            .map(|(perks, selected)| ProficiencyCatalogueLevel {
                                selected,
                                perks: perks.iter().map(|perk| (*perk).to_owned()).collect(),
                            })
                            .collect(),
                    })
                    .collect(),
            }
            .encode(),
            COMMAND_TYPE_PROFICIENCY_SELECT_PERK => {
                let request = SelectPerkRequest::decode(payload).ok_or("no selection")?;
                let weapon = request.definition.get() as usize - 1;
                let track = self.selections.get_mut(weapon).ok_or("no weapon")?;
                let result = if self.refusals > 0 {
                    self.refusals -= 1;
                    SelectPerkResult::NotInProtectionZone
                } else {
                    let level = track.get_mut(usize::from(request.level));
                    *level.ok_or("no level")? = request.perk;
                    SelectPerkResult::Accepted
                };
                SelectPerkReply {
                    result,
                    selections: track.to_vec(),
                }
                .encode()
            }
            _ => return Ok(Answer::reject(Vec::new())),
        };
        reply.map(Answer::accept).ok_or_else(|| "too long".into())
    }
}
pub(super) fn opened(size: [u32; 2], selected: Option<u8>, refusals: u8) -> TestResult<Played> {
    let mut tracks = Tracks {
        selections: [[selected, None], [None, None]],
        refusals,
    };
    let mut played = Played::new(size, &[4, 6, 195], &[], move |kind, payload| {
        tracks.answer(kind, payload)
    })?;
    played.open("proficiency")?;
    shows(&mut played, "Sun Blade")?;
    Ok(played)
}
fn enabled(app: &mut App, kind: Kind) -> bool {
    find(app, kind).is_some_and(|entity| app.world().get::<InteractionDisabled>(entity).is_none())
}
fn chosen(played: &mut Played, kind: Kind, wanted: bool) -> TestResult {
    played.wait(&format!("{kind:?} chosen: {wanted}"), |app| {
        find(app, kind).is_some_and(|entity| app.world().get::<Checked>(entity).is_some() == wanted)
    })
}
fn closed(played: &mut Played) -> TestResult {
    played.wait("the closed window", |app| {
        app.world().resource::<State>().window.is_none()
    })?;
    assert!(!played.client.link()?.weapon_proficiency_is_open());
    Ok(())
}
fn sent(played: &mut Played) -> TestResult<(u32, u8, Option<u8>)> {
    let payload = played.sent(COMMAND_TYPE_PROFICIENCY_SELECT_PERK)?;
    let request = SelectPerkRequest::decode(&payload).ok_or("the selection")?;
    Ok((request.definition.get(), request.level, request.perk))
}
fn silent(played: &Played) {
    let sent = played.unread(COMMAND_TYPE_PROFICIENCY_SELECT_PERK);
    assert!(sent.is_empty(), "not asked for: {sent:?}");
}
fn escape(played: &mut Played) -> TestResult {
    let client = &mut played.client;
    client.key(KeyCode::Escape, Key::Escape, ButtonState::Pressed)?;
    client.key(KeyCode::Escape, Key::Escape, ButtonState::Released)
}

#[test]
fn a_click_in_the_grid_and_the_search_field_choose_the_weapon() -> TestResult {
    scenario(|| {
        for size in SIZES {
            let mut played = opened(size, Some(0), 0)?;
            // The weapon with the most experience is open, with its perks in plain words.
            played.reads("700 / 1,500")?;
            played.reads("800 XP for next level")?;
            played.reads("+1% life leech")?;
            let texts = visible_texts(&mut played.client.app);
            for raw in ["oteryn:", "(value", "revision"] {
                assert!(!texts.iter().any(|text| text.contains(raw)), "{raw}");
            }
            weapon(&mut played, "Frost Axe")?;
            played.reads("550 / 1,500")?;

            let field = |app: &mut App| {
                let window = app.world().resource::<State>().window.as_ref()?.root;
                let world = app.world_mut();
                let fields: Vec<Entity> = world
                    .query_filtered::<Entity, With<EditableText>>()
                    .iter(world)
                    .collect();
                fields.into_iter().find(|field| {
                    let mut above = Some(*field);
                    while let Some(entity) = above {
                        if entity == window {
                            return true;
                        }
                        above = world.get::<ChildOf>(entity).map(ChildOf::parent);
                    }
                    false
                })
            };
            played.client.option_type("the search", field, "sun")?;
            played.wait("only the found weapon", |app| {
                listed(app) == ["Sun Blade"] && cells(app) == 1
            })?;
            // The search alone keeps the shown weapon.
            shows(&mut played, "Frost Axe")?;
            weapon(&mut played, "Sun Blade")?;
            played.press_named("Clear the search")?;
            played.wait("the whole list", |app| {
                listed(app) == NAMES && cells(app) == 2
            })?;
        }
        Ok(())
    })
}

#[test]
fn a_perk_is_sent_by_apply_and_ok_and_a_refused_one_is_taken_back() -> TestResult {
    scenario(|| {
        for size in SIZES {
            let mut played = opened(size, None, 1)?;
            for kind in [Kind::Apply, Kind::Reset] {
                assert!(!enabled(&mut played.client.app, kind), "{kind:?}");
            }
            // The second level is locked.
            tap(&mut played, Kind::Perk(1, 0))?;
            chosen(&mut played, Kind::Perk(1, 0), false)?;

            // A second click takes the choice back.
            tap(&mut played, Kind::Perk(0, 1))?;
            chosen(&mut played, Kind::Perk(0, 1), true)?;
            tap(&mut played, Kind::Perk(0, 1))?;
            chosen(&mut played, Kind::Perk(0, 1), false)?;
            assert!(!enabled(&mut played.client.app, Kind::Apply));

            tap(&mut played, Kind::Perk(0, 1))?;
            tap(&mut played, Kind::Apply)?;
            assert_eq!(sent(&mut played)?, (1, 0, Some(1)));
            played.reads("You can change perks only in a protection zone.")?;
            chosen(&mut played, Kind::Perk(0, 1), false)?;

            // Ok saves and closes.
            tap(&mut played, Kind::Perk(0, 0))?;
            tap(&mut played, Kind::Ok)?;
            assert_eq!(sent(&mut played)?, (1, 0, Some(0)));
            closed(&mut played)?;
            silent(&played);
        }
        Ok(())
    })
}

#[test]
fn reset_clears_the_saved_perk_with_one_click() -> TestResult {
    scenario(|| {
        for size in SIZES {
            let mut played = opened(size, Some(0), 0)?;
            chosen(&mut played, Kind::Perk(0, 0), true)?;
            tap(&mut played, Kind::Reset)?;
            assert_eq!(sent(&mut played)?, (1, 0, None));
            chosen(&mut played, Kind::Perk(0, 0), false)?;
            played.wait("nothing left to reset", |app| !enabled(app, Kind::Reset))?;
            silent(&played);
        }
        Ok(())
    })
}

#[test]
fn another_weapon_drops_the_choice_and_the_close_asks_to_save_it() -> TestResult {
    scenario(|| {
        for size in SIZES {
            let mut played = opened(size, None, 0)?;
            tap(&mut played, Kind::Perk(0, 1))?;
            weapon(&mut played, "Frost Axe")?;
            weapon(&mut played, "Sun Blade")?;
            chosen(&mut played, Kind::Perk(0, 1), false)?;

            // No drops the choice and closes, by Escape as by the button.
            tap(&mut played, Kind::Perk(0, 1))?;
            escape(&mut played)?;
            played.reads("Would you like to save your perks?")?;
            played.press("No")?;
            closed(&mut played)?;
            silent(&played);

            played.open("proficiency")?;
            shows(&mut played, "Sun Blade")?;
            tap(&mut played, Kind::Perk(0, 0))?;
            tap(&mut played, Kind::Close)?;
            played.press("Yes")?;
            assert_eq!(sent(&mut played)?, (1, 0, Some(0)));
            closed(&mut played)?;

            // Without a choice nothing is asked.
            played.open("proficiency")?;
            shows(&mut played, "Sun Blade")?;
            chosen(&mut played, Kind::Perk(0, 0), true)?;
            tap(&mut played, Kind::Close)?;
            closed(&mut played)?;
        }
        Ok(())
    })
}

#[test]
fn a_polish_player_reads_and_uses_the_window_in_polish() -> TestResult {
    use oteryn_client_ui::localization::{Language, with_language};
    scenario(|| {
        with_language(Language::Pl, || {
            for size in SIZES {
                let mut played = opened(size, Some(0), 0)?;
                for caption in ["Biegłość w broni", "Broń: Wszystkie", "Prof.", "Zastosuj"] {
                    played.reads(caption)?;
                }
                category(&mut played, "Broń: Topory")?;
                let english = ["Weapon Proficiency", "Weapons: Axes", "Voc.", "Apply"];
                played.texts("the chosen axes in Polish", |texts| {
                    let has = |wanted: &str| texts.iter().any(|text| text == wanted);
                    has("Broń: Topory") && !has("Broń: Wszystkie") && !english.into_iter().any(has)
                })?;
            }
            Ok(())
        })
    })
}
