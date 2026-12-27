//! Sourced automatic item speech uses the existing bounded local CHAT egress.
#[cfg(test)]
use super::*;
#[cfg(test)]
#[allow(unused_imports)]
use crate::chat::Heard;
#[cfg(test)]
#[allow(unused_imports)]
use oteryn_gameplay_items::novelty_items;

#[cfg(test)]
#[allow(unused_imports)]
use oteryn_gameplay_dispatch_core::gameplay_transport::chat_intent::item_actions::item_listeners;

#[cfg(all(test, not(oteryn_pg_shard_secondary)))]
mod tests {
    #![allow(
        clippy::expect_used,
        reason = "the fixture requires the exact captured dice rule"
    )]
    use super::*;

    #[test]
    fn dice_uses_source_x_bounds_and_default_y_viewport_without_say_clipping() {
        let rule = novelty_items::rule_for_key("oteryn:item.tibia.i5792").expect("source die");
        assert_eq!(rule.dice_speech_range, Some([3, 3, 11, 11]));
        let selected = novelty_items::select(rule, 5792, |_, _| Some(0)).expect("source roll");
        let origin = ChatPosition {
            x: 100,
            y: 100,
            floor: 7,
        };
        let listeners = [
            (
                1,
                ChatPosition {
                    x: 97,
                    y: 89,
                    floor: 7,
                },
            ),
            (
                2,
                ChatPosition {
                    x: 103,
                    y: 111,
                    floor: 7,
                },
            ),
            (
                3,
                ChatPosition {
                    x: 104,
                    y: 100,
                    floor: 7,
                },
            ),
            (
                4,
                ChatPosition {
                    x: 100,
                    y: 112,
                    floor: 7,
                },
            ),
            (
                5,
                ChatPosition {
                    x: 100,
                    y: 100,
                    floor: 8,
                },
            ),
        ];
        assert_eq!(
            item_listeners(&selected.effects, origin, listeners),
            vec![(1, Heard::Text), (2, Heard::Text)]
        );
    }
}
