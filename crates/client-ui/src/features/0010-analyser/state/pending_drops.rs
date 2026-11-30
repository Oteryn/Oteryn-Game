use super::PendingDropGroup;
use std::collections::VecDeque;

#[derive(Debug, Clone, Default)]
pub struct PendingDropGroups {
    // Keep unresolved receipts in arrival order even after their display rows are evicted.
    pub(super) receipts: VecDeque<PendingDropGroup>,
}

impl PendingDropGroups {
    pub fn clear(&mut self) {
        self.receipts.clear();
    }

    pub(super) fn remove_item(&mut self, item: u32) {
        self.receipts.retain_mut(|receipt| {
            receipt.items.retain(|id| *id != item);
            !receipt.items.is_empty()
        });
    }
}

#[cfg(test)]
mod tests {
    use super::super::MAX_RECENT;
    use crate::analyser::{Panel, protocol};
    use oteryn_client_runtime::{
        CommandStatus,
        analyser::{AnalyserItemCount, ItemInfo, encode_reply},
        raw_feature::GatedCommandResult,
    };
    use std::num::{NonZeroU16, NonZeroU32};

    #[test]
    fn catalogue_replays_every_receipt_beyond_recent_history() -> Result<(), &'static str> {
        let gold = NonZeroU32::new(3031).ok_or("gold coin")?;
        let race = Some(NonZeroU32::MIN);
        let gold_drop = protocol::AnalyserFact::KillLoot {
            race,
            corpse_items: vec![AnalyserItemCount {
                item_type: gold,
                count: NonZeroU16::MIN,
            }],
            gold: 1,
        };
        let mut panel = Panel {
            selected: true,
            auto_track_value: 1,
            ..Default::default()
        };
        let total = MAX_RECENT as u64 + 1023;
        for seconds in 0..total {
            protocol::apply_at(&mut panel, std::slice::from_ref(&gold_drop), seconds);
        }
        assert_eq!(panel.loot_drops.len(), MAX_RECENT);
        assert_eq!(panel.omitted_drops, 1023);
        assert_eq!(panel.tracked_loot_receipts, 0);

        assert!(protocol::catalogue_request(&mut panel).is_some());
        let reply = GatedCommandResult {
            command_id: 1,
            server_sequence: 2,
            status: CommandStatus::Accepted,
            payload: encode_reply(&[ItemInfo {
                item_type: gold.get(),
                name: "Gold coin".into(),
                coin_worth: 1,
            }])?,
        };
        assert!(protocol::catalogue_result(&mut panel, &reply));
        assert_eq!(panel.tracked_loot_receipts, total);
        assert!(panel.pending_drop_groups.receipts.is_empty());
        Ok(())
    }
}
