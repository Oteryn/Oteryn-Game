use super::super::fixture::{Harness, debug};
use super::TestResult;
use super::support::{self, runtime as client};
use crate::gameplay_transport::{
    ComposedFreshAdmission,
    connection::{AdmittedSession, FirstEntryOutcome},
};
use client::raw_feature::loop_training as wire;
use oteryn_client_ui::training::{self as ui, Panel};

#[test]
fn client_e2e_p14_offline_training_statue() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    support::scenario(support::Case::P14)
}

pub(super) async fn exercise(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
) -> TestResult {
    assert_eq!(admitted.first_entry, FirstEntryOutcome::Positioned);
    let fence = admitted.item_fence.ok_or("offline training fence")?;
    let character = oteryn_protocol_oteryn::CharacterId::decode(fence.character_id.as_bytes())
        .map_err(debug)?;
    support::with_client(owner, admitted, character, async |mut session| {
        let mut panel = Panel { selected: true, ..Default::default() };
        let mut command = client::raw_feature::FeatureCommand {
            capability: wire::CAPABILITY_TRAINING_V1,
            kind: wire::COMMAND_TYPE_OFFLINE_TRAINING,
            payload: Vec::new(),
        };
        support::varint_field(&mut command.payload, 8, u64::MAX);
        assert!(ui::request(&mut panel, command.kind));
        let refused = client::raw_feature::send(&mut session, &command).await?;
        assert_eq!(refused.status, client::CommandStatus::Rejected);
        assert!(!ui::apply(&mut panel, &command, &refused));
        assert_eq!(panel.feedback, "The server refused the training request");
        assert!(!panel.offline_confirmed);
        assert_eq!(support::count(h, "SELECT count(*) FROM game_character_training_markers WHERE cause='logout'").await?, 0);

        let statue = support::map_handle(&session, 16198)?;
        command.payload.clear();
        support::varint_field(&mut command.payload, 8, statue.get());
        assert!(ui::request(&mut panel, command.kind));
        let accepted = client::raw_feature::send(&mut session, &command).await?;
        assert_eq!(accepted.status, client::CommandStatus::Accepted);
        assert!(ui::apply(&mut panel, &command, &accepted));
        assert!(panel.offline_confirmed);
        assert_eq!(panel.feedback, "Offline training selected; the server is logging you out");
        let durable: (i16, i64) = sqlx::query_as("SELECT offline_skill, (SELECT count(*) FROM game_character_training_markers WHERE cause='logout') FROM game_character_build_state")
            .fetch_one(&h.pool).await?;
        assert_eq!(durable, (3, 1));
        Ok(())
    }).await
}
