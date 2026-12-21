use super::TestResult;
use super::autowalk_fixtures::{read, send};
use super::death_ml_loss_composed_fixtures::current_fence;
use super::fixture::{Harness, debug};
use super::parameter_spell_fixtures::find_fiend_client_scenario;
use crate::durability::fresh_admission::FreshAdmissionStore;
use crate::foundation::GameSessionState;
use crate::gameplay_transport::ComposedFreshAdmission;
use crate::gameplay_transport::capabilities::SelectedCapabilities;
use crate::gameplay_transport::composed_admission::{CONDITION_RELEASE_PROBE, HolderCheckoutProbe};
use crate::gameplay_transport::connection::{
    AdmittedSession, ConnectionEnd, ControllerBinding, FreshAdmissionAuthority, IDLE_LIVENESS,
    serve_admitted,
};
use crate::gameplay_transport::last_position::AdmissionPosition;
use oteryn_protocol_oteryn::logout::{
    CAPABILITY_LOGOUT_V1, COMMAND_TYPE_LOGOUT_INTENT, LogoutResult, decode_logout_result,
};
use oteryn_protocol_oteryn::{
    CommandStatus, MessageType, actor_spell, decode_command_result, decode_wire_envelope,
};
use std::{cell::Cell, num::NonZeroU32, sync::Arc, time::Duration};
use tokio::io::DuplexStream;

#[test]
fn spell_cast_with_active_cooldown_releases_on_one_logout_postgres() -> TestResult {
    find_fiend_client_scenario(async |harness, owner, admitted| {
        Some(cast_and_logout(harness, owner, admitted).await)
    })
}

async fn cast_and_logout(
    harness: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    mut admitted: AdmittedSession,
) -> TestResult {
    let actor = admitted.runtime_actor.ok_or("caster")?;
    let session = admitted.game_session_id;
    let fence = current_fence(owner, session).await?;
    assert!(owner.track_restored(session, actor, &AdmissionPosition::FirstLogin, fence));
    let store = FreshAdmissionStore::from_root(harness.root.clone());
    let current = store.current_session(session).await?;
    admitted.controller = Some(ControllerBinding {
        account_id: super::fixture::id(40),
        transport: current.current_transport().ok_or("active transport")?,
    });
    admitted.continuity.selected_capabilities =
        SelectedCapabilities::select(owner.offered_capabilities(), &[6, 7, CAPABILITY_LOGOUT_V1])
            .ok_or("spell logout capabilities")?;
    assert!(
        admitted
            .continuity
            .selected_capabilities
            .contains(CAPABILITY_LOGOUT_V1)
    );
    let (index, spell) = (1..=owner.spells.source_len())
        .filter_map(|index| u32::try_from(index).ok().and_then(NonZeroU32::new))
        .filter_map(|index| owner.spells.indexed(index).map(|spell| (index, spell)))
        .find(|(_, spell)| spell.name == "Light Healing")
        .ok_or("Light Healing")?;
    let cast = actor_spell::encode_spell_cast_intent(&actor_spell::SpellCastIntent {
        spell: index,
        target: actor_spell::SpellTarget::None,
        aim_at_target: false,
    });

    let probe = Arc::new(HolderCheckoutProbe::default());
    let (mut server, mut client) = tokio::io::duplex(1 << 20);
    let serve = CONDITION_RELEASE_PROBE.scope(
        Cell::new(Some(Arc::clone(&probe))),
        serve_admitted(&mut server, admitted, owner, IDLE_LIVENESS),
    );
    let drive = async {
        loop {
            let frame = read(&mut client).await?;
            if decode_wire_envelope(&frame)?.message_type() == MessageType::SnapshotCommit {
                break;
            }
        }
        let command_id = admitted.continuity.next_command_id;
        send(
            &mut client,
            command_id,
            actor_spell::COMMAND_TYPE_WORLD_ACTOR_SPELL_CAST_INTENT,
            &cast,
        )
        .await?;
        let payload = accepted_payload(&mut client, command_id).await?;
        assert_eq!(
            actor_spell::decode_spell_cast_result(&payload).map_err(debug)?,
            actor_spell::SpellCastDisposition::Cast
        );
        {
            let runtime = owner.runtime.lock().await;
            let states = owner.states.spell_states.lock().await;
            let state = states.get(&runtime, actor, session).ok_or("live caster")?;
            let ready = state
                .cooldowns
                .spell_ready_at(&spell.key)
                .ok_or("cooldown")?;
            assert!(
                ready.get() > owner.owner_now().get(),
                "cooldown must be active"
            );
        }

        let logout_id = command_id.checked_add(1).ok_or("command exhaustion")?;
        send(&mut client, logout_id, COMMAND_TYPE_LOGOUT_INTENT, &[]).await?;
        probe.contend_until_waiting(&harness.root).await?;
        let payload = accepted_payload(&mut client, logout_id).await?;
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
    Ok(())
}

async fn accepted_payload(client: &mut DuplexStream, command_id: u64) -> TestResult<Vec<u8>> {
    loop {
        let frame = read(client).await?;
        let envelope = decode_wire_envelope(&frame)?;
        if envelope.message_type() == MessageType::CommandResult {
            let result = decode_command_result(envelope.payload())?;
            assert_eq!(result.command_id, command_id);
            assert_eq!(result.status, CommandStatus::Accepted);
            return Ok(result.payload.to_vec());
        }
    }
}
