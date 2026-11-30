//! An asserted logout uses the same bounded holder hand-off as other live commands.
use super::fixture::{Harness, debug, run};
use super::{Dependencies, TestResult, prepare_current_session, reset, track};
use crate::durability::fresh_admission::FreshAdmissionStore;
use crate::foundation::GameSessionState;
use crate::gameplay_transport::capabilities::SelectedCapabilities;
use crate::gameplay_transport::connection::{
    ConnectionEnd, FirstEntryOutcome, FreshAdmissionAuthority, IDLE_LIVENESS, serve_admitted,
};
use oteryn_protocol_oteryn::logout::{
    CAPABILITY_LOGOUT_V1, COMMAND_TYPE_LOGOUT_INTENT, LogoutResult, decode_logout_result,
    encode_logout_intent,
};

#[test]
fn holderwait_asserted_logout_postgres() -> TestResult {
    super::item_look_fixtures::large_stack(scenario)
}

fn scenario() -> TestResult {
    run(async |admin| {
        reset();
        let harness =
            Harness::create_with_admission_seed(admin, "logout_holderwait", true, false).await?;
        prepare_current_session(&harness).await?;
        let seal = harness.recovery.seal_current().map_err(debug)?;
        let authority = harness
            .root
            .open_character_authority(&seal)
            .await
            .map_err(debug)?;
        let dependencies = Dependencies::new()?;
        let owner = dependencies.owner(&harness, &authority);
        dependencies.initialize(&owner).await;
        owner
            .runtime
            .lock()
            .await
            .initialize_first_entry_position(dependencies.actor)
            .map_err(debug)?;
        track(&owner, &dependencies)?;
        let store = FreshAdmissionStore::from_root(harness.root.clone());
        let mut admitted = dependencies.admitted;
        admitted.first_entry = FirstEntryOutcome::Positioned;
        admitted.item_fence = crate::gameplay_transport::item_fence_of(
            store.current_session(admitted.game_session_id).await?,
        );
        assert!(admitted.item_fence.is_some());
        admitted.continuity.selected_capabilities =
            SelectedCapabilities::select(owner.offered_capabilities(), &[CAPABILITY_LOGOUT_V1])
                .ok_or("logout capability")?;
        let gate = std::sync::Arc::new(super::command_holder_wire::CheckoutGate::default());
        let serving_gate = gate.clone();
        let (mut server, client) = tokio::io::duplex(1 << 20);
        let serving = async {
            let serving = Box::pin(serve_admitted(&mut server, admitted, &owner, IDLE_LIVENESS));
            let end = crate::gameplay_transport::connection::COMMAND_CHECKOUT_GATE
                .scope(serving_gate, serving)
                .await;
            drop(server);
            end
        };
        let driving = async {
            let mut client = client;
            super::command_holder_wire::snapshot_ready(&mut client).await?;
            let reply = super::command_holder_wire::round_trip(
                &harness.root,
                &mut client,
                admitted.continuity.next_command_id,
                COMMAND_TYPE_LOGOUT_INTENT,
                &encode_logout_intent(),
                true,
                &gate,
            )
            .await?;
            assert_eq!(
                decode_logout_result(&reply).map_err(debug)?,
                LogoutResult::Accepted
            );
            Ok::<(), Box<dyn std::error::Error>>(())
        };
        let (end, result) = tokio::join!(serving, driving);
        result?;
        assert!(
            matches!(end, ConnectionEnd::AdmittedThenLoggedOut(_)),
            "{end:?}"
        );
        assert_eq!(
            store
                .current_session(admitted.game_session_id)
                .await?
                .session_state(),
            GameSessionState::Terminal
        );
        drop(owner);
        drop(authority);
        drop(seal);
        harness.cleanup().await
    })
}
