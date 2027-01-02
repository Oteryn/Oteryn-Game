//! The texts over the bottom bar say where the gold and the materials of a payment come from.
use super::{
    batch7_fusion::{CAPABILITIES, OTHER, browse, resources, sword, window},
    *,
};
use crate::bevy_shell::{
    click_harness::{SIZES, TestResult, scenario},
    game_ui::live_client_tests::Live,
};
use oteryn_client_ui::localization::{Language, with_language};

fn hovers(app: &mut App, text: &str) -> bool {
    let world = app.world_mut();
    world
        .query::<&parts::HoverText>()
        .iter(world)
        .any(|hover| hover.0 == text)
}

/// The Forge of a character with 5,000 gold in the main backpack and 7,000 in the bank.
fn funds(size: [u32; 2], bank_spendable: bool) -> TestResult<Live> {
    let mut live = Live::new(size, &CAPABILITIES, &[])?;
    live.client.wait("the Forge of the session", |app| {
        Live::play(app).is_some_and(|play| play.link.item_forge_panel().preview.selected)
    })?;
    live.client.press_own_key("0152-item-forge-open")?;
    let owned = wire::Resources {
        bank_gold: 7_000,
        bank_spendable,
        ..resources(5_000, 0, 2)
    };
    browse(&mut live, vec![sword(OTHER, 0)?], owned)?;
    Ok(live)
}

#[test]
fn the_bottom_bar_tells_where_the_gold_and_the_materials_are() -> TestResult {
    scenario(|| {
        for size in SIZES {
            let mut live = funds(size, true)?;
            live.reads("12,000", window)?;
            for text in [
                "Your gold: 5,000 in the main backpack and 7,000 in the bank",
                "Your slivers in the main backpack, its bags and the stash",
                "Your exalted cores in the main backpack, its bags and the stash",
            ] {
                live.client.wait(text, |app| hovers(app, text))?;
            }
        }
        Ok(())
    })
}

#[test]
fn bank_gold_that_cannot_be_spent_is_not_counted_and_the_player_is_told() -> TestResult {
    scenario(|| {
        with_language(Language::Pl, || {
            let mut live = funds(SIZES[0], false)?;
            live.reads("5,000", window)?;
            let text =
                "Twoje złoto: 5,000 w głównym plecaku. Ta postać nie może wydawać złota z banku.";
            live.client.wait(text, |app| hovers(app, text))
        })
    })
}
