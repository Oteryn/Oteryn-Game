use super::{
    Dependencies, Harness, StepDirection, StepDisposition, TestResult, UseDisposition, debug, id,
    large_stack, prepare_current_session, run,
};

#[test]
fn entry_room_postgres_step_survives_peer_using_unrelated_door() -> TestResult {
    large_stack(|| {
        run(async |admin| {
            use crate::gameplay_transport::connection::{FreshAdmissionAuthority, UseCommand};
            use crate::gameplay_transport::paced_movement::STEP_PREFLIGHT_BARRIER;
            use oteryn_protocol_oteryn::world_object::WorldObjectTarget;
            let h =
                Harness::create_with_admission_seed(admin, "entry_door_step", true, false).await?;
            prepare_current_session(&h).await?;
            let seal = h.recovery.seal_current().map_err(debug)?;
            let authority = h
                .root
                .open_character_authority(&seal)
                .await
                .map_err(debug)?;
            // A step needs a Channel pinned to the artifact its cells were compiled from.
            let world = crate::foundation::WorldId::decode(&id(42)).map_err(debug)?;
            let room = crate::content::qualify_native_entry_room(world).map_err(debug)?;
            let start = room.entry_start();
            let pin = super::ChannelContentPin::from_activation(
                world,
                1,
                room.compiled().server_digest(),
                room.compiled().client_digest(),
                room.frame_binding().digest(),
                room.map_revision_digest(),
                (start.x, start.y, start.floor),
            );
            let deps = Dependencies::with_content(
                pin,
                room,
                crate::spell::cast::v1_spell_book().map_err(debug)?,
            )?;
            let owner = deps.owner(&h, &authority);
            let session = deps.admitted.game_session_id;
            // STEP refreshes stored PvP locks under the actor's bound character lease.
            let fence = super::current_fence(&owner, session).await?;
            let lease = crate::foundation::CharacterLease::new(
                crate::foundation::CharacterId::decode(fence.character_id.as_bytes())
                    .map_err(debug)?,
                fence.character_lease_generation,
            )
            .map_err(debug)?;
            let peer_session = crate::foundation::GameSessionId::decode(&id(110)).map_err(debug)?;
            let peer = {
                let mut runtime = owner.runtime.lock().await;
                let slot = runtime.reserve_fresh_session(peer_session).map_err(debug)?;
                let peer = runtime.commit_fresh_session(slot).map_err(debug)?;
                runtime
                    .initialize_first_entry_position(peer)
                    .map_err(debug)?;
                for _ in 0..2 {
                    let from = runtime.read_actor_position(peer).map_err(debug)?;
                    let mut to = from.position();
                    to.x += 1;
                    runtime
                        .borrow_movement_position()
                        .commit_cardinal(from, to)
                        .map_err(debug)?;
                }
                runtime
                    .initialize_first_entry_position(deps.actor)
                    .map_err(debug)?;
                runtime
                    .bind_attacker_lease(deps.actor, session, lease)
                    .map_err(debug)?;
                let from = runtime.read_actor_position(deps.actor).map_err(debug)?;
                let mut to = from.position();
                to.x += 1;
                runtime
                    .borrow_movement_position()
                    .commit_cardinal(from, to)
                    .map_err(debug)?;
                peer
            };
            let door = {
                let door = owner.door.lock().await;
                WorldObjectTarget {
                    placement: door.placement_key().as_str().as_bytes().to_vec(),
                    expected_revision: door.revision(),
                }
            };
            let barrier =
                std::sync::Arc::new((tokio::sync::Notify::new(), tokio::sync::Notify::new()));
            let step = STEP_PREFLIGHT_BARRIER.scope(
                std::sync::Arc::clone(&barrier),
                owner.ordinary_paced_step(deps.actor, session, StepDirection::West, None, None),
            );
            tokio::time::timeout(std::time::Duration::from_secs(5), async {
            tokio::pin!(step);
            tokio::select! {
                () = barrier.0.notified() => {}
                result = &mut step => return Err(format!("STEP never detached: {result:?}").into()),
            }
            let used = owner.use_object(peer, UseCommand {
                game_session_id: peer_session, command_id: 1, item_fence: None,
            }, door).await;
            assert_eq!(used.disposition, UseDisposition::Committed);
            // Model the peer's movement projection reading the door state
            // without holding runtime just as STEP reacquires its owners.
            let doors = owner.door.lock().await;
            barrier.1.notify_one();
            let first_poll = std::future::poll_fn(|cx| {
                std::task::Poll::Ready(std::future::Future::poll(step.as_mut(), cx))
            }).await;
            drop(doors);
            let outcome = match first_poll {
                std::task::Poll::Ready(outcome) => outcome,
                std::task::Poll::Pending => step.await,
            };
            assert_eq!(outcome.0.disposition, StepDisposition::Moved);
            Ok::<_, Box<dyn std::error::Error>>(())
        }).await??;
            drop(owner);
            drop(authority);
            drop(seal);
            h.cleanup().await
        })
    })
}
