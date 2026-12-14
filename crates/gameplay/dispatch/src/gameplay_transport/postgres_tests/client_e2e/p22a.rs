use super::super::fixture::Harness;
use super::TestResult;
use super::support::{self, runtime::CommandStatus};
use crate::gameplay_transport::{ComposedFreshAdmission, connection::AdmittedSession};
use oteryn_client_ui::cyclopedia_tracker::{CyclopediaTrackerPanel, bestiary_rows};

const RAT: &str = "oteryn:creature.rat";

#[test]
fn client_e2e_p22a_bestiary_membership() -> TestResult {
    support::scenario(support::Case::P22a)
}

pub(super) async fn exercise(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
) -> TestResult {
    support::with_step_peer(owner, admitted, async |mut session| {
        let mut panel = CyclopediaTrackerPanel {
            selected: true,
            ..Default::default()
        };
        support::tracker_add(&mut session, &mut panel, RAT, CommandStatus::Accepted).await?;
        let before = panel.bestiary_snapshot.clone();
        let rows = bestiary_rows(&panel);
        assert_eq!(rows.len(), 1);
        assert_eq!(
            (rows[0].creature_key.as_str(), rows[0].kill_count),
            (RAT, 0)
        );
        assert_eq!(support::tracked_keys(h, 1).await?, [RAT]);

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
