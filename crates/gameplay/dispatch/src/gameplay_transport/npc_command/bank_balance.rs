use std::fmt::Write as _;

use super::{NpcConversations, NpcTalkIntent, NpcTalkOutcome};

pub(super) fn reply(intent: &NpcTalkIntent, balance: u64, reserved: u64) -> NpcTalkOutcome {
    // Inclusive cutoffs from Crystal 201189f8, data/npclib/npc_system/bank_system.lua:48-94.
    let prefix = match balance {
        100_000_000.. => "Few customers have saved as much as you. ",
        10_000_000.. => "You've built a considerable fortune. ",
        1_000_000.. => "You've reached the million-gold mark! ",
        100_000.. => "That is a tidy sum. ",
        _ => "",
    };
    let mut line = format!("{prefix}Your account balance is {balance} gold.");
    if reserved > 0 {
        let _ = write!(
            line,
            " {reserved} gold is reserved for your house bid and first rent."
        );
    }
    NpcConversations::bank_reply(intent, line)
}

#[cfg(all(test, not(oteryn_pg_shard_secondary)))]
mod tests {
    use super::*;
    use oteryn_protocol_oteryn::npc_service::{
        NpcConversation, NpcConversationState, NpcIntentDisposition,
    };
    use oteryn_protocol_oteryn::world_spatial_entities::{ENTITY_IDENTITY_BYTES, EntityRef};

    #[test]
    fn bank_balance_dispatch_reply_at_each_tier_boundary() {
        let intent = NpcTalkIntent {
            npc_actor: EntityRef {
                identity: [1; ENTITY_IDENTITY_BYTES],
                generation: 1,
            },
            text: "balance".into(),
        };
        for (balance, expected) in [
            (99_999, "Your account balance is 99999 gold."),
            (
                100_000,
                "That is a tidy sum. Your account balance is 100000 gold.",
            ),
            (
                999_999,
                "That is a tidy sum. Your account balance is 999999 gold.",
            ),
            (
                1_000_000,
                "You've reached the million-gold mark! Your account balance is 1000000 gold.",
            ),
            (
                9_999_999,
                "You've reached the million-gold mark! Your account balance is 9999999 gold.",
            ),
            (
                10_000_000,
                "You've built a considerable fortune. Your account balance is 10000000 gold.",
            ),
            (
                99_999_999,
                "You've built a considerable fortune. Your account balance is 99999999 gold.",
            ),
            (
                100_000_000,
                "Few customers have saved as much as you. Your account balance is 100000000 gold.",
            ),
        ] {
            let outcome = reply(&intent, balance, 0);
            assert_eq!(outcome.disposition, NpcIntentDisposition::Ok);
            assert!(!outcome.unknown);
            assert!(!outcome.inventory_changed);
            assert!(outcome.window.is_none());
            assert_eq!(
                outcome.conversation,
                Some(NpcConversation {
                    open: Some((intent.npc_actor, NpcConversationState::Open)),
                    lines: vec![expected.into()],
                }),
                "balance {balance}"
            );
        }
    }
}
