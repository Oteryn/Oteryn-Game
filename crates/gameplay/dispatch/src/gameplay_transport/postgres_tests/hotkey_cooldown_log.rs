//! Cooldown diagnostics follow committed hotkey equipment moves.
use super::TestResult;
use super::hotkey_equip_fixtures::{ScenarioMode, swap_scenario};

#[test]
fn hotkey_cooldown_log_only_for_a_committed_move_postgres() -> TestResult {
    if crate::bestiary_postgres_harness::configured_admin().is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run("hotkey-cooldown-log", || {
        let mut result = Ok(());
        let lines = oteryn_error_codes::capture(|| {
            // Both scenarios also replay the same command. Only the successful
            // original command can start an action cooldown.
            result = swap_scenario(ScenarioMode::Hands {
                incoming: "oteryn:item.tibia.i50273",
                both: true,
                full: false,
            })
            .and_then(|()| {
                swap_scenario(ScenarioMode::Hands {
                    incoming: "oteryn:item.tibia.i50273",
                    both: true,
                    full: true,
                })
            });
        });
        result?;
        let cooldown_starts: Vec<_> = lines
            .iter()
            .filter(|line| line.contains("event=hotkey_equip_cooldown_started "))
            .collect();
        assert_eq!(
            cooldown_starts.len(),
            1,
            "only the committed move starts a cooldown"
        );
        let line = cooldown_starts[0];
        assert!(line.split_whitespace().any(|field| field == "command_id=1"));
        assert!(line.split_whitespace().any(|field| {
            field
                .strip_prefix("cooldown_started_at_us=")
                .is_some_and(|value| value.parse::<u128>().is_ok())
        }));
        eprintln!("POSTGRES_CASE_COMPLETED hotkey_cooldown_log");
        Ok(())
    })
}
