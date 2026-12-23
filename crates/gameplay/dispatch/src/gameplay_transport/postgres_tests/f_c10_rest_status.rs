//! C10 resting cadence and status through the composed gameplay transport.
use super::*;
use crate::foundation::ChannelContentPin;
use crate::map::boot::tests::{floor_items, floor_pins, teleport_bundle};
use oteryn_protocol_oteryn::{
    CommandStatus,
    rest_status::{CAPABILITY_REST_STATUS_V1, COMMAND_TYPE_REST_STATUS_QUERY, RestStatus},
};

#[path = "client_e2e/c10.rs"]
mod c10;

#[test]
fn malformed_rest_query_is_rejected_on_an_eligible_actor() -> TestResult {
    run_rest_cases(
        "malformed_rest_query_is_rejected_on_an_eligible_actor",
        &[
            RestCase {
                malformed: true,
                ..PREMIUM_INSIDE
            },
            PREMIUM_INSIDE,
        ],
    )
}

#[test]
fn resting_soul_requires_premium_and_the_rest_zone_and_respects_the_cap() -> TestResult {
    run_rest_cases(
        "resting_soul_requires_premium_and_the_rest_zone_and_respects_the_cap",
        &[
            RestCase {
                soul: Some(99),
                ..PREMIUM_INSIDE
            },
            RestCase {
                soul: Some(99),
                premium: false,
                ..PREMIUM_INSIDE
            },
            RestCase {
                soul: Some(99),
                inside: false,
                ..PREMIUM_INSIDE
            },
            RestCase {
                soul: Some(100),
                ..PREMIUM_INSIDE
            },
        ],
    )
}

#[derive(Clone, Copy, Debug)]
struct RestCase {
    client: bool,
    inside: bool,
    premium: bool,
    malformed: bool,
    soul: Option<u32>,
}

const PREMIUM_INSIDE: RestCase = RestCase {
    client: false,
    inside: true,
    premium: true,
    malformed: false,
    soul: None,
};

fn run_rest_cases(name: &'static str, cases: &'static [RestCase]) -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run_async(async move |admin| {
        let h = Harness::create_with_admission_seed(admin, "f_c10_status", false, false).await?;
        let result = exercise(&h, cases).await;
        h.cleanup().await?;
        result?;
        eprintln!("POSTGRES_CASE_COMPLETED {name}");
        Ok(())
    })
}

async fn exercise(h: &Harness, cases: &[RestCase]) -> TestResult {
    use crate::gameplay_transport::capabilities::SelectedCapabilities;
    prepare_current_session(h).await?;
    let seal = h.recovery.seal_current().map_err(debug)?;
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let world = crate::foundation::WorldId::decode(&id(42)).map_err(debug)?;
    let channel = crate::foundation::ChannelId::decode(&id(43)).map_err(debug)?;
    let room = crate::content::qualify_native_entry_room(world).map_err(debug)?;
    let (bytes, pins) = teleport_bundle();
    let map = crate::map::boot::boot(&bytes, &floor_pins(pins), world, channel, floor_items)
        .map_err(debug)?;
    let cells = map.movement_cells(room.movement_cells()).map_err(debug)?;
    for &case in cases {
        let start = if case.inside { (5, 1, 8) } else { (6, 1, 8) };
        let pin = ChannelContentPin::from_activation(
            world,
            1,
            room.compiled().server_digest(),
            room.compiled().client_digest(),
            map.frame_binding_digest(world),
            map.map_revision_digest(),
            start,
        );
        let deps = Dependencies::with_content(
            pin,
            room.clone(),
            crate::spell::cast::v1_spell_book().map_err(debug)?,
        )?;
        let mut owner = deps.owner(h, &authority);
        owner.movement_cells = (&cells).into();
        deps.initialize(&owner).await;
        let (actor, session) = (deps.actor, deps.admitted.game_session_id);
        let (current, _) = FreshAdmissionStore::from_root(h.root.clone())
            .current_session_at(session)
            .await?;
        let mut admitted = deps.admitted;
        admitted.item_fence = crate::gameplay_transport::item_fence_of(current);
        admitted.first_entry = crate::gameplay_transport::connection::FirstEntryOutcome::Positioned;
        admitted.continuity.selected_capabilities = SelectedCapabilities::select(
            crate::gameplay_transport::world_required_capabilities::offered_for_scope(
                true,
                owner.active_generation,
            ),
            &[CAPABILITY_REST_STATUS_V1],
        )
        .ok_or("rest status capability")?;
        assert!(
            admitted
                .continuity
                .selected_capabilities
                .contains(CAPABILITY_REST_STATUS_V1),
            "the bundle scope offers rest status"
        );
        {
            let mut runtime = deps.runtime.lock().await;
            runtime
                .bind_attacker_lease(actor, session, current.current_character_lease())
                .map_err(debug)?;
            runtime
                .initialize_first_entry_position(actor)
                .map_err(debug)?;
            let mut states = owner.states.spell_states.lock().await;
            let state = states
                .get_mut(&runtime, actor, session)
                .ok_or("live actor")?;
            state
                .apply_owner_premium_transition(case.premium, case.premium.then_some(u64::MAX))
                .map_err(debug)?;
            if let Some(soul) = case.soul {
                state
                    .restore_bed_rest([soul, 0, 0, 0], owner.owner_now().get())
                    .ok_or("initial soul")?;
            }
        }
        owner.states.resting_areas.install(session, actor, 7);
        if let Some(soul) = case.soul {
            // https://www.tibiawiki.com.br/wiki/Soul_Points gives the 120-second
            // unpromoted interval and 100-point cap. Prime the cadence just before
            // the grant so the transport tick samples the current tile and Premium.
            for _ in 0..119 {
                assert_eq!(
                    owner
                        .states
                        .resting_areas
                        .cadence(session, actor, true, true, 2520, 120),
                    (false, false)
                );
            }
            let tick =
                Box::pin(owner.tick_actor_vitals(actor, session, &admitted.continuity)).await;
            let expected = if case.inside && case.premium {
                (soul + 1).min(100)
            } else {
                soul
            };
            let runtime = deps.runtime.lock().await;
            let states = owner.states.spell_states.lock().await;
            let state = states
                .get(&runtime, actor, session)
                .ok_or("actor after cadence")?;
            assert_eq!(state.vitals().soul, expected, "{case:?}");
            if soul != expected {
                assert_eq!(tick.ok_or("published soul vitals")?.1.soul, expected);
            }
        }
        if case.client {
            c10::exercise(&owner, admitted).await?;
            let fence = super::death_ml_loss_composed_fixtures::current_fence(&owner, session).await?;
            assert!(owner.track_restored(
                session,
                actor,
                &crate::gameplay_transport::last_position::AdmissionPosition::FirstLogin,
                fence,
            ));
            assert_eq!(owner.write_due_last_positions(true).await, 0);
            let stored = h.root.read_character_last_position(&authority, &h.node, fence)
                .await.map_err(debug)?.ok_or("saved resting position")?;
            assert_eq!(stored.record.rest.ok_or("saved rest")?[0], 100);
            continue;
        }
        let payload: &[u8] = if case.malformed { &[1] } else { &[] };
        let command_id = admitted.continuity.next_command_id;
        let (status, bytes) = super::cyclopedia_fixtures::support::exchange(
            &owner,
            &mut admitted,
            command_id,
            COMMAND_TYPE_REST_STATUS_QUERY,
            payload,
        )
        .await?;
        if case.malformed {
            assert_eq!(status, CommandStatus::Rejected);
            assert!(bytes.is_empty());
        } else {
            assert_eq!(status, CommandStatus::Accepted);
            let rest = RestStatus::decode(&bytes).ok_or("rest status reply")?;
            assert_eq!(rest.inside_resting_area, case.inside);
            assert_eq!(
                (rest.stamina, rest.soul),
                (case.inside && case.premium, case.inside && case.premium)
            );
            assert_eq!(rest.streak, 7);
        }
    }
    Ok(())
}
