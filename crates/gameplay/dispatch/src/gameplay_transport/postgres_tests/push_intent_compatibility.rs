use super::TestResult;
use super::creature_push_fixtures::{LegacyPushCase, legacy_push_scenario};

// TCP length, ClientCommand envelope (connection generation 1), then command 15 with ID 2.
// PushIntentV1 names the fixture's first troll (slot 2, generation 1) and tile (3, 3).
const OLD_PUSH_FRAME: [u8; 40] = [
    0x00, 0x00, 0x00, 0x24, 0x08, 0x07, 0x10, 0x01, 0x22, 0x1e, 0x08, 0x02, 0x10, 0x0f, 0x22, 0x18,
    0x0a, 0x10, 0x97, 0xad, 0xcb, 0xa8, 0xac, 0x5d, 0x83, 0x4b, 0x24, 0x18, 0x61, 0x67, 0xeb, 0x19,
    0xa8, 0xd1, 0x10, 0x01, 0x18, 0x06, 0x20, 0x06,
];

#[test]
fn push_intent_15_moves_and_shares_cooldown_with_command_98_postgres() -> TestResult {
    run(LegacyPushCase::Selected)
}

#[test]
fn push_intent_15_requires_capability_11_postgres() -> TestResult {
    run(LegacyPushCase::Unselected)
}

fn run(case: LegacyPushCase) -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || legacy_push_scenario(case, &OLD_PUSH_FRAME))?
        .join()
        .map_err(|_| "legacy push scenario panicked")?
        .map_err(Into::into)
}
