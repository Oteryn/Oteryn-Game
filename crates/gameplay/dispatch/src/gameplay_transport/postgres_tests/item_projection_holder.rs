use super::TestResult;
use super::browse_field_fixtures::{Case, run_with_client};
use super::fixture::{debug, id};
use super::holder_turn::complete_after_holder_turn;
use crate::gameplay_transport::{
    connection::FreshAdmissionAuthority,
    container_view::{ContainerObservation, ContainerPlan, ContainerViewState},
    item_view::{ItemKey, SessionItemView},
};
use oteryn_protocol_oteryn::container_tree::{ContainerViewIntent, ContainerViewOutcome};

#[test]
fn browse_field_observation_waits_for_the_busy_holder_postgres() -> TestResult {
    run_with_client(Case::StackOrder, async |owner, admitted, _| {
        let actor = admitted.runtime_actor.ok_or("browse actor")?;
        let field = ItemKey::BrowseField {
            x: 7,
            y: 0,
            floor: 7,
        };
        let observe = || owner.observe_container(actor, admitted.item_fence, field);
        let before = observe().await;
        assert!(
            matches!(&before, Some(ContainerObservation::BrowseField { entries, .. }) if !entries.is_empty())
        );
        let observed = complete_after_holder_turn(owner.root, observe()).await?;
        let (
            Some(ContainerObservation::BrowseField {
                entries, position, ..
            }),
            Some(ContainerObservation::BrowseField {
                entries: expected_entries,
                position: expected_position,
                ..
            }),
        ) = (observed, before)
        else {
            return Err("the observation must open after the holder is returned".into());
        };
        assert_eq!(position, expected_position);
        assert_eq!(entries, expected_entries);
        Ok(None)
    })
}

#[test]
fn backpack_open_waits_for_the_busy_holder_postgres() -> TestResult {
    run_with_client(Case::StackOrder, async |owner, admitted, _| {
        let actor = admitted.runtime_actor.ok_or("carried container actor")?;
        let mut items =
            SessionItemView::resume(admitted.continuity.item_view).with_container_tree();
        let inventory = owner
            .observe_join_inventory(actor, admitted, &items)
            .await
            .ok_or("carried item projection")?;
        items.snapshot(inventory, None).map_err(debug)?;
        let handle = items
            .table()
            .handle(&ItemKey::Instance(id(70)))
            .ok_or("backpack handle")?;
        let mut views = ContainerViewState::default();
        let ContainerPlan::Observe(pending) = views
            .plan(
                &mut items,
                ContainerViewIntent::Open {
                    handle,
                    replace_view: None,
                },
            )
            .map_err(debug)?
        else {
            return Err("backpack handle did not plan an observation".into());
        };
        let observed = complete_after_holder_turn(
            owner.root,
            owner.observe_container(actor, admitted.item_fence, pending.key()),
        )
        .await?;
        let (outcome, delta) = views.apply(&mut items, pending, observed).map_err(debug)?;
        assert_eq!(outcome, ContainerViewOutcome::Opened);
        assert!(delta.is_some());
        Ok(None)
    })
}
