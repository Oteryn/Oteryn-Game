use super::super::{TestResult, client_e2e_runtime as support};
use crate::gameplay_transport::{ComposedFreshAdmission, connection::AdmittedSession};
use oteryn_client_runtime::{
    spell::{SpellFeedback, cast_selected},
    spell_catalog,
};
use std::{num::NonZeroU32, time::Duration};

#[test]
fn client_e2e_c14_level_up_changes_the_player_spell_catalog() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::scenario(true)
}

pub(super) async fn check_catalog(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
    index: NonZeroU32,
    award_level: impl AsyncFnOnce() -> TestResult,
) -> TestResult {
    support::play_selected(owner, admitted, async move |mut client| {
        let status = |client: &oteryn_session::Session<_>| -> TestResult<(bool, bool)> {
            let catalog = spell_catalog::snapshot(client)?.ok_or("joined spell catalog")?;
            let entry = catalog
                .entries
                .iter()
                .find(|entry| entry.cast_index == index.get())
                .ok_or("level-gated spell")?;
            Ok((entry.learned, entry.available))
        };
        assert_eq!(status(&client)?, (false, false));
        let before = client.actor_vitals().copied().ok_or("pre-level vitals")?;
        let mut feedback = SpellFeedback::default();
        cast_selected(&mut client, &mut feedback, index, false).await?;
        assert_eq!(feedback.text(), Some("Level too low"));
        assert_eq!(client.actor_vitals(), Some(&before));

        award_level().await?;
        let deadline = tokio::time::Instant::now() + Duration::from_secs(20);
        while status(&client)? != (true, true) {
            let remaining = deadline
                .checked_duration_since(tokio::time::Instant::now())
                .ok_or("timed out waiting for the learned and available spell")?;
            client.wait_for_events(remaining).await?;
        }
        assert_eq!(status(&client)?, (true, true));
        Ok(())
    })
    .await
}
