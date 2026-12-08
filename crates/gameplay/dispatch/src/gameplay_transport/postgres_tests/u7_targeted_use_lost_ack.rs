use super::TestResult;

fn run(source: &'static str, thread: &'static str) -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    std::thread::Builder::new()
        .name(thread.into())
        .stack_size(64 << 20)
        .spawn(move || {
            super::imbuement_fixtures::u7_targeted_use_lost_ack_scenario(source)
                .map_err(|error| error.to_string())
        })?
        .join()
        .map_err(|_| "u7 targeted USE lost-ack scenario panicked")?
        .map_err(Into::into)
}

#[test]
fn u7_filled_scroll_apply_lost_ack_replays_once_postgres() -> TestResult {
    run(
        "oteryn:item.tibia.i53769",
        "u7-scroll-apply-lost-ack",
    )
}

#[test]
fn u7_etcher_lost_ack_replays_once_postgres() -> TestResult {
    run("oteryn:item.tibia.i51443", "u7-etcher-lost-ack")
}

#[test]
fn u7_targeted_use_craft_fallback_cannot_replace_owner_postgres() -> TestResult {
    // The authenticated successor sends the identical USE wire again. Its exact
    // DuplicateReplay proves the Craft fallback did not replace the retained owner.
    run("oteryn:item.tibia.i53769", "u7-craft-owner-lost-ack")
}
