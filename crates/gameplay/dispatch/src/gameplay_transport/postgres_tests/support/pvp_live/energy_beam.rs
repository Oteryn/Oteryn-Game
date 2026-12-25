use super::*;
use crate::foundation::ExactActorRef;
use crate::gameplay_transport::actor_spell::qualified_protection_zone;
use oteryn_protocol_oteryn::actor_spell::{SpellCastDisposition, SpellCastIntent, SpellTarget};
use oteryn_protocol_oteryn::world_spatial::StepDirection;

pub(super) async fn exercise(
    owner: &crate::gameplay_transport::ComposedFreshAdmission<'_, '_, '_>,
    native: &crate::content::native_gameplay::NativeGameplayState,
    actor: ExactActorRef,
    session: GameSessionId,
) -> TestResult {
    let book = native.spell_book();
    let spell = (1..=u32::try_from(book.source_len())?)
        .filter_map(std::num::NonZeroU32::new)
        .find(|index| {
            book.indexed(*index)
                .is_some_and(|spell| spell.key == "candidate:spell/energy_beam")
        })
        .ok_or("compiled Energy Beam spell")?;
    {
        let mut runtime = owner.runtime.lock().await;
        assert_eq!(
            qualified_protection_zone(&mut runtime, owner.movement_cells(), actor),
            Some(false)
        );
    }
    assert!(owner.turn_actor(actor, session, StepDirection::East).await);
    let before = owner
        .observe_vitals(actor, session)
        .await
        .ok_or("caster vitals")?
        .1;
    let expected_mana = before
        .mana
        .checked_sub(40)
        .ok_or("Energy Beam mana budget")?;
    let cast = owner
        .complete_actor_spell(
            actor,
            session,
            1,
            SpellCastIntent {
                spell,
                target: SpellTarget::None,
                aim_at_target: false,
            },
        )
        .await
        .ok_or("Energy Beam remained pending")?;
    assert_eq!(cast.disposition, SpellCastDisposition::Cast);
    assert_eq!(
        cast.vitals.ok_or("Energy Beam omitted vitals")?.1.mana,
        expected_mana
    );
    Ok(())
}
