//! Party spell feedback uses the existing private CHAT-2 egress and capability gating.
use crate::foundation::GameSessionId;
use crate::gameplay_transport::host::{SocialHost, SocialOwner, SpellCastOutcome};
use oteryn_protocol_oteryn::actor_spell::{SpellCastDisposition, SpellCastIntent};

impl<H: SocialHost> SocialOwner<'_, '_, '_, '_, H> {
    pub fn party_spell_feedback(
        &self,
        session: GameSessionId,
        intent: &SpellCastIntent,
        outcome: &SpellCastOutcome,
    ) {
        let Some((spell, _)) = self.spells.source_indexed(intent.spell) else {
            return;
        };
        if !matches!(spell.execution, crate::spell::Execution::PartyBuff(_)) {
            return;
        }
        let text = match outcome.disposition {
            SpellCastDisposition::Cast => "Party spell cast.",
            SpellCastDisposition::CoolingDown => "Party spell is cooling down.",
            SpellCastDisposition::NotEnoughMana => "Not enough mana for the party spell.",
            SpellCastDisposition::NotEnoughSoul => "Not enough soul for the party spell.",
            SpellCastDisposition::LevelTooLow
            | SpellCastDisposition::MagicLevelTooLow
            | SpellCastDisposition::NotAvailable => "Party spell is not available.",
            SpellCastDisposition::TargetRequired
            | SpellCastDisposition::TargetIllegal
            | SpellCastDisposition::Rejected => "Party spell could not be cast.",
        };
        self.host.chat().push_party_spell_feedback(session, text);
    }
}
