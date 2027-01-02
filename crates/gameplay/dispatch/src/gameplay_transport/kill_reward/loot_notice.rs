//! Ordinary corpse loot reports use the existing server status-text surface.
#[cfg(test)]
#[allow(unused_imports)]
use oteryn_protocol_oteryn::zones_nologout::MAX_SERVER_MOTD_BYTES;

#[cfg(test)]
#[allow(unused_imports)]
use oteryn_gameplay_dispatch_core::gameplay_transport::kill_reward::loot_notice::{ITEM_NAMES, describe_item};
#[cfg(test)]
pub(in crate::gameplay_transport) use oteryn_gameplay_dispatch_core::gameplay_transport::kill_reward::loot_notice::{LootReasons, LootWords};
#[cfg(test)]
#[allow(unused_imports)]
pub(in crate::gameplay_transport) use oteryn_gameplay_dispatch_core::gameplay_transport::kill_reward::loot_notice::format_report;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn loot_report_uses_global_articles_counts_and_nothing() {
        let coins = &ITEM_NAMES[&3031];
        let rapier = &ITEM_NAMES[&3284];
        assert_eq!(
            format_report(
                "a demon",
                [
                    describe_item(coins.name, coins.article, coins.plural, 11),
                    describe_item(rapier.name, rapier.article, rapier.plural, 1),
                ],
                "",
            ),
            ["Loot of a demon: 11 gold coins, an ice rapier."]
        );
        assert_eq!(
            format_report("an angry demon", [], ""),
            ["Loot of an angry demon: nothing."]
        );
    }

    #[test]
    fn the_report_names_the_reasons_of_further_rolls() {
        let all = LootReasons {
            boosted: true,
            hazard: true,
            prey: true,
        };
        let words = LootWords::new(all);
        assert_eq!(words.text(), "");
        words.settle(true, true);
        words.settle(false, false);
        assert_eq!(
            format_report("a demon", ["a gold coin".to_owned()], words.text()),
            [
                "Loot of a demon: a gold coin (boosted loot, hazard system, active prey bonus, \
                 active wealth duplex)."
            ]
        );
        let prey = LootReasons {
            prey: true,
            ..Default::default()
        };
        assert_eq!(
            format_report("a demon", [], &prey.words(true, false)),
            ["Loot of a demon: nothing (active prey bonus)."]
        );
        assert_eq!(all.words(false, false), "");
        assert_eq!(LootReasons::default().words(true, false), "");
    }

    #[test]
    fn long_loot_report_fits_existing_utf8_status_frames() {
        let descriptions = vec!["é".repeat(90); 6];
        let expected = format!("Loot of a demon: {}.", descriptions.join(", "));
        let lines = format_report("a demon", descriptions, "");
        assert!(lines.len() > 1);
        assert!(lines.iter().all(|line| line.len() <= MAX_SERVER_MOTD_BYTES));
        assert_eq!(lines.join(" "), expected);
    }
}
