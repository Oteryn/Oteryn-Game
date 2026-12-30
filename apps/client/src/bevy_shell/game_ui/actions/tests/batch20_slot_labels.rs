//! The labels of a slot, each turned off alone in the Options window of the whole client.
use super::*;
use crate::{
    bevy_shell::click_harness::{Client, SIZES, TestResult, scenario},
    play::{BarAction, BarDock, ItemUseMode, PlayLink},
};
use oteryn_session::{
    CharacterInventory, ItemEntry,
    spell_catalog::{SpellCatalogEntry, encode_catalog},
};

const POTION: u32 = 266;
const PATH: [&str; 3] = [
    "options.advanced",
    "options.page.Interface",
    "options.page.ActionBars",
];
/// In the order of `Labels`.
const OPTIONS: [&str; 4] = [
    "action_bars.show_hotkey",
    "action_bars.amounts",
    "action_bars.show_spell_parameters",
    "action_bars.tooltips",
];

/// Whether the player sees the hotkey, the amount, the spell parameter and the tooltip.
type Labels = [bool; 4];

fn labels(app: &mut App) -> Labels {
    let world = app.world_mut();
    let hotkey = world
        .query::<(&SlotHotkey, &Text)>()
        .iter(world)
        .any(|(slot, text)| slot.0 == 0 && text.0 == "F5");
    let icon = world
        .query::<(Entity, &SlotIcon)>()
        .iter(world)
        .find_map(|(entity, icon)| (icon.0 == 0).then_some(entity));
    let amount = world
        .query::<(&ChildOf, &Text)>()
        .iter(world)
        .any(|(parent, text)| Some(parent.parent()) == icon && text.0 == "25");
    let parameter = world
        .query::<(&SlotCaption, &Text)>()
        .iter(world)
        .any(|(slot, text)| slot.0 == 1 && text.0.lines().any(|line| line == "Alice"));
    let tooltip = world
        .query_filtered::<&Text, With<ActionHint>>()
        .iter(world)
        .any(|text| text.0.contains("exiva"));
    [hotkey, amount, parameter, tooltip]
}

/// Slot 1 holds 25 potions on F5 and slot 2 a spell with a parameter.
fn client(size: [u32; 2]) -> TestResult<Client> {
    Client::new(size, |owner, outbox| {
        let spell = SpellCatalogEntry {
            cast_index: 20,
            name: "Find Person".into(),
            words: "exiva".into(),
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
        };
        let catalog = encode_catalog(&[spell]).map_err(|error| format!("{error:?}"))?;
        outbox.bevy_journal_catalogue(catalog)?;
        PlayLink::bevy_items_fixture(
            outbox,
            Some(CharacterInventory {
                main_backpack: None,
                entries: vec![ItemEntry {
                    appearance_id: 266,
                    handle: 7.try_into()?,
                    item_definition_ref: POTION.try_into()?,
                    count: 25.try_into()?,
                    sub_type: 0,
                }],
                equipment: Vec::new(),
            }),
            None,
            false,
            true,
        );
        // Without a delay the tooltip shows in the frame that finds the pointer on the slot.
        owner.settings.preferences.tooltip_delay_ms = 0;
        let link = &owner.play.as_ref().ok_or("play")?.link;
        assert!(link.bar_gesture(BarGesture::Configure {
            bar: 0,
            dock: BarDock::Bottom,
            enabled: true,
            locked: false,
        }));
        assert!(link.bind_action_key(0, "F5"));
        assert!(link.assign_bar_action(
            0,
            BarAction::Use {
                definition: POTION.try_into()?,
                sub_type: None,
                mode: ItemUseMode::Use,
            }
        ));
        assert!(link.assign_bar_action(
            1,
            BarAction::Text {
                text: "exiva \"Alice\"".into(),
                send_automatically: true,
            }
        ));
        owner.settings.sync_bar_actions(link);
        Ok(())
    })
}

/// Points at slot 2 and waits until the player sees exactly these labels.
fn shows(client: &mut Client, wanted: Labels) -> TestResult {
    client.reach("slot 2", |app| slot(app, 1).ok())?;
    for _ in 0..3 {
        client.app.update();
    }
    client
        .wait("the labels", |app| labels(app) == wanted)
        .map_err(|error| {
            let seen = labels(&mut client.app);
            format!("{error}: hotkey, amount, parameter and tooltip {seen:?}, not {wanted:?}")
                .into()
        })
}

#[test]
fn each_slot_label_is_turned_off_by_its_own_option_only() -> TestResult {
    scenario(|| {
        for size in SIZES {
            let mut client = client(size)?;
            shows(&mut client, [true; 4])?;
            let mut path = &PATH[..];
            for (index, option) in OPTIONS.into_iter().enumerate() {
                let mut off = [true; 4];
                off[index] = false;
                for wanted in [off, [true; 4]] {
                    client.open_options(path)?;
                    client.option_click(option)?;
                    client.close_options()?;
                    shows(&mut client, wanted)
                        .map_err(|error| format!("{size:?} {option}: {error}"))?;
                    // The window opens again on the page it was closed on.
                    path = &[];
                }
            }
        }
        Ok(())
    })
}
