//! Races at the native House exit transaction and its runtime publication.
use super::house_transfer_fixtures::{
    RecoverySource, TRANSFER_TEST_HOUSE as HOUSE, initialize_transfer_source,
    prepare_owned_session, prepare_transfer_scene,
};
use super::*;
use crate::durability::CheckoutOutcome;
use crate::foundation::{CarrierError, LocalPosition, MovementLocalPosition};
use crate::gameplay_transport::HOLDER_TICKET_REGISTERED;
use crate::gameplay_transport::connection::FreshAdmissionAuthority;
use crate::gameplay_transport::house_transfer::{HOUSE_CHECKOUT_BARRIER, HouseCheckoutBarrier};
use std::future::{Future, poll_fn};
use std::pin::Pin;
use std::sync::Arc;
use std::task::Poll;

#[test]
fn house_exit_reserves_its_channel_tile_across_the_handoff() -> TestResult {
    scenario(Race::ChannelTile)
}

#[test]
fn house_handoff_publishes_both_clocks_in_the_custody_turn() -> TestResult {
    scenario(Race::Clocks)
}

/// The entry is durable before its views are carried. A holder that is busy for every one of
/// those later passes used to end the connection of a character that already moved.
#[test]
fn house_entry_waits_for_a_busy_holder_after_its_commit() -> TestResult {
    scenario(Race::BusyEntry)
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Race {
    ChannelTile,
    Clocks,
    BusyEntry,
}

fn scenario(race: Race) -> TestResult {
    super::kill_reward_e2e_fixtures::scenario_thread::run("house-handoff-publication", move || {
        run(async |admin| {
            let h = Harness::create_with_admission_seed(
                admin,
                "house_handoff_publication",
                true,
                false,
            )
            .await?;
            let result = exercise(&h, race).await;
            h.cleanup().await?;
            result
        })
    })
}

async fn exercise(h: &Harness, race: Race) -> TestResult {
    let evidence = RecoverySource::start(h).await?;
    prepare_owned_session(h).await?;
    let seal = h.recovery.seal_current().map_err(debug)?;
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let (content, cells, deps) = prepare_transfer_scene(h).await?;
    let mut owner = deps.owner(h, &authority);
    owner.active_generation = content.active();
    owner.movement_cells = (&cells).into();
    owner.evidence = &evidence.evidence;
    let source =
        initialize_transfer_source(h, &owner, &deps, cells.scope().generation_digest).await?;
    let mut body = vec![8, 1, 18, HOUSE.len() as u8];
    body.extend_from_slice(HOUSE.as_bytes());
    if race == Race::BusyEntry {
        return busy_entry(h, &owner, source, &body).await;
    }
    let (inside, reply) = tokio::time::timeout(
        Duration::from_secs(8),
        owner.house_transfer(source, source.continuity.next_command_id, &body),
    )
    .await?
    .into_result().map_err(|_| "House entry reply")?;
    let inside = inside.ok_or_else(|| format!("House entry refused: {reply:?}"))?;
    let actor = inside.runtime_actor.ok_or("resident")?;
    let exit = owner
        .runtime
        .lock()
        .await
        .house_actor_state(actor, inside.game_session_id)
        .map_err(debug)?
        .origin_position;
    body[1] = 2;

    let barrier = Arc::new(HouseCheckoutBarrier {
        publication: (race == Race::Clocks).then(Default::default),
        ..Default::default()
    });
    let mut transfer = std::pin::pin!(HOUSE_CHECKOUT_BARRIER.scope(
        barrier.clone(),
        owner.house_transfer(inside, inside.continuity.next_command_id, &body),
    ));
    wait_for(transfer.as_mut(), &barrier.ready).await?;

    if let Some((committed, publish)) = &barrier.publication {
        use crate::gameplay_transport::imbuement_clock::ImbuementClock;
        use crate::gameplay_transport::timed_item::ItemClock;
        let timed = &owner.states.timed_items;
        let source = inside.game_session_id;
        let item = id(91);
        let mut clocks = timed.sessions.lock().await;
        clocks.entry(source).or_default().items.insert(
            item,
            ItemClock {
                at_ms: 31,
                pending: None, ..Default::default() },
        );
        timed
            .imbuement_clocks()
            .insert(source, ImbuementClock::fixture(47));
        barrier.attempt.notify_one();
        wait_for(transfer.as_mut(), committed).await?;

        // Force the first publication poll to contend with the equipment map.
        // The sweep's lane/census must still see the old custody at this boundary.
        tokio::time::pause();
        publish.notify_one();
        let pending = poll_fn(|cx| Poll::Ready(transfer.as_mut().poll(cx).is_pending())).await;
        assert!(pending, "publication must wait for the busy equipment map");
        let lane = owner
            .spell_lane
            .try_acquire()
            .ok_or("sweep lane remains available")?;
        assert!(
            owner
                .runtime
                .try_lock()
                .map_err(debug)?
                .house_actor_state(actor, source)
                .is_ok(),
            "custody was published while the source clocks could still be pruned"
        );
        assert!(clocks.contains_key(&source));
        assert!(timed.imbuement_clocks().contains_key(&source));
        drop((lane, clocks));
        tokio::time::resume();

        let (outside, _) = tokio::time::timeout(Duration::from_secs(8), transfer)
            .await?
            .into_result().map_err(|_| "House exit reply")?;
        let destination = outside.ok_or("House exit")?.game_session_id;
        let clocks = timed.sessions.lock().await;
        assert_eq!(
            clocks
                .get(&destination)
                .and_then(|clock| clock.items.get(&item))
                .map(|clock| clock.at_ms),
            Some(31)
        );
        assert_eq!(
            timed
                .imbuement_clocks()
                .get(&destination)
                .map(ImbuementClock::sampled_at_ms),
            Some(47)
        );
        assert!(!clocks.contains_key(&source));
        assert!(!timed.imbuement_clocks().contains_key(&source));
    } else {
        // A Channel actor attempts the competing movement after the reservation
        // turn and before PostgreSQL can persist the exit position.
        tokio::time::pause();
        let lane = owner.spell_lane.try_acquire().ok_or("movement lane")?;
        let mut runtime = owner.runtime.try_lock().map_err(debug)?;
        let movement = MovementLocalPosition {
            x: exit.x,
            y: exit.y,
            floor: exit.floor,
        };
        let other_session = GameSessionId::decode(&id(90)).map_err(debug)?;
        let slot = runtime
            .reserve_fresh_session(other_session)
            .map_err(debug)?;
        let other = runtime.commit_fresh_session(slot).map_err(debug)?;
        let from = runtime
            .initialize_pinned_test_position(
                other,
                MovementLocalPosition {
                    x: exit.x.checked_sub(1).ok_or("fixture neighbor")?,
                    ..movement
                },
            )
            .map_err(debug)?;
        assert_eq!(
            runtime
                .borrow_movement_position()
                .commit_cardinal(from, movement),
            Err(CarrierError::PositionSnapshotMismatch),
            "another player entered the Channel tile reserved by the in-flight House exit",
        );
        drop((runtime, lane));
        tokio::time::resume();
        barrier.attempt.notify_one();
        let (outside, _) = tokio::time::timeout(Duration::from_secs(8), transfer)
            .await?
            .into_result().map_err(|_| "House exit reply")?;
        let outside = outside.ok_or("House exit")?;
        let runtime = owner.runtime.lock().await;
        let observed = runtime
            .read_actor_position(actor)
            .map_err(debug)?
            .position();
        assert_eq!(
            LocalPosition {
                x: observed.x,
                y: observed.y,
                floor: observed.floor
            },
            exit
        );
        assert_eq!(outside.runtime_actor, Some(actor));
        assert_eq!(runtime.read_actor_position(other).map_err(debug)?, from);
    }
    Ok(())
}

async fn busy_entry(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    source: AdmittedSession,
    body: &[u8],
) -> TestResult {
    let barrier = Arc::new(HouseCheckoutBarrier {
        publication: Some(Default::default()),
        ..Default::default()
    });
    let waiting = Arc::new(tokio::sync::Notify::new());
    let mut transfer = std::pin::pin!(HOLDER_TICKET_REGISTERED.scope(
        waiting.clone(),
        HOUSE_CHECKOUT_BARRIER.scope(
            barrier.clone(),
            owner.house_transfer(source, source.continuity.next_command_id, body),
        ),
    ));
    wait_for(transfer.as_mut(), &barrier.ready).await?;
    barrier.attempt.notify_one();
    let (committed, publish) = barrier.publication.as_ref().ok_or("publication")?;
    wait_for(transfer.as_mut(), committed).await?;

    // Take the holder again whenever it is free and return it once the entry waits for it.
    // Another owner does that: a returned holder is the waiting entry's turn first.
    let refusals = std::cell::Cell::new(0_u32);
    let contend = crate::durability::DurabilityRoot::with_holder_owner(async {
        let mut published = false;
        loop {
            let mut held = loop {
                match h.root.checkout_ready().checkout_outcome() {
                    CheckoutOutcome::Acquired(held) => break held,
                    CheckoutOutcome::Busy(_) => tokio::task::yield_now().await,
                    CheckoutOutcome::Failed(error) => return TestResult::<()>::Err(error.into()),
                }
            };
            if !std::mem::replace(&mut published, true) {
                publish.notify_one();
            }
            waiting.notified().await;
            refusals.set(refusals.get() + 1);
            held.return_to_pool_observed_until(
                std::time::Instant::now() + crate::durability::DB_PASS_DEADLINE,
            )
            .await;
        }
    });
    let (inside, reply) = tokio::select! {
        entered = tokio::time::timeout(Duration::from_secs(8), transfer) => entered?,
        ended = contend => return Err(format!("holder fixture ended: {ended:?}").into()),
    }
    .into_result()
    .map_err(|_| "the committed House entry lost its result")?;
    let inside = inside.ok_or_else(|| format!("House entry refused: {reply:?}"))?;
    assert!(refusals.get() > 0, "the entry never met the busy holder");
    let actor = inside.runtime_actor.ok_or("resident")?;
    owner
        .runtime
        .lock()
        .await
        .house_actor_state(actor, inside.game_session_id)
        .map_err(debug)?;
    Ok(())
}

async fn wait_for(mut transfer: Pin<&mut impl Future>, ready: &tokio::sync::Notify) -> TestResult {
    tokio::select! {
        _ = transfer.as_mut() => Err("handoff ended before its publication barrier".into()),
        result = tokio::time::timeout(Duration::from_secs(8), ready.notified()) => {
            result?;
            Ok(())
        }
    }
}
