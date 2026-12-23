#[cfg(test)]
impl transport::ComposedFreshAdmission<'_, '_, '_> {
    /// Give the actual USE route a map handle minted by the test's item view.
    pub(in crate::gameplay_transport) async fn route_bed_handle_for_test(
        &self,
        admitted: &mut AdmittedSession,
        command: ClientCommandView<'_>,
        item_view: SessionItemView,
    ) -> Result<UseOutcome, &'static str> {
        // The serve loop reserves each command before it reaches the route.
        self.states
            .command_ingress
            .reserve_for_test(admitted, command.command_id)
            .ok_or("the live command stream refused the reservation")?;
        let actor = admitted.runtime_actor.ok_or("no runtime actor")?;
        match route(
            self,
            actor,
            admitted,
            command,
            &mut Some(item_view),
            &mut None,
            &None,
        )
        .await
        {
            Ok(Dispatch::Use(outcome)) => Ok(outcome),
            Ok(Dispatch::UseItem(..)) => Err("the route opened the handle as an item"),
            Ok(_) => Err("the route produced a non-use dispatch"),
            Err(write) if write == WriteState::NotIssued => Err("the route failed before a write"),
            Err(_) => Err("the route failed after a read or a write"),
        }
    }
}

#[cfg(all(test, not(oteryn_pg_shard_secondary)))]
mod fluid_routing_tests {
    #[test]
    fn donor_generic_fluid_handler_runs_after_specific_map_handlers() -> Result<(), String> {
        let route = include_str!("../use_item.rs");
        let fluid = route.find(".use_fluid_on_map(");
        let imbuement = route.find(".use_imbuement_item(");
        let key = route.find(".use_key_on_door(");
        assert!(
            fluid.is_some() && imbuement.is_some() && key.is_some(),
            "handlers present"
        );
        assert!(imbuement < fluid, "imbuement handler before fluid");
        assert!(key < fluid, "key handler before fluid");
        super::tests::run_fluid_fallback_case()
    }
}

#[test]
fn unresolved_use_diagnostic_correlates_stage_and_command() {
    let source = std::panic::Location::caller();
    let owner = unresolved_event("event_item", "owner_error", 17, source);
    let projection = unresolved_event("corpse_open", "projection_error", 17, source);
    assert_eq!(
        owner,
        format!("event=use_command_unresolved stage=event_item reason=owner_error command_id=17 source={source}"),
    );
    assert_eq!(
        projection,
        format!("event=use_command_unresolved stage=corpse_open reason=projection_error command_id=17 source={source}"),
    );
}
