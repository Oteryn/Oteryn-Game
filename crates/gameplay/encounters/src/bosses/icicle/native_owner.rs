//! Source Icicle raw addHealth(-100): reuse native damage staging, no armor/resistance pipeline.
oteryn_gameplay_world::map::content_constants! {
    "../../../../../../content/encounters/bosses/icicle-egg.json",
    damage: i64,
}

use oteryn_gameplay_domain::domain::carrier_values::CarrierError;
use oteryn_gameplay_entities::CurrentOwnerExactActorCommit;
use oteryn_gameplay_entities::OwnerDamageCommand;
use oteryn_gameplay_entities::OwnerDamageResult;
use oteryn_gameplay_foundation::foundation::ExactActorRef;

pub trait IcicleCarrierExt {
    fn commit_icicle_egg_raw_batch<T>(
        &mut self,
        actors: &[ExactActorRef],
        occurrence: &[u8],
        binding: &[u8],
        prepare_receipt: impl FnOnce(&[OwnerDamageResult]) -> Result<T, CarrierError>,
    ) -> Result<T, CarrierError>;
}
impl IcicleCarrierExt for CurrentOwnerExactActorCommit<'_> {
    fn commit_icicle_egg_raw_batch<T>(
        &mut self,
        actors: &[ExactActorRef],
        occurrence: &[u8],
        binding: &[u8],
        prepare_receipt: impl FnOnce(&[OwnerDamageResult]) -> Result<T, CarrierError>,
    ) -> Result<T, CarrierError> {
        self.commit_raw_creature_damage_batch(
            actors,
            OwnerDamageCommand {
                target: super::creature_icicle::EGG.as_bytes(),
                occurrence,
                binding,
                damage: FACTS.damage,
            },
            prepare_receipt,
        )
    }
}
