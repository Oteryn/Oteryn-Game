//! Santiago looks at the durable armour slot; the same coat in another slot does not count.
#[test]
fn engnpc2_armor_admission_is_fenced_atomic_and_replay_bound()
-> crate::bestiary_postgres_harness::TestResult {
    super::engnpc2_equipped::run_equipped_fixture("armor", "oteryn:item.tibia.i3562", 2)
}
