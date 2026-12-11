use super::super::fixture::Harness;
use super::super::hireling_lifecycle_fixtures::{Case, run_case};
use super::TestResult;
use super::support::{Client, count, count_for_item, runtime, with_step_peer};
use crate::gameplay_transport::{ComposedFreshAdmission, connection::AdmittedSession};
use oteryn_client_ui::hireling::{HirelingPanel, Intent, apply_result, panel_text, request};
use runtime::hireling::{hireling::Request, send};
use std::{future::Future, pin::Pin};

#[test]
fn client_e2e_e12_hireling_summon_updates_panel_and_refuses_wrong_tile() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    run_case(Case::LegacyClientWithExercise(drive))
}

fn drive<'a>(
    h: &'a Harness,
    owner: &'a ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
    summon: Request,
) -> Pin<Box<dyn Future<Output = TestResult> + 'a>> {
    Box::pin(async move {
        let Request::Summon { x, y, floor } = summon else {
            return Err("fixture summon position".into());
        };
        with_step_peer(owner, admitted, async |mut client| {
            assert!(client.world_object_overlay().is_empty());
            let mut panel = HirelingPanel { selected: true, open: true, ..Default::default() };
            assert!(action(&mut client, &mut panel, Intent::Refresh).await?);
            assert_eq!(panel.active, Some(false));
            panel.target = Some((x.checked_add(1).ok_or("wrong summon column")?, y, floor));
            assert!(!action(&mut client, &mut panel, Intent::Summon).await?);
            assert_eq!(panel_text(&panel), "The server refused the hireling request");
            assert_eq!(panel.active, Some(false));
            assert_eq!(count(h, "SELECT count(*) FROM game_hireling_lamp_transitions").await?, 0);

            panel.target = Some((x, y, floor));
            assert!(action(&mut client, &mut panel, Intent::Summon).await?);
            assert!(panel_text(&panel).contains("Banker hireling: summoned"));
            assert!(action(&mut client, &mut panel, Intent::Refresh).await?);
            assert_eq!(panel.active, Some(true));
            assert_eq!(count_for_item(h, "SELECT count(*) FROM game_house_hirelings WHERE hireling_id=encode($1,'hex')::uuid AND active", 141).await?, 1);
            assert_eq!(count(h, "SELECT count(*) FROM game_hireling_lamp_transitions").await?, 1);

            assert!(action(&mut client, &mut panel, Intent::Dismiss).await?);
            assert!(panel_text(&panel).contains("Banker hireling: dismissed"));
            assert_eq!(count_for_item(h, "SELECT count(*) FROM game_house_hirelings WHERE hireling_id=encode($1,'hex')::uuid AND NOT active", 141).await?, 1);
            assert_eq!(count(h, "SELECT count(*) FROM game_hireling_lamp_transitions").await?, 2);
            Ok(())
        }).await
    })
}

async fn action(
    client: &mut Client,
    panel: &mut HirelingPanel,
    intent: Intent,
) -> TestResult<bool> {
    let command = request(panel, intent).ok_or("hireling command")?;
    Ok(apply_result(panel, &send(client, &command).await?))
}
