//! Run legacy destination initializers without exposing carried reservations to their resets.

use super::{ExchangeRegistry, ExchangeSlot, Mailbox, Outbox, lock};
use std::sync::{Arc, Mutex};

impl Outbox {
    pub(in crate::play) fn initialize_exchange_panels(
        &self,
        slots: &[ExchangeSlot],
        initialize: impl FnOnce(&Self),
    ) {
        ExchangeRegistry::initialize_panels(&mut lock(&self.0), slots, initialize);
    }
}

impl ExchangeRegistry {
    fn initialize_panels(
        mailbox: &mut Mailbox,
        slots: &[ExchangeSlot],
        initialize: impl FnOnce(&Outbox),
    ) {
        let owned = mailbox.exchanges.owned_slots();
        let preserve = |slot| slots.contains(&slot) && owned.contains(&slot);
        let account = preserve(ExchangeSlot::AccountAchievements)
            .then(|| std::mem::take(&mut mailbox.achievements));
        let character = preserve(ExchangeSlot::CharacterAchievements)
            .then(|| std::mem::take(&mut mailbox.cyclopedia_character));
        if let Some(panel) = &character {
            mailbox.cyclopedia_character.blessings.open = panel.blessings.open;
        }
        let gift = (slots.contains(&ExchangeSlot::Gift)
            && (owned.contains(&ExchangeSlot::Gift)
                || mailbox.exchanges.handoff_committed && mailbox.exchanges.gift_registered))
            .then(|| std::mem::take(&mut mailbox.store.gift));
        let house =
            preserve(ExchangeSlot::House).then(|| std::mem::take(&mut mailbox.properties.house));
        let highscores =
            preserve(ExchangeSlot::Highscores).then(|| std::mem::take(&mut mailbox.highscores));
        let party = preserve(ExchangeSlot::Party).then(|| {
            (
                std::mem::take(&mut mailbox.party),
                std::mem::take(&mut mailbox.party_notice_refresh),
            )
        });
        let server_info = preserve(ExchangeSlot::ServerInfo).then(|| {
            (
                std::mem::take(&mut mailbox.server_info),
                mailbox.quest_info_revision.take(),
            )
        });
        let spellbook = preserve(ExchangeSlot::Spellbook)
            .then(|| std::mem::take(&mut mailbox.spellbook_details));

        let training_skills =
            preserve(ExchangeSlot::Training).then(|| mailbox.properties.training.skills.take());

        // These initializers lock their Outbox synchronously. Use a private mailbox
        // while retaining the live lock, so concurrent submission cannot race the reset.
        let exchanges = std::mem::take(&mut mailbox.exchanges);
        let staged = Outbox(Arc::new(Mutex::new(std::mem::take(mailbox))));
        initialize(&staged);
        *mailbox = std::mem::take(&mut lock(&staged.0));
        mailbox.exchanges = exchanges;

        if let Some(mut panel) = account {
            panel.selected = mailbox.achievements.selected;
            mailbox.achievements = panel;
        }
        if let Some(mut panel) = character {
            panel.selected = mailbox.cyclopedia_character.selected;
            panel.blessings = std::mem::take(&mut mailbox.cyclopedia_character.blessings);
            panel.gallery = std::mem::take(&mut mailbox.cyclopedia_character.gallery);
            mailbox.cyclopedia_character = panel;
        }
        if let Some(mut panel) = gift {
            if mailbox.exchanges.handoff_committed {
                panel.quote = None;
            }
            mailbox.store.gift = panel;
        }
        if let Some(mut panel) = house {
            let model = &mailbox.properties.house.model;
            panel.model.selected = model.selected;
            panel.model.guild_acl_selected = model.guild_acl_selected;
            panel.model.auction_order_selected = model.auction_order_selected;
            mailbox.properties.house = panel;
        }
        if let Some(mut panel) = highscores {
            panel.catalogue_selected = mailbox.highscores.catalogue_selected;
            panel.battleye_selected = mailbox.highscores.battleye_selected;
            mailbox.highscores = panel;
        }
        if let Some((mut panel, refresh)) = party {
            panel.selected = mailbox.party.selected;
            panel.chat_selected = mailbox.party.chat_selected;
            mailbox.party = panel;
            mailbox.party_notice_refresh = refresh;
            mailbox.refresh_party_summons();
        }
        if let Some((mut panel, revision)) = server_info {
            panel.selected = mailbox.server_info.selected;
            mailbox.server_info = panel;
            mailbox.quest_info_revision = revision;
        }
        if let Some(mut panel) = spellbook {
            panel.selected = mailbox.spellbook_details.selected;
            mailbox.spellbook_details = panel;
        }
        if let Some(skills) = training_skills {
            mailbox.properties.training.skills = skills;
        }
    }
}
