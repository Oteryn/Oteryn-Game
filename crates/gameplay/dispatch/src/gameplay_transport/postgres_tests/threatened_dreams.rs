//! Source NPC decisions through the actual dispatch trait and fenced QuestState writer.
//! The test does not seed successful quest flags or call a pure decision in place of dispatch.

use super::TestResult;

use oteryn_gameplay_quests::quest::world_callbacks::Position;

#[test]
fn threatened_dreams_real_npc_source_start_fences_topics_and_recovers_lost_ack() -> TestResult {
    scenario("threatened-dreams-npc")
}

#[test]
fn threatened_dreams_reconnect_advances_past_the_unacknowledged_npc_command() -> TestResult {
    scenario("threatened-dreams-npc-reconnect")
}

#[test]
fn catalogue_npc_reconnect_reproves_the_original_tereban_acceptance() -> TestResult {
    scenario("threatened-dreams-npc-reconnect#catalogue")
}

#[test]
fn liquid_black_npc_reconnect_reproves_the_original_scrutinon_acceptance() -> TestResult {
    scenario("threatened-dreams-npc-reconnect#liquid-black")
}

fn scenario(name: &'static str) -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        eprintln!("THREATENED_DREAMS_NPC_POSTGRES_SKIPPED no_admin_url");
        return Ok(());
    }
    use super::kill_reward_e2e_fixtures::scenario_thread;
    scenario_thread::run_with_stack(name, scenario_thread::LARGE_STACK_BYTES, move || {
        super::quest_world_callbacks_fixtures::scenario(
            name,
            Position {
                x: 33294,
                y: 31677,
                floor: -15,
            },
            false,
        )
    })
}
