//! The admitted cauldron and Minzy run through item USE and NPC dispatch.
use super::TestResult;
use oteryn_gameplay_quests::quest::{bewitched, world_callbacks};

#[test]
fn bewitched_round_cap_deadline_and_minzy_favour_exchange_postgres() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    std::thread::Builder::new()
        .stack_size(256 << 20)
        .spawn(|| -> Result<(), String> {
            let rule = oteryn_gameplay_world_change::rounds::bewitched()?;
            let callback = world_callbacks::load()?
                .into_iter()
                .find(|callback| {
                    bewitched::contribution(&callback.key)
                        && callback
                            .item_on_target
                            .as_ref()
                            .is_some_and(|input| input.item == rule.subjects[0].item)
                })
                .ok_or("first Bewitched ingredient")?;
            let name = callback
                .key
                .strip_prefix("oteryn:quest-callback/")
                .ok_or("callback key")?;
            super::quest_world_callbacks_fixtures::scenario(
                name,
                callback.selector.position.ok_or("cauldron")?,
                false,
            )
            .map_err(|error| error.to_string())
        })?
        .join()
        .map_err(|_| "Bewitched dispatch test thread")?
        .map_err(Into::into)
}

#[test]
fn bewitched_success_boosts_live_party_xp_postgres() -> TestResult {
    super::party_xp_fixtures::run(super::party_xp_fixtures::Case::BewitchedSuccess)
}

#[test]
fn bewitched_missed_round_keeps_live_party_xp_at_base_postgres() -> TestResult {
    super::party_xp_fixtures::run(super::party_xp_fixtures::Case::BewitchedMissedRound)
}
