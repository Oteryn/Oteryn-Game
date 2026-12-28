//! Extra donor callbacks use the ordinary corpse loot plan and its existing mint receipts.
#[cfg(test)]
#[allow(unused_imports)]
pub(super) use oteryn_gameplay_dispatch_core::gameplay_transport::echo_warden::WARDEN;
#[cfg(test)]
use oteryn_gameplay_dispatch_quests::gameplay_transport::echo_warden::drops::{
    category_candidates, slain_source_name,
};
pub(in crate::gameplay_transport) use oteryn_gameplay_dispatch_quests::gameplay_transport::echo_warden::drops::{soul_core_drops, warden_catalyst, warden_scroll};

#[cfg(all(test, not(oteryn_pg_shard_secondary)))]
mod tests {
    use super::*;

    #[test]
    fn category_drop_uses_source_race_and_retains_candidates_without_native_profiles_or_cores() {
        let constructs = category_candidates("Cake Golem");
        assert!(
            constructs
                .iter()
                .any(|candidate| candidate.race_id == Some(680))
        );
        let none_race = category_candidates("Terrified Elephant");
        assert!(
            none_race
                .iter()
                .any(|candidate| candidate.race_id == Some(0))
        );
        assert!(
            none_race
                .iter()
                .any(|candidate| candidate.registration_name == "The Unwelcome")
        );
        assert!(
            !none_race
                .iter()
                .any(|candidate| candidate.registration_name == "Elephant")
        );
        assert!(
            category_candidates("Old Wolf")
                .iter()
                .all(|candidate| candidate.race == 0)
        );
        assert!(
            category_candidates("Wolf")
                .iter()
                .all(|candidate| candidate.race != 0)
        );
        assert!(category_candidates("oteryn:creature.wolf").is_empty());
        assert_eq!(slain_source_name("Old Wolf"), "Wolf");
        assert_eq!(slain_source_name("Nomad Blue"), "Nomad");
        assert_eq!(
            slain_source_name("fixture:unknown-source"),
            "fixture:unknown-source"
        );
    }
}
