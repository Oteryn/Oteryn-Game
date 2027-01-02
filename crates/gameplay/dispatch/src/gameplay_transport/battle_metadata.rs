//! Visible-player filter facts; no Account IDs, other Guild IDs, ranks or private roster data.
use super::ComposedFreshAdmission;
use super::connection::AdmittedSession;
#[cfg(test)]
use crate::spell::Vocation;
#[cfg(test)]
use oteryn_gameplay_dispatch_combat::gameplay_transport::battle_metadata::vocation_family;
use oteryn_protocol_oteryn::world_spatial_entities::EntityRef;
impl ComposedFreshAdmission<'_, '_, '_> {
    pub(super) async fn battle_metadata_page(
        &self,
        admitted: AdmittedSession,
        refs: &[EntityRef],
        include_summons: bool,
    ) -> Option<Vec<u8>> {
        self.combat()
            .battle_metadata_page(admitted, refs, include_summons)
            .await
    }
}
macro_rules! authority_methods {
    () => {
        fn battle_metadata_query(
            &self,
            _admitted: $crate::gameplay_transport::AdmittedSession,
            _refs: &[oteryn_protocol_oteryn::world_spatial_entities::EntityRef],
            _include_summons: bool,
        ) -> impl std::future::Future<Output = Option<Vec<u8>>> {
            async { None }
        }
    };
}
pub(super) use authority_methods;
macro_rules! composed_methods {
    () => {
        async fn battle_metadata_query(
            &self,
            admitted: connection::AdmittedSession,
            refs: &[oteryn_protocol_oteryn::world_spatial_entities::EntityRef],
            include_summons: bool,
        ) -> Option<Vec<u8>> {
            self.battle_metadata_page(admitted, refs, include_summons)
                .await
        }
    };
}
pub(super) use composed_methods;
#[cfg(all(test, not(oteryn_pg_shard_secondary)))]
mod tests {
    use super::*;
    #[test]
    fn battle_metadata_preserves_promoted_vocation_families() -> Result<(), &'static str> {
        for (vocation, family) in [
            (Vocation::None, 0),
            (Vocation::Sorcerer, 1),
            (Vocation::MasterSorcerer, 1),
            (Vocation::ElderDruid, 2),
            (Vocation::RoyalPaladin, 3),
            (Vocation::EliteKnight, 4),
            (Vocation::ExaltedMonk, 5),
        ] {
            assert_eq!(vocation_family(vocation), family);
        }
        Ok(())
    }
}
