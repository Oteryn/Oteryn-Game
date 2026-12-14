use super::super::fixture::Harness;
use super::TestResult;
use super::support::{self, Client, runtime as client};
use crate::gameplay_transport::{ComposedFreshAdmission, connection::AdmittedSession};
use oteryn_client_ui::exiva_settings::{self as ui, ExivaPanel};

#[test]
fn client_e2e_p17_exiva_privacy() -> TestResult {
    support::scenario(support::Case::P17)
}

pub(super) async fn exercise(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
) -> TestResult {
    support::with_step_peer(owner, admitted, async |mut session| {
        let mut panel = ExivaPanel { selected: true, ..Default::default() };
        let edit = ui::request(&mut panel, vec![0, 1]).ok_or("allow-all edit")?;
        let accepted = send(&mut session, edit).await?;
        assert_eq!((accepted.status, accepted.payload.as_slice()), (client::CommandStatus::Accepted, &[1][..]));
        let refresh = send(&mut session, vec![5]).await?;
        assert_eq!(refresh.status, client::CommandStatus::Accepted);
        panel.pending = false;
        assert!(panel.apply(&refresh.payload));
        let before = panel.list.clone();
        assert_eq!(before.as_ref().ok_or("confirmed Exiva list")?.modes, 1);

        let request = ui::request(&mut panel, b"\x06Missing Witness".to_vec()).ok_or("player lookup")?;
        let refused = send(&mut session, request).await?;
        assert_eq!(refused.status, client::CommandStatus::Rejected);
        panel.pending = false;
        assert!(!panel.apply(&refused.payload));
        assert_eq!(panel.error, Some("Exiva request refused; refresh the list"));
        assert_eq!(panel.list, before);
        let stored: (bool, i64) = sqlx::query_as("SELECT (preferences->>'allow_all')::boolean, (SELECT count(*) FROM game_character_spell_privacy_receipts) FROM game_character_spell_privacy")
            .fetch_one(&h.pool).await?;
        assert_eq!(stored, (true, 1));
        Ok(())
    }).await
}

async fn send(
    session: &mut Client,
    payload: Vec<u8>,
) -> TestResult<client::raw_feature::GatedCommandResult> {
    Ok(client::raw_feature::send(
        session,
        &client::raw_feature::FeatureCommand {
            capability: client::exiva::CAPABILITY_EXIVA_SETTINGS_V1,
            kind: client::exiva::COMMAND_TYPE_EXIVA_SETTINGS,
            payload,
        },
    )
    .await?)
}
