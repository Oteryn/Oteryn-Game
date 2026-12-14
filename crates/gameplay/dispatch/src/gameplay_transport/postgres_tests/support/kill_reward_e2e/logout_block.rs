use super::super::{
    TestResult,
    fixture::{debug, join_two},
};
use crate::foundation::{MessageType, decode_wire_envelope};
use crate::gameplay_transport::attack::COMBAT_REFRESH;
use crate::gameplay_transport::connection::{
    AdmittedSession, FirstEntryOutcome, LivenessPolicy, serve_admitted,
};
use crate::gameplay_transport::tcp_tls::read_frame;
use crate::gameplay_transport::{
    ComposedFreshAdmission,
    capabilities::{PRODUCTION_OFFERED_CAPABILITIES, SelectedCapabilities},
};
use oteryn_protocol_oteryn::{
    attack, decode_snapshot_chunk, decode_state_delta, item_view,
    world_spatial_entities as entities,
};
use std::{sync::atomic::Ordering, time::Duration};

pub(super) async fn qualify(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    mut admitted: AdmittedSession,
    last_hit: u64,
) -> TestResult {
    let actor = admitted.runtime_actor.ok_or("admitted actor")?;
    let session = admitted.game_session_id;
    let until = owner
        .combat_lock_fact(actor, session)
        .await
        .pve_in_fight_until
        .ok_or("lethal attack must lock logout")?;
    assert_eq!(until.get(), last_hit + 60_000_000);
    let set_time = |micros| {
        owner
            .states
            .test_owner_time
            .store(micros + 1, Ordering::Relaxed)
    };
    set_time(last_hit);
    let (current, _) =
        crate::durability::fresh_admission::FreshAdmissionStore::from_root(owner.root.clone())
            .current_session_at(session)
            .await?;
    admitted.first_entry = FirstEntryOutcome::Positioned;
    admitted.item_fence =
        Some(crate::gameplay_transport::item_fence_of(current).ok_or("item fence")?);
    admitted.continuity.selected_capabilities = SelectedCapabilities::select(
        PRODUCTION_OFFERED_CAPABILITIES,
        &[
            item_view::CAPABILITY_ITEM_VIEW_MOVE_V1,
            entities::CAPABILITY_WORLD_SPATIAL_ENTITIES,
            attack::CAPABILITY_ATTACK_V1,
        ],
    )
    .ok_or("combat and corpse capabilities")?;

    let (mut server, mut client) = tokio::io::duplex(1 << 20);
    let serving = async move {
        serve_admitted(
            &mut server,
            admitted,
            owner,
            LivenessPolicy {
                interval: Duration::from_secs(120),
                missed_limit: 3,
            },
        )
        .await
    };
    let driving = async move {
        // The real-time guard covers the phases before the paused clock; the paused phase below
        // advances virtual time past it and is bounded by its own owner-tick timeout.
        tokio::time::timeout(Duration::from_secs(30), async {
        let mut locked = None;
        loop {
            let bytes = read_frame(&mut client).await?;
            let frame = decode_wire_envelope(&bytes)?;
            match frame.message_type() {
                MessageType::SnapshotChunk => {
                    let (_, domains) = decode_snapshot_chunk(frame.payload())?;
                    for domain in domains {
                        match domain.domain_id {
                            attack::STATE_DOMAIN_ACTOR_COMBAT_STATE => {
                                locked = Some(
                                    attack::decode_actor_combat_state(domain.payload)
                                        .map_err(debug)?
                                        .in_fight,
                                );
                            }
                            _ => {}
                        }
                    }
                }
                MessageType::SnapshotCommit => break,
                _ => {}
            }
        }
        assert_eq!(locked, Some(true));
        // An unresolved durable attempt makes the real map readiness check retryable.
        let mut permit = owner
            .spell_lane
            .acquire()
            .await
            .map_err(|_| "unexpected parked spell lane")?;
        permit.open_commit_window((), |_| Box::new(())).park();
        drop(permit);
        assert!(!owner.ensure_source_map_initialized().await);
        Ok::<_, Box<dyn std::error::Error>>(())
        })
        .await??;
        tokio::time::pause();
        set_time(until.get() - 1_000);
        tokio::time::advance(Duration::from_micros(59_999_000)).await;
        assert_eq!(
            owner
                .combat_lock_fact(actor, session)
                .await
                .pve_in_fight_until,
            Some(until)
        );
        set_time(until.get());
        tokio::time::advance(Duration::from_millis(1)).await;
        let unlock = tokio::time::timeout(COMBAT_REFRESH, async {
            loop {
                let bytes = read_frame(&mut client).await?;
                let frame = decode_wire_envelope(&bytes)?;
                if frame.message_type() == MessageType::StateDelta {
                    let delta = decode_state_delta(frame.payload())?;
                    if delta.domain_id == attack::STATE_DOMAIN_ACTOR_COMBAT_STATE
                        && !attack::decode_actor_combat_state(delta.payload)
                            .map_err(debug)?
                            .in_fight
                    {
                        return Ok::<_, Box<dyn std::error::Error>>(());
                    }
                }
            }
        })
        .await;
        tokio::time::resume();
        unlock.map_err(|_| "no combat unlock frame within one owner tick")??;
        Ok::<_, Box<dyn std::error::Error>>(())
    };
    let (_, result) = join_two(serving, driving).await;
    owner.states.test_owner_time.store(0, Ordering::Relaxed);
    result
}
