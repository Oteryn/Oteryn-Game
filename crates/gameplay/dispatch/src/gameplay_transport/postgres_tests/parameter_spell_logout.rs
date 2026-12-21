//! A committed spell cooldown remains active before one terminal logout.

use super::autowalk_fixtures::{read, send};
use super::fixture::{Harness, debug, id};
use super::srx3_native_source_cast_fixtures::NativeOwnerClock;
use super::{TestResult, parameter_spell_fixtures};
use crate::foundation::{MessageType, decode_wire_envelope};
use crate::gameplay_transport::ComposedFreshAdmission;
use crate::gameplay_transport::capabilities::SelectedCapabilities;
use crate::gameplay_transport::connection::{
    AdmittedSession, FreshAdmissionAuthority, IDLE_LIVENESS, serve_admitted,
};
use oteryn_protocol_oteryn::{CommandStatus, actor_spell, decode_command_result};
use std::{num::NonZeroU32, time::Duration};

#[test]
fn spell_cast_with_active_cooldown_releases_on_one_logout_postgres() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    parameter_spell_fixtures::find_fiend_client_scenario(async |harness, owner, admitted| {
        Some(logout_with_cooldown(owner, harness, admitted).await)
    })
}

async fn logout_with_cooldown(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    harness: &Harness,
    mut admitted: AdmittedSession,
) -> TestResult {
    use crate::durability::fresh_admission::FreshAdmissionStore;
    use crate::foundation::GameSessionState;
    use crate::gameplay_transport::composed_admission::{
        CONDITION_RELEASE_PROBE, HolderCheckoutProbe,
    };
    use crate::gameplay_transport::connection::{ConnectionEnd, ControllerBinding};
    use oteryn_protocol_oteryn::logout::{
        CAPABILITY_LOGOUT_V1, COMMAND_TYPE_LOGOUT_INTENT, LogoutResult, decode_logout_result,
    };
    use std::{cell::Cell, sync::Arc};

    let actor = admitted.runtime_actor.ok_or("caster")?;
    let session = admitted.game_session_id;
    let store = FreshAdmissionStore::from_root(harness.root.clone());
    let current = store.current_session(session).await?;
    admitted.controller = Some(ControllerBinding {
        account_id: id(40),
        transport: current.current_transport().ok_or("active transport")?,
    });
    admitted.continuity.selected_capabilities =
        SelectedCapabilities::select(owner.offered_capabilities(), &[4, CAPABILITY_LOGOUT_V1])
            .ok_or("spell and logout capabilities")?;
    let book = owner
        .active_generation
        .and_then(|active| active.native_gameplay())
        .ok_or("native spell catalogue")?
        .spell_book();
    let spell = &book.spoken("exura").ok_or("Light Healing")?.spell;
    let index = (1..=u32::try_from(book.source_len())?)
        .filter_map(NonZeroU32::new)
        .find(|index| {
            book.indexed(*index)
                .is_some_and(|entry| entry.key == spell.key)
        })
        .ok_or("Light Healing index")?;
    let cast = actor_spell::encode_spell_cast_intent(&actor_spell::SpellCastIntent {
        spell: index,
        target: actor_spell::SpellTarget::None,
        aim_at_target: false,
    });
    let clock = NativeOwnerClock::new(owner);
    clock.set(1_000_000);
    let probe = Arc::new(HolderCheckoutProbe::default());
    let (mut server, mut client) = tokio::io::duplex(1 << 20);
    let serve = CONDITION_RELEASE_PROBE.scope(
        Cell::new(Some(Arc::clone(&probe))),
        serve_admitted(&mut server, admitted, owner, IDLE_LIVENESS),
    );
    let drive = async {
        loop {
            if decode_wire_envelope(&read(&mut client).await?)?.message_type()
                == MessageType::SnapshotCommit
            {
                break;
            }
        }
        let cast_id = admitted.continuity.next_command_id;
        send(
            &mut client,
            cast_id,
            actor_spell::COMMAND_TYPE_WORLD_ACTOR_SPELL_CAST_INTENT,
            &cast,
        )
        .await?;
        let (status, payload) = result(&mut client, cast_id).await?;
        assert_eq!(status, CommandStatus::Accepted);
        assert_eq!(
            actor_spell::decode_spell_cast_result(&payload).map_err(debug)?,
            actor_spell::SpellCastDisposition::Cast,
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
        let logout_id = cast_id + 1;
        send(&mut client, logout_id, COMMAND_TYPE_LOGOUT_INTENT, &[]).await?;
        probe.contend(&harness.root).await?;
        let (_, payload) = result(&mut client, logout_id).await?;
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

async fn result(
    client: &mut tokio::io::DuplexStream,
    command: u64,
) -> TestResult<(CommandStatus, Vec<u8>)> {
    loop {
        let frame = read(client).await?;
        let envelope = decode_wire_envelope(&frame)?;
        if envelope.message_type() == MessageType::CommandResult {
            let reply = decode_command_result(envelope.payload()).map_err(debug)?;
            assert_eq!(reply.command_id, command);
            return Ok((reply.status, reply.payload.to_vec()));
        }
    }
}
//! A spell cast with an active cooldown can end its session on one logout.
use super::fixture::{Harness, debug, join_two};
use super::{TestResult, parameter_spell_fixtures};
use crate::foundation::{MessageType, decode_wire_envelope};
use crate::gameplay_transport::ComposedFreshAdmission;
use crate::gameplay_transport::capabilities::SelectedCapabilities;
use crate::gameplay_transport::connection::{
    AdmittedSession, ControllerBinding, FreshAdmissionAuthority, IDLE_LIVENESS, serve_admitted,
};
use oteryn_protocol_oteryn::actor_spell;
use std::time::Duration;
use tokio::io::AsyncWriteExt;

#[test]
fn spell_cast_with_active_cooldown_releases_on_one_logout_postgres() -> TestResult {
    // Case 1 supplies a solo druid and current controller and item fences.
    parameter_spell_fixtures::scenario_with_driver(1, async |h, owner, admitted| {
        Some(cast_and_logout(owner, h, admitted).await)
    })
}

async fn cast_and_logout(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    harness: &Harness,
    mut admitted: AdmittedSession,
) -> TestResult {
    use super::autowalk_fixtures::{read, send};
    use super::watch_use_fixtures::accepted_reply;
    use crate::durability::fresh_admission::FreshAdmissionStore;
    use crate::foundation::GameSessionState;
    use crate::gameplay_transport::composed_admission::{
        CONDITION_RELEASE_PROBE, HolderCheckoutProbe,
    };
    use crate::gameplay_transport::connection::ConnectionEnd;
    use oteryn_protocol_oteryn::logout::{
        CAPABILITY_LOGOUT_V1, COMMAND_TYPE_LOGOUT_INTENT, LogoutResult, decode_logout_result,
    };
    use std::{cell::Cell, sync::Arc};

    admitted.continuity.selected_capabilities =
        SelectedCapabilities::select(owner.offered_capabilities(), &[6, 7, CAPABILITY_LOGOUT_V1])
            .ok_or("spell logout capabilities")?;
    assert!(
        admitted
            .continuity
            .selected_capabilities
            .contains(CAPABILITY_LOGOUT_V1)
    );
    let actor = admitted.runtime_actor.ok_or("caster")?;
    let session = admitted.game_session_id;
    let store = FreshAdmissionStore::from_root(harness.root.clone());
    let current = store.current_session(session).await?;
    admitted.controller = Some(ControllerBinding {
        account_id: super::fixture::id(40),
        transport: current.current_transport().ok_or("active transport")?,
    });
    let (index, spell) = (1..=owner.spells.source_len())
        .filter_map(|i| u32::try_from(i).ok().and_then(std::num::NonZeroU32::new))
        .filter_map(|i| owner.spells.indexed(i).map(|spell| (i, spell)))
        .find(|(_, spell)| spell.name == "Light Healing")
        .ok_or("Light Healing")?;
    let cast = actor_spell::encode_spell_cast_intent(&actor_spell::SpellCastIntent {
        spell: index,
        target: actor_spell::SpellTarget::None,
        aim_at_target: false,
    });

    let probe = Arc::new(HolderCheckoutProbe::default());
    let (mut server, mut client) = tokio::io::duplex(1 << 20);
    let drive = async {
        loop {
            let frame = read(&mut client).await?;
            if decode_wire_envelope(&frame).map_err(debug)?.message_type()
                == MessageType::SnapshotCommit
            {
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
        let payload = accepted_reply(&mut client, command_id).await?;
        assert_eq!(
            actor_spell::decode_spell_cast_result(&payload).map_err(debug)?,
            actor_spell::SpellCastDisposition::Cast,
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
        let command_id = command_id + 1;
        send(&mut client, command_id, COMMAND_TYPE_LOGOUT_INTENT, &[]).await?;
        let (_, payload) = tokio::try_join!(
            async {
                probe.contend(&harness.root).await?;
                Ok::<_, Box<dyn std::error::Error>>(())
            },
            accepted_reply(&mut client, command_id),
        )?;
        client.shutdown().await?;
        assert_eq!(
            decode_logout_result(&payload).map_err(debug)?,
            LogoutResult::Accepted
        );
        Ok::<_, Box<dyn std::error::Error>>(())
    };
    let (end, result) = tokio::time::timeout(
        Duration::from_secs(30),
        join_two(
            CONDITION_RELEASE_PROBE.scope(
                Cell::new(Some(Arc::clone(&probe))),
                serve_admitted(&mut server, admitted, owner, IDLE_LIVENESS),
            ),
            drive,
        ),
    )
    .await?;
    result?;
    assert!(matches!(end, ConnectionEnd::AdmittedThenLoggedOut(_)));
    assert_eq!(
        store.current_session(session).await?.session_state(),
        GameSessionState::Terminal
    );
    Ok(())
}
