use super::super::fixture::{Harness, id};
use super::super::item_forge_fixtures::support::{balances, cooldown_elapsed, gain_dust};
use super::TestResult;
use super::support::{self, ClientSession, client};
use crate::gameplay_transport::{ComposedFreshAdmission, connection::AdmittedSession};
use client::cui3::item_forge::Operation;
use oteryn_client_ui::item_forge::{self as ui, ItemForgePanel, reply::Reply};

#[test]
fn client_e2e_p18_dust_to_slivers() -> TestResult {
    support::scenario(support::Case::P18)
}

pub(super) async fn exercise(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
) -> TestResult {
    gain_dust(h, admitted, 100).await?;
    support::with_client(owner, admitted, async |mut session| {
        let mut panel = ItemForgePanel {
            selected: true,
            operation: Operation::DustToSlivers,
            occurrence: id(110),
            ..Default::default()
        };
        assert_eq!(
            convert(&mut session, &mut panel).await?,
            client::CommandStatus::Accepted
        );
        let Some(Reply::Result(receipt)) = &panel.decoded else {
            return Err("the Forge panel did not show the conversion receipt".into());
        };
        assert!(receipt.succeeded && receipt.applied);
        let resources = receipt.resources.as_ref().ok_or("result resources")?;
        assert_eq!((resources.dust, resources.slivers_created), (40, 3));
        let before = panel.decoded.clone();
        assert_eq!(balances(h).await?, (40, 100, 3, 0));

        cooldown_elapsed(h).await?;
        panel.occurrence = id(111);
        assert_eq!(
            convert(&mut session, &mut panel).await?,
            client::CommandStatus::Rejected
        );
        assert_eq!(
            panel.feedback.as_deref(),
            Some("You do not have enough Forge dust.")
        );
        assert_eq!(panel.decoded, before);
        assert_eq!(balances(h).await?, (40, 100, 3, 0));
        assert_eq!(
            support::count(
                h,
                "SELECT count(*) FROM game_forge_operations WHERE applied"
            )
            .await?,
            1
        );
        Ok(())
    })
    .await
}

async fn convert(
    session: &mut ClientSession,
    panel: &mut ItemForgePanel,
) -> TestResult<client::CommandStatus> {
    let command = ui::control_request(panel).ok_or("Forge conversion command")?;
    let result = client::raw_feature::send(
        session,
        &client::raw_feature::FeatureCommand {
            capability: command.capability,
            kind: command.command_type,
            payload: command.payload,
        },
    )
    .await?;
    ui::apply_result(panel, &result);
    Ok(result.status)
}
