use super::TestResult;
use super::quest_world_callbacks_fixtures::{callback, literal_uses};

#[test]
fn cathedral_note_debits_selected_copy_and_expires_after_commit() -> TestResult {
    scenario(true, false)
}

#[test]
fn cathedral_note_wrong_mission_stage_preserves_both_copies_and_wall() -> TestResult {
    scenario(false, false)
}

#[test]
fn cathedral_note_debits_selected_copy_and_expires_from_main_era_save() -> TestResult {
    scenario(true, true)
}

fn scenario(ready: bool, main_era_save: bool) -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run(
        "thieves-guild-cathedral-note",
        move || {
            let callback = callback("thieves-guild-cathedral-note")?;
            let native = callback.selector.native.as_ref().ok_or("Cathedral wall")?;
            let track = callback.storage.first().ok_or("Mission 08")?;
            let stage = if ready { track.minimum } else { track.set };
            literal_uses::exercise(
                callback.clone(),
                native.appearance,
                native.ordinal,
                Some(stage),
                main_era_save,
            )
        },
    )
}
