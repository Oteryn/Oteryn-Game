use super::super::fixture::{Harness, id};
use super::super::item_forge_fixtures::support::seed_items;
use super::{TestResult, support};
use crate::gameplay_transport::{ComposedFreshAdmission, connection::AdmittedSession};
use oteryn_client_runtime::{
    CommandStatus,
    container_sort::{self, Request, SortKey},
    container_tree::{self, ContainerViewIntent, ContainerViewOutcome},
    raw_feature::{self, FeatureCommand},
};

#[test]
fn client_e2e_add0146_sort_changes_visible_order_and_refuses_closed_view() -> TestResult {
    support::scenario(support::Case::Add0146)
}

pub(super) async fn exercise(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
) -> TestResult {
    seed_items(
        h,
        &[
            (90, "oteryn:item.tibia.i3031", 3, 0),
            (91, "oteryn:item.tibia.i3031", 7, 0),
        ],
    )
    .await?;
    let order = async || -> TestResult<Vec<i64>> {
        Ok(sqlx::query_scalar(
            "SELECT i.quantity FROM game_item_container_entries e JOIN game_item_instances i USING(item_instance_id) WHERE e.parent_item_instance_id=encode($1,'hex')::uuid ORDER BY e.placement_ordinal DESC",
        ).bind(id(70).as_slice()).fetch_all(&h.pool).await?)
    };
    support::play_selected(owner, admitted, async |mut session| {
        let request = FeatureCommand {
            capability: container_sort::CAPABILITY_CONTAINER_SORT_V1,
            kind: container_sort::COMMAND_TYPE_CONTAINER_SORT,
            payload: Request {
                view: 0,
                key: SortKey::StackSize,
                descending: false,
                containers_first: true,
                recursive: false,
            }
            .encode()
            .ok_or("valid sort request")?
            .to_vec(),
        };
        let refused = raw_feature::send(&mut session, &request).await?;
        assert_eq!(refused.status, CommandStatus::Rejected);
        assert!(
            session
                .container_views()
                .is_none_or(|views| views.views.is_empty())
        );
        assert_eq!(order().await?, [7, 3, 5]);
        assert_eq!(
            support::count(h, "SELECT count(*) FROM game_item_container_sort_receipts").await?,
            0
        );

        let handle = session
            .inventory()
            .and_then(|inventory| inventory.main_backpack)
            .ok_or("backpack")?
            .handle;
        assert_eq!(
            container_tree::send(
                &mut session,
                ContainerViewIntent::Open {
                    handle,
                    replace_view: None
                }
            )
            .await?,
            Some(ContainerViewOutcome::Opened)
        );
        let shown = |session: &support::Client| {
            session
                .container_views()
                .and_then(|views| views.views.first())
                .map(|view| {
                    view.entries
                        .iter()
                        .map(|entry| entry.count.get())
                        .collect::<Vec<_>>()
                })
        };
        support::wait_for_session_events(&mut session, |session| shown(session).is_some()).await?;
        assert_eq!(shown(&session).as_deref(), Some([7, 3, 5].as_slice()));

        let sorted = raw_feature::send(&mut session, &request).await?;
        assert_eq!(
            (sorted.status, sorted.payload.as_slice()),
            (CommandStatus::Accepted, &[1][..])
        );
        support::wait_for_session_events(&mut session, |session| {
            shown(session).as_deref() == Some(&[3, 5, 7])
        })
        .await?;
        assert_eq!(order().await?, [3, 5, 7]);
        assert_eq!(
            support::count(h, "SELECT count(*) FROM game_item_container_sort_receipts").await?,
            1
        );
        Ok(())
    })
    .await
}
