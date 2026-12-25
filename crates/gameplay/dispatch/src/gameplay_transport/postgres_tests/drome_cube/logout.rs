//! Logout immediately after a committed Cube reply on the same connection.
use super::*;
use crate::durability::fresh_admission::FreshAdmissionStore;
use crate::foundation::GameSessionState;
use crate::gameplay_transport::capabilities::{
    BUNDLE_WORLD_OFFERED_CAPABILITIES, SelectedCapabilities,
};
use crate::gameplay_transport::composed_admission::{CONDITION_RELEASE_PROBE, HolderCheckoutProbe};
use crate::gameplay_transport::connection::{
    ConnectionEnd, ControllerBinding, IDLE_LIVENESS, serve_admitted,
};
use crate::gameplay_transport::item_fence_of;
use oteryn_protocol_oteryn::logout::{
    CAPABILITY_LOGOUT_V1, COMMAND_TYPE_LOGOUT_INTENT, LogoutResult, decode_logout_result,
};
use oteryn_protocol_oteryn::world_object::{COMMAND_TYPE_USE_INTENT, decode_use_result};
use std::{cell::Cell, sync::Arc};

pub(super) async fn run(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    harness: &Harness,
    actor: ExactActorRef,
    session: GameSessionId,
    index: &ItemDefinitionIndex,
) -> TestResult {
    use super::super::autowalk_fixtures::{result, send};

    let store = FreshAdmissionStore::from_root(harness.root.clone());
    let current = store.current_session(session).await?;
    owner
        .runtime
        .lock()
        .await
        .bind_attacker_lease(actor, session, current.current_character_lease())
        .map_err(debug)?;
    let mut admitted = cases::admitted(owner, actor, session)?;
    admitted.continuity.selected_capabilities = SelectedCapabilities::select(
        // The Cube USE needs capability 15, offered on a bundle World only; 4 requires 6.
        BUNDLE_WORLD_OFFERED_CAPABILITIES,
        &[4, 6, 15, CAPABILITY_LOGOUT_V1, 31],
    )
    .ok_or("Cube logout capabilities")?;
    assert!(
        admitted
            .continuity
            .selected_capabilities
            .contains(CAPABILITY_LOGOUT_V1)
    );
    assert!(admitted.continuity.selected_capabilities.contains(15));
    admitted.controller = Some(ControllerBinding {
        account_id: id(40),
        transport: current.current_transport().ok_or("active transport")?,
    });
    admitted.item_fence = Some(item_fence_of(current).ok_or("Cube logout item fence")?);
    owner.states.command_ingress.admit(admitted.game_session_id);

    let payload = encode_item_use_intent(&cases::intent(index)?).map_err(debug)?;
    let probe = Arc::new(HolderCheckoutProbe::default());
    let (mut server, mut client) = tokio::io::duplex(1 << 20);
    let serve = CONDITION_RELEASE_PROBE.scope(
        Cell::new(Some(Arc::clone(&probe))),
        serve_admitted(&mut server, admitted, owner, IDLE_LIVENESS),
    );
    let drive = async {
        let draw = admitted.continuity.next_command_id;
        send(&mut client, draw, COMMAND_TYPE_USE_INTENT, &payload).await?;
        let (payload, _) = result(&mut client, draw).await?;
        assert_eq!(
            decode_use_result(&payload).map_err(debug)?,
            UseDisposition::Committed
        );

        let logout = draw + 1;
        send(&mut client, logout, COMMAND_TYPE_LOGOUT_INTENT, &[]).await?;
        // The condition save waits for the busy holder inside the logout's own budget, so give
        // the holder back once the save is waiting: it never reports a failed read.
        probe.contend_until_waiting(&harness.root).await?;
        let (payload, _) = result(&mut client, logout).await?;
        assert_eq!(
            decode_logout_result(&payload).map_err(debug)?,
            LogoutResult::Accepted
        );
        Ok::<_, Box<dyn std::error::Error>>(())
    };
    let ((), end) = tokio::time::timeout(Duration::from_secs(30), async {
        tokio::try_join!(drive, async { Ok(serve.await) })
    })
    .await??;
    assert!(
        matches!(end, ConnectionEnd::AdmittedThenLoggedOut(_)),
        "{end:?}"
    );
    assert_eq!(
        store.current_session(session).await?.session_state(),
        GameSessionState::Terminal
    );
    assert_eq!(harness.count("game_drome_cube_uses").await?, 1);
    assert_eq!(source_quantity(harness).await?, 0);
    Ok(())
}
