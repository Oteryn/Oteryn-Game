//! Field incoming effects use current equipment and the ordinary timed Item writer.
use crate::durability::DurabilityError;
use crate::durability::item_mint_audit::Type2Transaction;
use crate::durability::spell_item_transaction::StandingTileWrite;
use oteryn_gameplay_domain::domain::condition::DotElement;

impl crate::gameplay_transport::ComposedFreshAdmission<'_, '_, '_> {
    #[cfg(test)]
    pub(in crate::gameplay_transport) async fn equipped_field_damage(
        &self,
        tx: &mut Type2Transaction<'_>,
        write: &StandingTileWrite<'_>,
        element: DotElement,
        damage: u32,
        initial: bool,
        cycle: [u8; 32],
    ) -> Result<u32, DurabilityError> {
        self.owners
            .equipped_field_damage(tx, write, element, damage, initial, cycle)
            .await
    }
}
