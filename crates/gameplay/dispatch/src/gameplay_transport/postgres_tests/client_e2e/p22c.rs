use super::super::{
    e2e_eqp_wire::{disconnected, publish_loss},
    fixture::Harness,
    house_transfer_fixtures::{RecoverySource, resume_same_session},
    source_boss_handoff_fixtures::with_step_peer_end,
};
use super::TestResult;
use super::support::{self, runtime::CommandStatus};
use crate::gameplay_transport::{ComposedFreshAdmission, connection::AdmittedSession};
use oteryn_client_ui::cyclopedia_tracker::{self as ui, CyclopediaTrackerPanel};
use oteryn_protocol_oteryn::cyclopedia_tracker::STATE_DOMAIN_CYCLOPEDIA_TRACKER;

const RAT: &str = "oteryn:creature.rat";
pub(super) const CAPS: &[u32] = &[4, 6, 12, 14, 39, 179, 197];

#[test]
fn client_e2e_p22c_tracker_survives_reconnect() -> TestResult {
    support::scenario(support::Case::P22c)
}

pub(super) async fn exercise(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
) -> TestResult {
    let panel = || CyclopediaTrackerPanel {
        selected: true,
        ..Default::default()
    };
    let (end, ()) = with_step_peer_end(owner, admitted, async |mut session| {
        support::tracker_add(&mut session, &mut panel(), RAT, CommandStatus::Accepted).await
    })
    .await?;
    let lost = disconnected(end, "tracker client")?;
    assert_eq!(support::tracked_keys(h, 1).await?, [RAT]);
    publish_loss(owner, lost).await?;
    let resumed = resume_same_session(
        owner,
        lost.game_session_id,
        &RecoverySource::token(73)?,
        73,
        CAPS,
    )
    .await?;
    assert_eq!(
        resumed.continuity.connection_generation,
        lost.continuity.connection_generation + 1
    );

    support::with_step_peer(owner, resumed, async |mut session| {
        let mut panel = panel();
        let snapshot = session
            .gated_snapshot(STATE_DOMAIN_CYCLOPEDIA_TRACKER)
            .ok_or("reconnect tracker snapshot")?;
        assert!(ui::apply_snapshot(&mut panel, &snapshot.payload));
        assert_eq!(ui::bestiary_rows(&panel)[0].creature_key, RAT);
        let before = panel.bestiary_snapshot.clone();
        support::tracker_add(
            &mut session,
            &mut panel,
            "oteryn:creature.invalid-ce2e",
            CommandStatus::Rejected,
        )
        .await?;
        assert_eq!(panel.bestiary_snapshot, before);
        assert_eq!(
            panel.feedback,
            Some("The server refused the tracker action")
        );
        assert_eq!(support::tracked_keys(h, 1).await?, [RAT]);
        Ok(())
    })
    .await
}
