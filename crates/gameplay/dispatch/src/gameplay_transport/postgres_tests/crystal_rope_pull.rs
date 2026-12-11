use super::TestResult;
use super::vertical_move_fixtures::{RopeUse, agent_rope};

#[test]
fn crystal_rope_pull_rechecks_control_before_item_commit() -> TestResult {
    exercise(RopeUse::PullInterrupted, &[3003])
}

#[test]
fn crystal_rope_tools_pull_ground_stack_through_open_hole() -> TestResult {
    exercise(RopeUse::Pull, &[3003, 646, 9594, 9596, 9598])
}

pub(super) fn lost_ack_scenario() -> TestResult {
    super::fixture::run(async |admin| {
        agent_rope(
            admin,
            "oteryn:item.tibia.i3003",
            385,
            RopeUse::PullLostAck,
        )
        .await
    })
}

#[test]
fn crystal_rope_pulls_creature_before_ground_stack() -> TestResult {
    exercise(RopeUse::PullCreature, &[3003])
}

#[test]
fn crystal_rope_skips_occupied_creature_landing() -> TestResult {
    exercise(RopeUse::PullCreatureFromSouth, &[3003])
}

#[test]
fn crystal_rope_pulled_player_gets_stairhop_cooldown() -> TestResult {
    exercise(RopeUse::PullPlayer, &[3003])
}

#[test]
fn crystal_rope_pull_settles_pulled_players_busy_door_close() -> TestResult {
    exercise(RopeUse::PullPlayerFromDoor, &[3003])
}

#[test]
fn crystal_rope_pull_keeps_a_lost_pulled_players_door_close_for_its_resume() -> TestResult {
    exercise(RopeUse::PullPlayerFromDoorLost, &[3003])
}

#[test]
fn crystal_rope_denies_ghost_swimming_landing() -> TestResult {
    exercise(RopeUse::PullGhost, &[3003])
}

#[test]
fn crystal_rope_skips_full_item_landing() -> TestResult {
    exercise(RopeUse::PullFromFullLanding, &[3003])
}

fn exercise(action: RopeUse, tools: &'static [u32]) -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    std::thread::Builder::new()
        .stack_size(128 << 20)
        .spawn(move || {
            super::fixture::run(async |admin| {
                for id in tools {
                    let key = format!("oteryn:item.tibia.i{id}");
                    agent_rope(admin.clone(), &key, 385, action).await?;
                }
                eprintln!("POSTGRES_CASE_COMPLETED rope pull for {tools:?}");
                Ok(())
            })
            .map_err(|error| error.to_string())
        })?
        .join()
        .map_err(|_| "Crystal rope pull dispatch panicked")?
        .map_err(Into::into)
}

#[test]
fn rope_pull_lost_ack_recovers_on_real_resume() -> super::TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    std::thread::Builder::new()
        .name("rope-pull-lost-ack".into())
        .stack_size(64 << 20)
        .spawn(|| lost_ack_scenario().map_err(|error| error.to_string()))?
        .join()
        .map_err(|_| "rope-pull lost-ack scenario panicked")?
        .map_err(Into::into)
}

#[test]
fn authored_rope_pull_recovers_committed_map_mint_as_use_reply() -> super::TestResult {
    authored_map_mint_recovery(RopeUse::PullAuthoredMintAckLost)
}

#[test]
fn authored_rope_pull_recovers_rolled_back_map_mint_as_use_rejection() -> super::TestResult {
    authored_map_mint_recovery(RopeUse::PullAuthoredMintRollback)
}

fn authored_map_mint_recovery(action: RopeUse) -> super::TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    std::thread::Builder::new()
        .name("authored-rope-map-mint-recovery".into())
        .stack_size(64 << 20)
        .spawn(move || {
            super::fixture::run(async |admin| {
                agent_rope(admin, "oteryn:item.tibia.i3003", 385, action).await
            })
            .map_err(|error| error.to_string())
        })?
        .join()
        .map_err(|_| "authored rope map-mint recovery scenario panicked")?
        .map_err(Into::into)
}
