//! The second owned familiar is chosen and saved with the mouse over a real session.
use crate::bevy_shell::{
    click_harness::{SIZES, TestResult, player_keys::button_captioned, scenario},
    game_ui::live_client_tests::{Live, batch17_script::visible_texts},
    owner::HostOwner,
};
use bevy::prelude::{App, Entity};
use oteryn_protocol_oteryn::appearance::{
    Binding, CAPABILITY_APPEARANCE_V1, COMMAND_TYPE_APPEARANCE_CHANGE, Catalogue,
    Change as OutfitChange, Context, EntityRef, Look, OutfitOption, SNAPSHOT_TYPE_APPEARANCE,
    STATE_DOMAIN_APPEARANCE, Selected, Selection, Snapshot,
    familiar::{CAPABILITY_FAMILIAR_APPEARANCE_V1, CHANGE, Change, Choice, QUERY, View},
};
use oteryn_session::test_support::wire::{CommandStatus, DomainSnapshot};

const KEYS: [(&str, u32); 2] = [
    ("oteryn:creature.knight_familiar", 991),
    ("oteryn:creature.paladin_familiar", 992),
];
const SAVED: &str = "Knight Familiar (saved)";
const REFUSED: &str = "The server refused the familiar change";
const CHOSEN: &str = "Paladin Familiar (selected)";

/// `appearance_change/familiar.rs` of the items dispatch: the granted looks and the saved one.
fn view(root_revision: u64, selected: usize) -> TestResult<Vec<u8>> {
    let choice = |(key, look_type): (&str, u32)| Choice {
        key: key.into(),
        look_type,
    };
    let view = View {
        root_revision,
        choices: KEYS.map(choice).into(),
        selected: KEYS.get(selected).copied().map(choice),
    };
    view.encode().ok_or_else(|| "familiar view".into())
}

/// The looks of "Knight" and "Ally", whom the server of [`Live`] shows, and the own wardrobe.
pub(super) fn looks(selected: Option<Selected>) -> TestResult<Vec<u8>> {
    let context = Context {
        content_generation: [17; 32],
        cosmetics_digest: [2; 32],
    };
    let bindings = [(1_u8, 1), (2, 7)].map(|(marker, generation)| {
        let mut identity = [marker; 16];
        identity[6] = 0x70;
        identity[8] = 0x80;
        Binding {
            context,
            appearance_ref: u32::from(marker),
            entity: EntityRef {
                identity,
                generation,
            },
            root_revision: 4,
            condition_revision: 1,
            owner_time_us: 1,
            look: Look::Outfit {
                look_type: 131,
                colours: [0; 4],
                addons: 0,
            },
            selection_revision: None,
            forge_stacks: None,
        }
    });
    let snapshot = Snapshot {
        catalogue: Catalogue {
            context,
            root_revision: 4,
            selected,
            palette: vec![[255; 3]],
            outfits: vec![OutfitOption {
                key: "knight".into(),
                look_type: 131,
                permitted_addons: 1,
            }],
            mounts: Vec::new(),
        },
        bindings: bindings.into(),
        high_water: 2,
    };
    Ok(snapshot.encode().map_err(|error| format!("{error:?}"))?)
}

pub(super) fn press(live: &mut Live, caption: &str) -> TestResult {
    live.client
        .click_scrolled(caption, |app| button_captioned(app, caption))
}

/// Clicks OK and returns the number of the change, which names the second familiar.
fn save(live: &mut Live) -> TestResult<u64> {
    press(live, "OK")?;
    let (id, payload) = live.request(CHANGE)?;
    let change = Change {
        root_revision: 4,
        key: KEYS[1].0.into(),
    };
    assert_eq!(Change::decode(&payload), Some(change));
    // The server has not answered: the old familiar is still the saved one.
    live.shows("Saving familiar…")?;
    assert!(live.says(SAVED) && live.says(CHOSEN));
    Ok(id)
}

#[test]
fn the_second_familiar_is_saved_only_by_the_answer_of_the_server() -> TestResult {
    scenario(|| {
        let looks = looks(None)?;
        for size in SIZES {
            let mut live = Live::new(
                size,
                &[
                    6,
                    CAPABILITY_APPEARANCE_V1,
                    CAPABILITY_FAMILIAR_APPEARANCE_V1,
                ],
                &[DomainSnapshot {
                    domain_id: STATE_DOMAIN_APPEARANCE,
                    revision: 1,
                    snapshot_type: SNAPSHOT_TYPE_APPEARANCE,
                    payload: &looks,
                }],
            )?;
            live.client.press_chord("Ctrl+Alt+A")?;
            let (id, payload) = live.request(QUERY)?;
            assert!(payload.is_empty());
            live.reply(id, CommandStatus::Accepted, &view(4, 0)?)?;
            press(&mut live, "Familiar")?;
            live.shows(SAVED)?;

            press(&mut live, "Paladin Familiar")?;
            live.shows(CHOSEN)?;
            let id = save(&mut live)?;
            live.reply(id, CommandStatus::Rejected, &[])?;
            live.shows("The server refused the familiar change")?;
            assert!(!live.says(CHOSEN));

            press(&mut live, "Reload familiars")?;
            let (id, payload) = live.request(QUERY)?;
            assert!(payload.is_empty());
            live.reply(id, CommandStatus::Accepted, &view(4, 0)?)?;
            live.shows(SAVED)?;
            press(&mut live, "Paladin Familiar")?;
            live.shows(CHOSEN)?;
            let id = save(&mut live)?;
            live.reply(id, CommandStatus::Accepted, &view(5, 1)?)?;
            live.shows("Paladin Familiar (saved)")?;
            assert!(!live.says(SAVED));
        }
        Ok(())
    })
}

/// The refusal of the familiar also stops the outfit, so every tab has to tell it.
#[test]
fn a_refused_familiar_is_told_on_the_outfit_tab() -> TestResult {
    scenario(|| {
        let looks = looks(None)?;
        let mut live = Live::new(
            SIZES[0],
            &[
                6,
                CAPABILITY_APPEARANCE_V1,
                CAPABILITY_FAMILIAR_APPEARANCE_V1,
            ],
            &[DomainSnapshot {
                domain_id: STATE_DOMAIN_APPEARANCE,
                revision: 1,
                snapshot_type: SNAPSHOT_TYPE_APPEARANCE,
                payload: &looks,
            }],
        )?;
        live.client.press_chord("Ctrl+Alt+A")?;
        let (id, _) = live.request(QUERY)?;
        live.reply(id, CommandStatus::Accepted, &view(4, 0)?)?;
        press(&mut live, "Familiar")?;
        live.shows(SAVED)?;
        press(&mut live, "Paladin Familiar")?;
        live.shows(CHOSEN)?;
        press(&mut live, "Outfit")?;
        press(&mut live, "OK")?;
        let (id, _) = live.request(CHANGE)?;
        let told = |app: &mut App| {
            visible_texts(app)
                .iter()
                .any(|text| text.lines().any(|line| line == REFUSED))
        };
        assert!(!told(&mut live.client.app));
        live.reply(id, CommandStatus::Rejected, &[])?;
        live.client.wait("the refusal in the footer", told)
    })
}

/// OK sends the familiar first and the outfit after its answer. What the player presses in
/// between is no part of the confirmed look.
#[test]
fn ok_sends_the_outfit_that_was_confirmed_and_no_later_choice() -> TestResult {
    scenario(|| {
        let looks = looks(Some(Selected {
            selection: Selection {
                outfit_key: "knight".into(),
                colours: [0; 4],
                addons: 0,
                mount_key: None,
            },
            revision: 1,
            provenance: "content-1".into(),
        }))?;
        let mut live = Live::new(
            SIZES[0],
            &[
                6,
                CAPABILITY_APPEARANCE_V1,
                CAPABILITY_FAMILIAR_APPEARANCE_V1,
            ],
            &[DomainSnapshot {
                domain_id: STATE_DOMAIN_APPEARANCE,
                revision: 1,
                snapshot_type: SNAPSHOT_TYPE_APPEARANCE,
                payload: &looks,
            }],
        )?;
        live.client.press_chord("Ctrl+Alt+A")?;
        let (id, _) = live.request(QUERY)?;
        live.reply(id, CommandStatus::Accepted, &view(4, 0)?)?;
        // The catalogue names no active content revision; without one the client sends no outfit.
        live.client.link()?.appearance_edit(4, "content-1".into());
        press(&mut live, "Familiar")?;
        live.shows(SAVED)?;
        press(&mut live, "Paladin Familiar")?;
        live.shows(CHOSEN)?;
        let id = save(&mut live)?;
        press(&mut live, "Addon 1")?;
        live.reply(id, CommandStatus::Accepted, &view(5, 1)?)?;
        let (_, payload) = live.request(COMMAND_TYPE_APPEARANCE_CHANGE)?;
        let change = OutfitChange::decode(&payload).map_err(|error| format!("{error:?}"))?;
        assert_eq!(change.selection.addons, 0, "Addon 1 was pressed after OK");
        Ok(())
    })
}

/// OTClient keeps the familiar in a preset; choosing the preset chooses the familiar too.
#[test]
fn a_preset_brings_its_familiar_back() -> TestResult {
    use super::{Action, Kind, presets::Control};
    scenario(|| {
        let looks = looks(Some(Selected {
            selection: Selection {
                outfit_key: "knight".into(),
                colours: [0; 4],
                addons: 0,
                mount_key: None,
            },
            revision: 1,
            provenance: "content-1".into(),
        }))?;
        let mut live = Live::new(
            SIZES[0],
            &[
                6,
                CAPABILITY_APPEARANCE_V1,
                CAPABILITY_FAMILIAR_APPEARANCE_V1,
            ],
            &[DomainSnapshot {
                domain_id: STATE_DOMAIN_APPEARANCE,
                revision: 1,
                snapshot_type: SNAPSHOT_TYPE_APPEARANCE,
                payload: &looks,
            }],
        )?;
        live.client.press_chord("Ctrl+Alt+A")?;
        let (id, _) = live.request(QUERY)?;
        live.reply(id, CommandStatus::Accepted, &view(4, 0)?)?;
        press(&mut live, "Familiar")?;
        live.shows(SAVED)?;
        press(&mut live, "Paladin Familiar")?;
        live.shows(CHOSEN)?;
        press(&mut live, "Create preset")?;
        press(&mut live, SAVED)?;
        live.client.wait("the first familiar", |app| {
            !visible_texts(app).iter().any(|text| text == CHOSEN)
        })?;
        live.client.click_scrolled("the preset", |app| {
            let world = app.world_mut();
            world
                .query::<(bevy::prelude::Entity, &Action)>()
                .iter(world)
                .find_map(|(entity, action)| {
                    matches!(action.kind, Kind::Preset(Control::Apply(_))).then_some(entity)
                })
        })?;
        live.shows(CHOSEN)?;
        save(&mut live)?;
        Ok(())
    })
}

/// The outfit window before the server has named the owned familiars, with a preset of the
/// second one. The number is the open question's.
fn preset_before_the_familiars() -> TestResult<(Live, u64)> {
    let looks = looks(Some(Selected {
        selection: Selection {
            outfit_key: "knight".into(),
            colours: [0; 4],
            addons: 0,
            mount_key: None,
        },
        revision: 1,
        provenance: "content-1".into(),
    }))?;
    let mut live = Live::new(
        SIZES[0],
        &[
            6,
            CAPABILITY_APPEARANCE_V1,
            CAPABILITY_FAMILIAR_APPEARANCE_V1,
        ],
        &[DomainSnapshot {
            domain_id: STATE_DOMAIN_APPEARANCE,
            revision: 1,
            snapshot_type: SNAPSHOT_TYPE_APPEARANCE,
            payload: &looks,
        }],
    )?;
    live.client.press_chord("Ctrl+Alt+A")?;
    let (id, _) = live.request(QUERY)?;
    live.client.link()?.appearance_edit(4, "content-1".into());
    press(&mut live, "Create preset")?;
    live.client
        .wait("the preset", |app| preset(app).is_some())?;
    let mut owner = live.client.app.world_mut().non_send_mut::<HostOwner>();
    let familiars = &mut owner.settings.preferences.outfit_familiars;
    familiars.insert(PRESET.into(), KEYS[1].0.into());
    live.client.click_scrolled("the preset", preset)?;
    Ok((live, id))
}

/// The name of the first preset.
const PRESET: &str = "New Preset";

fn preset(app: &mut App) -> Option<Entity> {
    use super::{Action, Kind, presets::Control};
    let world = app.world_mut();
    world
        .query::<(Entity, &Action)>()
        .iter(world)
        .find_map(|(entity, action)| {
            matches!(action.kind, Kind::Preset(Control::Apply(_))).then_some(entity)
        })
}

/// OK right after a preset: its familiar goes out as soon as the owned ones are known, and the
/// outfit after it.
#[test]
fn ok_waits_for_the_familiar_of_a_preset() -> TestResult {
    scenario(|| {
        for refused in [false, true] {
            let (mut live, mut id) = preset_before_the_familiars()?;
            if refused {
                live.reply(id, CommandStatus::Rejected, &[])?;
                live.client.wait("the refusal", |app| {
                    visible_texts(app)
                        .iter()
                        .any(|text| text.contains("Owned familiars are unavailable"))
                })?;
            }
            press(&mut live, "OK")?;
            if refused {
                (id, _) = live.request(QUERY)?;
            }
            // Any other command before this one fails the test.
            live.reply(id, CommandStatus::Accepted, &view(4, 0)?)?;
            let (id, payload) = live.request(CHANGE)?;
            let change = Change {
                root_revision: 4,
                key: KEYS[1].0.into(),
            };
            assert_eq!(Change::decode(&payload), Some(change));
            live.reply(id, CommandStatus::Accepted, &view(5, 1)?)?;
            live.request(COMMAND_TYPE_APPEARANCE_CHANGE)?;
        }
        Ok(())
    })
}

/// A preset saved again before the owned familiars are known keeps its familiar.
#[test]
fn an_updated_preset_keeps_its_familiar_while_the_owned_ones_are_unknown() -> TestResult {
    scenario(|| {
        for refused in [false, true] {
            let (mut live, id) = preset_before_the_familiars()?;
            if refused {
                live.reply(id, CommandStatus::Rejected, &[])?;
                live.client.wait("the refusal", |app| {
                    visible_texts(app)
                        .iter()
                        .any(|text| text.contains("Owned familiars are unavailable"))
                })?;
            }
            press(&mut live, "Update preset")?;
            for _ in 0..5 {
                live.client.app.update();
            }
            let owner = live.client.app.world().non_send::<HostOwner>();
            let familiars = &owner.settings.preferences.outfit_familiars;
            assert_eq!(familiars.get(PRESET).map(String::as_str), Some(KEYS[1].0));
        }
        Ok(())
    })
}
