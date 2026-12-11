use super::{
    FreshAdmissionAuthority, Harness, SelectedCapabilities, TestResult, debug, dispatch_pages,
};
use crate::durability::character_authority::ReconciledCharacterAuthority;
use crate::gameplay_transport::{ComposedFreshAdmission, connection::AdmittedSession};
use oteryn_client_ui::animus_mastery::{AnimusPanel, Intent, panel_text, request};
use oteryn_dev_client::client_runtime::{animus_mastery as wire, raw_feature};

#[test]
fn client_e2e_w08_completed_species_xp_and_read_refusal() -> TestResult {
    dispatch_pages(true)
}

pub(super) async fn exercise(
    h: &Harness,
    authority: &ReconciledCharacterAuthority<'_, '_>,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    mut admitted: AdmittedSession,
    fence: crate::durability::character_progression::CurrentCharacterGameplayFence,
) -> TestResult {
    let species = "oteryn:creature.dragon";
    assert!(
        h.root
            .complete_animus_mastery(authority, &h.node, fence, species)
            .await
            .map_err(debug)?
    );
    admitted.continuity.selected_capabilities = SelectedCapabilities::select(
        &crate::gameplay_transport::animus_mastery::offered(
            owner.offered_capabilities(),
            owner.animus_mastery_available(),
        ),
        &[
            wire::CAPABILITY_ANIMUS_MASTERY_V1,
            wire::CAPABILITY_ANIMUS_MASTERY_XP_V1,
        ],
    )
    .ok_or("Animus capability")?;
    super::super::source_boss_handoff_fixtures::with_client_peer(owner, admitted, async |mut peer| {
        let mut panel = AnimusPanel {
            selected: peer.is_selected(wire::CAPABILITY_ANIMUS_MASTERY_V1),
            xp_selected: peer.is_selected(wire::CAPABILITY_ANIMUS_MASTERY_XP_V1),
            ..Default::default()
        };
        for accepted in [true, false] {
            let payload = request(&mut panel, Intent::Refresh).ok_or("Animus refresh")?;
            let result = raw_feature::send(&mut peer, &raw_feature::FeatureCommand {
                capability: wire::CAPABILITY_ANIMUS_MASTERY_XP_V1,
                kind: wire::COMMAND_TYPE_ANIMUS_MASTERY_XP_QUERY,
                payload,
            }).await?;
            assert_eq!(result.status, if accepted { raw_feature::CommandStatus::Accepted } else { raw_feature::CommandStatus::Rejected });
            assert_eq!(panel.finish(accepted, &result.payload), accepted);
            assert!(panel_text(&panel).contains("Completed species: 1"));
            assert!(panel_text(&panel).contains("+2.00% XP for each mastered species"));
            assert_eq!(panel.keys, [species]);
            if accepted {
                let stored: String = sqlx::query_scalar("SELECT species_key FROM game_character_animus_masteries").fetch_one(&h.pool).await?;
                assert_eq!(stored, species);
                sqlx::query("ALTER TABLE game_character_animus_masteries RENAME TO client_e2e_unavailable_masteries").execute(&h.pool).await?;
            } else {
                assert_eq!(panel.error, Some("Animus request refused; refresh to try again"));
                let stored: String = sqlx::query_scalar("SELECT species_key FROM client_e2e_unavailable_masteries").fetch_one(&h.pool).await?;
                assert_eq!(stored, species);
            }
        }
        Ok(())
    }).await?;
    Ok(())
}
