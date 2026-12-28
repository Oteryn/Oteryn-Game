//! Source cooldown admission for the existing, independently qualified activity owner.
#[cfg(test)]
#[allow(unused_imports)]
pub(super) use oteryn_gameplay_dispatch_quests::gameplay_transport::endgame_room_policy::{
    matches, matches_source_cooldown,
};

#[cfg(all(test, not(oteryn_pg_shard_secondary)))]
mod tests {
    use super::matches;

    #[test]
    fn m26_every_endgame_identity_retains_its_source_retry_policy() {
        for (boss, hours) in [
            ("the_primal_menace", 20),
            ("goshnar_s_spite", 20),
            ("goshnar_s_malice", 20),
            ("goshnar_s_greed", 20),
            ("goshnar_s_hatred", 20),
            ("goshnar_s_cruelty", 20),
            ("goshnar_s_megalomania_purple", 68),
            ("goshnar_s_megalomania_blue", 68),
            ("goshnar_s_megalomania_green", 68),
            ("ichgahal", 20),
            ("murcion", 20),
            ("vemiath", 20),
            ("chagorz", 20),
            ("bakragore", 68),
        ] {
            let key = format!("oteryn:creature.{boss}");
            let source_ms = hours * 3_600_000;
            assert!(matches(&key, source_ms), "{key}");
            for changed_ms in [0, source_ms - 1, source_ms + 1, u64::MAX] {
                assert!(!matches(&key, changed_ms), "{key}: {changed_ms}");
            }
        }
        assert!(!matches("oteryn:creature.bakragore", 20 * 3_600_000));
        assert!(matches("oteryn:creature.rat", 0));
    }
}
