use super::super::{TestResult, client_e2e_runtime as support};
use crate::gameplay_transport::{ComposedFreshAdmission, connection::AdmittedSession};
use oteryn_client_runtime::{raw_feature, spell};
use oteryn_session::{SessionEvent, SpellCastDisposition};
use std::num::NonZeroU32;

#[test]
fn client_e2e_c05_exiva_shows_private_location_and_refuses_while_cooling_down() -> TestResult {
    super::client_case(stringify!(
        client_e2e_c05_exiva_shows_private_location_and_refuses_while_cooling_down
    ))
}

pub(super) async fn exercise(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
    spell: NonZeroU32,
    mana: u32,
) -> TestResult {
    support::play(owner, admitted, async move |mut client| {
        let command = spell::parameter_cast(spell, Some("Fixture Watcher".into()))
            .ok_or("Exiva client intent")?;
        for (disposition, text) in [
            (
                SpellCastDisposition::Cast,
                Some("Fixture Watcher is standing next to you."),
            ),
            (SpellCastDisposition::CoolingDown, None),
        ] {
            raw_feature::send(&mut client, &command).await?;
            let result = client
                .take_events()
                .into_iter()
                .find_map(|event| match event {
                    SessionEvent::ParameterSpellCast { result, position } => {
                        assert_eq!(position, client.world_spatial().actor_position);
                        Some(result)
                    }
                    _ => None,
                })
                .ok_or("parameter spell presentation event")?;
            assert_eq!(result.disposition, disposition);
            assert_eq!(
                result
                    .feedback
                    .as_ref()
                    .map(|feedback| feedback.text.as_str()),
                text
            );
            support::wait_for(&mut client, |client| {
                client
                    .actor_vitals()
                    .is_some_and(|vitals| vitals.mana == mana - 20)
            })
            .await?;
        }
        Ok(())
    })
    .await
}
