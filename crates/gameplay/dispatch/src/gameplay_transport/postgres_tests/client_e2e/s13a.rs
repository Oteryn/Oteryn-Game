//! Party spells refuse a lone caster in range, then succeed once a member moves closer.
use super::super::autowalk_fixtures::place;
use super::super::party_buffs_fixtures::run_client;
use super::{TestResult, support};
use crate::bestiary_postgres_harness::{Harness, debug};
use crate::foundation::MovementLocalPosition;
use crate::gameplay_transport::{ComposedFreshAdmission, connection::AdmittedSession};
use oteryn_client_runtime::spell::{SpellFeedback, cast_selected, feedback_text};
use oteryn_session::SpellCastDisposition;
use std::num::NonZeroU32;

#[test]
fn protect_party_range_gate_refuses_then_allows_the_cast_postgres() -> TestResult {
    run_client(|h, owner, admitted| Box::pin(exercise(h, owner, admitted)))
}

pub(super) fn protect_party(owner: &ComposedFreshAdmission<'_, '_, '_>) -> TestResult<NonZeroU32> {
    let spells = owner
        .active_generation
        .and_then(|active| active.native_gameplay())
        .ok_or("native spells")?
        .spell_book();
    (1..=u32::try_from(spells.source_len())?)
        .filter_map(NonZeroU32::new)
        .find(|index| {
            spells
                .source_indexed(*index)
                .is_some_and(|(spell, _)| spell.key == "candidate:spell/protect_party")
        })
        .ok_or_else(|| "Protect Party".into())
}

async fn exercise(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
) -> TestResult {
    let spell = protect_party(owner)?;
    let member = {
        let runtime = owner.runtime.lock().await;
        runtime
            .positioned_actor_census()
            .map_err(debug)?
            .into_iter()
            .find(|(_, position, _)| position.position().x == 2)
            .ok_or("near member")?
            .0
    };
    let member = AdmittedSession {
        runtime_actor: Some(member),
        ..admitted
    };
    let caster = admitted.item_fence.ok_or("caster fence")?.character_id;
    let caster = oteryn_session::CharacterId::decode(caster.as_bytes()).map_err(debug)?;
    support::with_client(owner, admitted, caster, async |mut client| {
        place(
            owner,
            member,
            MovementLocalPosition {
                x: 38,
                y: 0,
                floor: 7,
            },
        )
        .await?;
        let mut feedback = SpellFeedback::default();
        let refused = cast_selected(&mut client, &mut feedback, spell, false).await?;
        assert_eq!(refused.disposition, SpellCastDisposition::Rejected);
        assert_eq!(
            feedback.text(),
            Some(feedback_text(SpellCastDisposition::Rejected))
        );
        place(
            owner,
            member,
            MovementLocalPosition {
                x: 2,
                y: 0,
                floor: 7,
            },
        )
        .await?;
        let cast = cast_selected(&mut client, &mut feedback, spell, false).await?;
        assert_eq!(cast.disposition, SpellCastDisposition::Cast);
        assert_eq!(feedback.text(), Some("Spell cast"));
        Ok(())
    })
    .await?;
    assert_eq!(h.count("game_party_members").await?, 3);
    Ok(())
}
