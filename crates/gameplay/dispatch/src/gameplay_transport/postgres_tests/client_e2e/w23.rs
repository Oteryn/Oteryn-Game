use std::time::Duration;

use super::{Harness, TestResult, id, scenario};
use crate::gameplay_transport::{
    ComposedFreshAdmission,
    capabilities::SelectedCapabilities,
    connection::{AdmittedSession, FreshAdmissionAuthority},
};
use oteryn_protocol_oteryn::chat::ChatLine;
use oteryn_session::{SessionEvent, StepDirection, StepDisposition};

#[test]
fn client_e2e_w23_citizenship_and_svargrond_quest_refusal() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    std::thread::Builder::new()
        .stack_size(256 << 20)
        .spawn(|| scenario(None, true).map_err(|error| error.to_string()))?
        .join()
        .map_err(|_| "citizenship client E2E panicked")??;
    Ok(())
}

pub(super) async fn exercise(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    mut admitted: AdmittedSession,
) -> TestResult {
    let capabilities = &[6, 7, 13, 617];
    admitted.continuity.selected_capabilities =
        SelectedCapabilities::select(owner.offered_capabilities(), capabilities)
            .ok_or("movement and feedback offer")?;
    assert_eq!(
        admitted.continuity.selected_capabilities.as_slice(),
        capabilities
    );
    super::super::source_boss_handoff_fixtures::with_client_peer(owner, admitted, async |mut peer| {
        for message in ["You are now a citizen of Town 3.", "You first need to absolve the Barbarian Test Quest to become citizen!"] {
            let step = peer.step_retrying(StepDirection::East).await?;
            assert_eq!(step.disposition, StepDisposition::Moved);
            if message.starts_with("You are now") {
                assert_eq!(peer.world_spatial().actor_position.x, 8);
            }
            peer.service_liveness(Duration::from_millis(150)).await?;
            assert!(peer.take_events().iter().any(|event| matches!(event,
                SessionEvent::ChatLine(delta) if matches!(&delta.value, ChatLine::System { text } if text == message)
            )));
            let town: (i32, i64) = sqlx::query_as(
                "SELECT town_id,(SELECT count(*) FROM game_character_home_town_receipts) FROM game_character_home_towns WHERE character_id=encode($1,'hex')::uuid",
            ).bind(id(41).as_slice()).fetch_one(&h.pool).await?;
            assert_eq!(town, (6, 1));
        }
        Ok(())
    }).await?;
    Ok(())
}
