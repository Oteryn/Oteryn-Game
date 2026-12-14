use super::super::fixture::Harness;
use super::TestResult;
use super::support::{self, runtime as client};
use crate::gameplay_transport::{ComposedFreshAdmission, connection::AdmittedSession};
use oteryn_client_ui::cyclopedia_character::{CyclopediaCharacterPanel, PreparedRequest};

const BLESSING: &str = "oteryn:blessing.the_spiritual_shielding";

#[test]
fn client_e2e_p16_blessing_holdings() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    support::scenario(support::Case::P16)
}

pub(super) async fn exercise(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
) -> TestResult {
    let character = admitted.item_fence.ok_or("blessing fence")?.character_id;
    // Start with a historical holding for the read-only holdings query.
    let mut tx = h.pool.begin().await?;
    sqlx::query("SET LOCAL session_replication_role=replica")
        .execute(&mut *tx)
        .await?;
    sqlx::query("INSERT INTO game_character_blessings(character_id,blessing_key,provenance) VALUES(encode($1,'hex')::uuid,$2,'fixture')")
        .bind(character.as_bytes().as_slice()).bind(BLESSING).execute(&mut *tx).await?;
    tx.commit().await?;
    support::play_selected(owner, admitted, async |mut session| {
        let mut panel = CyclopediaCharacterPanel {
            selected: true,
            ..Default::default()
        };
        panel.blessings.details_selected = true;
        panel.blessings.holdings_selected = true;
        let prepared = PreparedRequest::blessings(&panel).ok_or("blessings request")?;
        prepared.mark_pending(&mut panel);
        let mut command = client::raw_feature::FeatureCommand {
            capability: client::death_protection::CAPABILITY_DEATH_AND_BLESSINGS_V1,
            kind: client::cyclopedia_character::blessings_dialog::COMMAND_TYPE_BLESSINGS_HOLDINGS,
            payload: Vec::new(),
        };
        let result = client::raw_feature::send(&mut session, &command).await?;
        assert_eq!(result.status, client::CommandStatus::Accepted);
        prepared.apply_blessing_holdings(&mut panel, &result);
        assert_eq!(
            panel.blessings.holdings().ok_or("displayed blessing")?,
            [BLESSING]
        );

        command.payload.push(0);
        let result = client::raw_feature::send(&mut session, &command).await?;
        assert_eq!(result.status, client::CommandStatus::Rejected);
        prepared.apply_blessing_holdings(&mut panel, &result);
        assert!(
            panel
                .blessings
                .text()
                .contains("The server refused the blessing holdings query")
        );
        assert!(panel.blessings.extended_holdings.is_none());
        let durable: Vec<String> = sqlx::query_scalar(
            "SELECT blessing_key FROM game_character_blessings ORDER BY blessing_key",
        )
        .fetch_all(&h.pool)
        .await?;
        assert_eq!(durable, [BLESSING]);
        Ok(())
    })
    .await
}
