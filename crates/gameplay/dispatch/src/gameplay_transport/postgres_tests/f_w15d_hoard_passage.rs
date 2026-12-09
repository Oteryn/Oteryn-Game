use super::TestResult;
use super::kill_reward_e2e_fixtures::scenario_thread;
use super::quest_world_callbacks_fixtures::{callback, literal_uses};

#[test]
fn f_w15d_hoard_reentry_refuses_before_the_first_paid_passage() -> TestResult {
    hoard_reentry(
        "f_w15d_hoard_reentry_refuses_before_the_first_paid_passage",
        3,
    )
}

#[test]
fn f_w15d_hoard_reentry_after_the_ring_preserves_durable_progress() -> TestResult {
    hoard_reentry(
        "f_w15d_hoard_reentry_after_the_ring_preserves_durable_progress",
        5,
    )
}

fn hoard_reentry(name: &'static str, stage: i64) -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    scenario_thread::run(name, move || {
        // https://tibia.fandom.com/index.php?curid=69583&oldid=1149608
        // The cursed-gold passage leads to the ring chamber. Reentry after
        // opening the chamber must preserve progress through the ring claim.
        let route = callback("qc-twenty-miles-hoard-4-reentry")?;
        assert_eq!(
            route.selector.position,
            Some(literal_uses::position((33424, 31894, -15)))
        );
        assert_eq!(
            route.teleport,
            Some(literal_uses::position((33422, 31897, -15)))
        );
        let [guard] = route.storage.as_slice() else {
            return Err("expected one hoard passage guard".into());
        };
        assert_eq!((guard.minimum, guard.maximum), (4, 5));
        assert!(route.is_read_only());
        assert_eq!(
            route.failure_message.as_deref(),
            Some("You need cursed gold.")
        );
        literal_uses::exercise(route, 21750, 1, Some(stage), false)?;
        println!("POSTGRES_CASE_COMPLETED {name}");
        Ok(())
    })
}
