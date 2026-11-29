//! P12c.client: the live connection sees the lethal vitals before its temple respawn.
use super::full_world_support::{TestResult, world_scenario};
use crate::gameplay_transport::connection::{IDLE_LIVENESS, serve_admitted};
use crate::gameplay_transport::tcp_tls::read_frame;
use oteryn_protocol_oteryn::actor_spell::{STATE_DOMAIN_ACTOR_VITALS, decode_actor_vitals};
use oteryn_protocol_oteryn::{MessageType, decode_state_delta, decode_wire_envelope};

#[test]
fn lethal_vitals_reach_the_session_before_temple_respawn() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run("death-publication", scenario)
}

fn scenario() -> TestResult {
    world_scenario!(
        "death_publication",
        |h,
         request,
         seal,
         authority,
         world_id,
         native,
         world,
         cells,
         room,
         pin,
         deps,
         actor,
         session,
         owner,
         fence,
         admitted| {
            let death_cell = step_west(&mut owner, actor, session).await?;
            let temple = owner.home_temple(session).await.ok_or("home temple")?;
            assert_ne!(death_cell, temple);
            let (mut server, mut client) = tokio::io::duplex(1 << 20);
            let serving = async {
                serve_admitted(&mut server, admitted, &owner, IDLE_LIVENESS).await;
                drop(server);
            };
            let observing_owner = &owner;
            let observing = async move {
                loop {
                    let frame = read_frame(&mut client).await?;
                    if decode_wire_envelope(&frame).map_err(debug)?.message_type()
                        == MessageType::SnapshotCommit
                    {
                        break;
                    }
                }
                {
                    let runtime = observing_owner.runtime.lock().await;
                    let mut states = observing_owner.states.spell_states.lock().await;
                    let hit = states
                        .apply_creature_damage_native(
                            &runtime,
                            actor,
                            session,
                            100_000,
                            crate::foundation::owner_timer::SemanticTimeMicros::from_micros(
                                observing_owner.owner_now().get(),
                            ),
                        )
                        .ok_or("lethal hit")?;
                    assert_eq!(hit.damage.health_after, 0);
                    assert!(states.player_death(&runtime, actor, session).is_some());
                }
                let mut death_revision = None;
                loop {
                    let frame = read_frame(&mut client).await?;
                    let envelope = decode_wire_envelope(&frame).map_err(debug)?;
                    if envelope.message_type() != MessageType::StateDelta {
                        continue;
                    }
                    let delta = decode_state_delta(envelope.payload()).map_err(debug)?;
                    if delta.domain_id != STATE_DOMAIN_ACTOR_VITALS {
                        continue;
                    }
                    assert_eq!(
                        envelope.connection_generation(),
                        admitted.continuity.connection_generation
                    );
                    let vitals = decode_actor_vitals(delta.payload).map_err(debug)?;
                    assert!(vitals.max_health > 0);
                    if let Some(revision) = death_revision {
                        assert_eq!(delta.base_revision, revision);
                        assert_eq!(vitals.health, vitals.max_health);
                        assert_eq!(position(observing_owner, actor).await?, temple);
                        return Ok(());
                    }
                    assert_eq!(vitals.health, 0, "the first vitals delta must show death");
                    assert_eq!(position(observing_owner, actor).await?, death_cell);
                    death_revision = Some(delta.new_revision);
                }
            };
            let (observed, ()): (TestResult, ()) =
                tokio::time::timeout(Duration::from_secs(30), async {
                    tokio::join!(biased; observing, serving)
                })
                .await
                .map_err(|_| "timed out waiting for lethal and respawn vitals")?;
            drop(owner);
            drop(authority);
            drop(seal);
            drop(request);
            h.cleanup().await?;
            observed
        }
    )
}
