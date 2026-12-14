//! Each quest runs from reward access to its chosen claim through live dispatch.
use super::{TestResult, quest_data_journey_fixtures};

fn journey(quest: &'static str) -> TestResult {
    if super::fixture::configured_admin()?.is_none() {
        return Ok(());
    }
    std::thread::Builder::new()
        .name(quest.into())
        .stack_size(64 << 20)
        .spawn(move || {
            quest_data_journey_fixtures::run(Some(quest), None).map_err(|error| error.to_string())
        })?
        .join()
        .unwrap_or_else(|panic| std::panic::resume_unwind(panic))?;
    Ok(())
}

#[test]
fn adorned_uh_rune_reaches_its_chosen_claim() -> TestResult {
    journey("adorned_uh_rune_quest")
}

#[test]
fn barbarian_axe_reaches_its_chosen_claim() -> TestResult {
    journey("barbarian_axe_quest")
}

#[test]
fn battle_axe_reaches_its_chosen_claim() -> TestResult {
    journey("battle_axe_quest")
}

#[test]
fn captain_iglues_treasure_reaches_its_chosen_claim() -> TestResult {
    journey("captain_iglues_treasure_quest")
}

#[test]
fn circle_room_reaches_its_chosen_claim() -> TestResult {
    journey("circle_room_quest")
}

#[test]
fn combat_knife_reaches_its_chosen_claim() -> TestResult {
    journey("combat_knife_quest")
}

#[test]
fn darashia_dragon_reaches_its_chosen_claim() -> TestResult {
    journey("darashia_dragon_quest")
}

#[test]
fn dark_armor_reaches_its_chosen_claim() -> TestResult {
    journey("dark_armor_quest")
}
