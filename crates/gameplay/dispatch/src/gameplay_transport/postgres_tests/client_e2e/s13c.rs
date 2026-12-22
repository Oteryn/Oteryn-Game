//! Protect Party appears with a duration on nearby members, excluding the out-of-range member.
use super::super::party_buffs_fixtures::run_client;
use super::{TestResult, s13a::protect_party, support};
use crate::bestiary_postgres_harness::{Harness, debug};
use crate::gameplay_transport::{ComposedFreshAdmission, connection::AdmittedSession};
use oteryn_client_runtime::{
    party::{self, PartyCommand, party::decode_party_result},
    spell::{SpellFeedback, cast_selected},
};
use oteryn_session::SpellCastDisposition;

#[test]
fn protect_party_duration_reaches_only_nearby_members_and_recast_is_refused_postgres() -> TestResult
{
    run_client(|h, owner, admitted| Box::pin(exercise(h, owner, admitted)))
}

async fn exercise(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
) -> TestResult {
    let spell = protect_party(owner)?;
    let caster = admitted.item_fence.ok_or("caster fence")?.character_id;
    let caster = oteryn_session::CharacterId::decode(caster.as_bytes()).map_err(debug)?;
    support::with_client(owner, admitted, caster, async |mut client| {
        let mut feedback = SpellFeedback::default();
        assert_eq!(
            cast_selected(&mut client, &mut feedback, spell, false)
                .await?
                .disposition,
            SpellCastDisposition::Cast
        );
        assert_eq!(
            cast_selected(&mut client, &mut feedback, spell, false)
                .await?
                .disposition,
            SpellCastDisposition::CoolingDown
        );
        let response = party::send(&mut client, &PartyCommand::query()).await?;
        let party =
            decode_party_result(&response.view.ok_or("party effects view")?).map_err(debug)?;
        let mut timers = party
            .members
            .iter()
            .map(|member| {
                member
                    .party_spell_remaining_ms
                    .map(|durations| (member.name.as_str(), durations[1]))
                    .ok_or("Protect Party timer")
            })
            .collect::<Result<Vec<_>, _>>()?;
        timers.sort_unstable();
        // Fixture characters 60 (caster), 61 (one step away) and 62 (out of range).
        assert_eq!(
            timers.iter().map(|(name, _)| *name).collect::<Vec<_>>(),
            ["Party Player Ci", "Party Player Cj", "Party Player Ck"]
        );
        assert!((115_000..=120_000).contains(&timers[0].1), "caster");
        assert!((115_000..=120_000).contains(&timers[1].1), "near member");
        assert_eq!(timers[2].1, 0, "out of range member");
        Ok(())
    })
    .await?;
    assert_eq!(h.count("game_party_members").await?, 3);
    Ok(())
}
