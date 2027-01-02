//! Opening hours of an NPC shop, asked for every trade window and again for every trade.
use super::*;
use crate::content::npc_catalogue::shop_hours::{self, ShopHours};
use oteryn_gameplay_entities::rashid_schedule::server_save_weekday_and_hour;

impl NpcConversations {
    /// `Err` while the shop of `npc` is closed, with the line that the NPC answers, if any.
    pub fn shop_open(&self, npc: &str) -> Result<(), Option<&str>> {
        // Unreadable hours or an unknown time open no shop.
        let hours = match self.shop_hours(npc) {
            Ok(Some(hours)) => hours,
            Ok(None) => return Ok(()),
            Err(_) => return Err(None),
        };
        let open = self.schedule_now().is_some_and(|now| {
            let (weekday, hour) = server_save_weekday_and_hour(now);
            hours.open(weekday, hour)
        });
        if open {
            Ok(())
        } else {
            Err(hours.closed.as_deref())
        }
    }

    fn shop_hours(&self, npc: &str) -> Result<Option<&ShopHours>, &'static str> {
        #[cfg(any(test, feature = "test-support"))]
        if let Some(hours) = self
            .fixture_shop_hours
            .get()
            .filter(|hours| hours.npc == npc)
        {
            return Ok(Some(hours));
        }
        shop_hours::hours(npc)
    }

    /// Closes the window that a customer still holds after the last hour.
    pub(super) fn refuse_closed_shop(
        &self,
        session: GameSessionId,
        npc: EntityRef,
        line: Option<&str>,
    ) -> NpcTradeRefusal {
        NpcTradeRefusal {
            disposition: NpcIntentDisposition::Rejected,
            update: NpcUpdate {
                conversation: line.map(|line| NpcConversation {
                    open: Some((npc, NpcConversationState::Open)),
                    lines: vec![line.to_owned()],
                }),
                window: self.close_window(session, None),
            },
        }
    }
}
