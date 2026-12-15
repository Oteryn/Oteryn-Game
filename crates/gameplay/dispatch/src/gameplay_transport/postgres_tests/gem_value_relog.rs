//! #3644 F2: a new Character lease must reload exactly the value the gem owners committed.
use super::atelier_fixtures::fixture as atelier_fixture;
use super::fixture::{Harness, debug, id, run};
use super::{Dependencies, TestResult, prepare_current_session};
use crate::durability::character_wheel::WheelRuleset;
use crate::durability::fresh_admission::FreshAdmissionStore;
use crate::durability::npc_purchase::PurchaseOutcome;
use crate::foundation::{GameSessionState, WorldId};
use crate::gameplay_transport::atelier::AtelierWireReply;
use crate::gameplay_transport::capabilities::SelectedCapabilities;
use crate::gameplay_transport::connection::{
    AdmittedSession, ControllerBinding, FirstEntryOutcome, FreshAdmissionAuthority, LogoutReply,
    SessionContinuity,
};
use crate::gameplay_transport::last_position::AdmissionPosition;
use crate::gameplay_transport::spell_premium_coordinator::{
    SpellPremiumCoordinator, purchase_fixture,
};
use crate::gameplay_transport::wheel_allocation::WheelAllocationReply;
use crate::gameplay_transport::{ComposedFreshAdmission, item_fence_of};
use oteryn_gameplay_progression::atelier::GemQuality;
use oteryn_gameplay_progression::atelier::vessels::{GemVessels, NO_GEM_VESSELS};
use oteryn_gameplay_progression::wheel_gem_data::WheelGemData;
use oteryn_protocol_oteryn::{atelier, logout::LogoutResult, wheel};
use std::sync::Arc;

const BASIC_FRAGMENT: &str = "oteryn:item.tibia.i46625";

#[test]
fn gem_dismantle_relog_grants_fragments_once() -> TestResult {
    gem_value_relog(false)
}

#[test]
fn wheel_gem_socket_and_unsocket_relog_preserve_one_copy() -> TestResult {
    gem_value_relog(true)
}

fn gem_value_relog(socket_cycle: bool) -> TestResult {
    if crate::bestiary_postgres_harness::configured_admin().is_none() {
        return Ok(());
    }
    std::thread::Builder::new()
        .stack_size(256 << 20)
        .spawn(move || scenario(socket_cycle).map_err(|error| error.to_string()))?
        .join()
        .map_err(|_| "gem value relog thread panicked")??;
    Ok(())
}

fn scenario(socket_cycle: bool) -> TestResult {
    run(async |admin| {
        let h = Harness::create_with_admission_seed(admin, "gem_value_relog", true, false).await?;
        let admission = prepare_current_session(&h).await?;
        let seal = h.recovery.seal_current().map_err(debug)?;
        let authority = h
            .root
            .open_character_authority(&seal)
            .await
            .map_err(debug)?;
        let (generation, pin) =
            super::death_ml_loss_composed_fixtures::production_generation_with_pin(
                WorldId::decode(&id(42)).map_err(debug)?,
                "content-1",
            )?;
        super::tutorial_vitals_fixture::publish_native_activation(&h, &pin).await?;
        let room = pin.qualified_room().clone();
        let deps = Dependencies::with_content(
            pin.into_channel_parts().0,
            room,
            crate::spell::cast::v1_spell_book().map_err(debug)?,
        )?;
        let (consumer, clock, activation, _) = purchase_fixture::current(id(40));
        h.root
            .latch_premium_activation(
                &activation.activation_id,
                activation.switch_over_us,
                activation.switch_over_us + 60_000_000,
            )
            .await
            .map_err(debug)?;
        let premium = SpellPremiumCoordinator::new(
            consumer,
            Some(clock),
            Some(activation),
            Some(h.root.clone()),
        );
        let data = WheelGemData::embedded().map_err(debug)?;
        let mut owner = deps.owner(&h, &authority);
        owner.active_generation = generation.active();
        owner.wheel_ruleset = Some(Arc::new(
            WheelRuleset::from_catalogue(data.revision(), data.wheel()).map_err(debug)?,
        ));
        owner.premium_coordinator = Some(&premium);

        let mut admitted = deps.admitted;
        let session = admitted.game_session_id;
        owner.admit_premium(id(40), session);
        atelier_fixture::eligible(&h.pool).await?;
        let purchase = atelier_fixture::prepare(&h).await?;
        let fence = owner
            .current_quest_fence(session)
            .await
            .map_err(debug)?
            .ok_or("initial gameplay fence")?;
        let outcome = owner
            .revision_sequencer
            .acquire(fence.character_id)
            .await
            .commit_npc_purchase(&h.root, &authority, &h.node, fence, purchase, &premium)
            .await
            .map_err(debug)?;
        assert!(
            matches!(outcome, PurchaseOutcome::Committed(_)),
            "{outcome:?}"
        );
        if socket_cycle {
            atelier_fixture::higher_level(&h).await?;
        }
        super::tutorial_vitals_fixture::native_asset_revisions(
            &h,
            generation.active().ok_or("active native generation")?,
        )
        .await?;
        super::tutorial_vitals_fixture::admit(&owner, &deps, &admission).await?;
        owner.admit_wheel_session(session).await;
        let positioned = owner
            .current_quest_fence(session)
            .await
            .map_err(debug)?
            .ok_or("positioned gameplay fence")?;
        assert!(owner.track_restored(
            session,
            deps.actor,
            &AdmissionPosition::FirstLogin,
            positioned,
        ));
        admitted.first_entry = FirstEntryOutcome::Positioned;
        admitted.item_fence = Some(positioned.item_fence());
        admitted.continuity.selected_capabilities = SelectedCapabilities::select(
            owner.offered_capabilities(),
            &[wheel::CAPABILITY_WHEEL_ALLOCATION_V1],
        )
        .ok_or("Wheel capability")?;

        let initial = atelier_reply(&owner, admitted, None).await?;
        assert!(!initial.refused);
        let gem = initial
            .gems
            .iter()
            .find(|gem| gem.quality == 1 && !gem.locked && !gem.vessel)
            .ok_or("initial loose Regular gem")?
            .id;
        if socket_cycle {
            wheel_cycle(&h, &owner, &deps, admitted, gem, &data).await?;
            eprintln!("WHEEL_GEM_VALUE_RELOG POSTGRES_CASE_COMPLETED");
        } else {
            dismantle(&h, &owner, &deps, admitted, gem, initial.revision).await?;
            eprintln!("GEM_DISMANTLE_VALUE_RELOG POSTGRES_CASE_COMPLETED");
        }
        drop(owner);
        drop(authority);
        drop(seal);
        h.cleanup().await
    })
}

async fn atelier_reply(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
    request: Option<&atelier::MutateRequest>,
) -> TestResult<atelier::AtelierReply> {
    let (kind, bytes) = if let Some(request) = request {
        (
            atelier::COMMAND_TYPE_ATELIER_MUTATE,
            atelier::encode_mutate(request).map_err(debug)?,
        )
    } else {
        (atelier::COMMAND_TYPE_ATELIER_QUERY, atelier::encode_query())
    };
    match owner.atelier_wire(admitted, kind, &bytes).await {
        AtelierWireReply::Payload(reply) => atelier::decode_reply(&reply).map_err(debug),
        reply => Err(format!("Atelier command {kind}: {reply:?}").into()),
    }
}

#[derive(Debug, PartialEq, Eq)]
struct Totals {
    inventory: usize,
    slots: usize,
    fragments: i64,
    dismantles: i64,
    wheel_changes: i64,
    character_revision: String,
}

async fn totals(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
    gem: [u8; 16],
) -> TestResult<Totals> {
    let state = atelier_reply(owner, admitted, None).await?;
    assert!(!state.refused);
    let inventory = state
        .gems
        .iter()
        .filter(|entry| entry.id == gem && !entry.vessel)
        .count();
    let (vessels, stored_gem, fragments, carried, dismantles, wheel_changes, character_revision): (
        Option<sqlx::types::Json<GemVessels>>,
        bool,
        i64,
        i64,
        i64,
        i64,
        String,
    ) = sqlx::query_as(
        "SELECT (SELECT vessels FROM game_character_wheel_vessels WHERE character_id=$1::uuid), \
         (SELECT state_json->'gems' ? $3 FROM game_character_atelier_state WHERE character_id=$1::uuid), \
         (SELECT coalesce(sum(quantity),0)::bigint FROM game_item_instances \
          WHERE lifecycle=1 AND definition_production_key=$2), \
         (SELECT coalesce(sum(i.quantity),0)::bigint FROM game_item_container_entries e \
          JOIN game_item_instances i USING (item_instance_id) WHERE e.character_id=$1::uuid \
          AND i.lifecycle=1 AND i.definition_production_key=$2), \
         (SELECT count(*) FROM game_atelier_item_records WHERE character_id=$1::uuid AND cause='DISMANTLE'), \
         (SELECT count(*) FROM game_character_wheel_receipts WHERE character_id=$1::uuid), \
         character_revision::text FROM game_character_roots WHERE character_id=$1::uuid",
    )
    .bind(crate::gameplay_transport::canonical_uuid(&id(41)))
    .bind(BASIC_FRAGMENT)
    .bind(u128::from_be_bytes(gem).to_string())
    .fetch_one(&h.pool)
    .await?;
    let slots = vessels
        .map_or(NO_GEM_VESSELS, |v| v.0)
        .iter()
        .filter(|slot| **slot == Some(gem))
        .count();
    assert_eq!(
        state
            .gems
            .iter()
            .filter(|entry| entry.id == gem && entry.vessel)
            .count(),
        slots,
        "the session's socketed gem must match the durable Wheel slots",
    );
    assert_eq!(
        inventory + slots,
        usize::from(stored_gem),
        "the Atelier gem must have exactly one location while it exists",
    );
    assert_eq!(
        carried, fragments,
        "all live fragments belong to the fixture backpack"
    );
    Ok(Totals {
        inventory,
        slots,
        fragments,
        dismantles,
        wheel_changes,
        character_revision,
    })
}

async fn relog_with_totals(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    deps: &Dependencies,
    admitted: &mut AdmittedSession,
    gem: [u8; 16],
) -> TestResult<Totals> {
    let store = FreshAdmissionStore::from_root(h.root.clone());
    let previous = store.current_session(admitted.game_session_id).await?;
    assert_eq!(
        owner.logout_session(*admitted).await,
        LogoutReply::Result(LogoutResult::Accepted)
    );
    assert_eq!(
        store
            .current_session(admitted.game_session_id)
            .await?
            .session_state(),
        GameSessionState::Terminal
    );
    let old_fence = admitted.item_fence.ok_or("previous item fence")?;
    // The first fixture refreshes the admission publications. The second picks
    // up their current revisions and uses a distinct signed nonce.
    let current = if admitted.game_session_id == deps.admitted.game_session_id {
        let successor = super::full_world_support::relogin(h).await?;
        store.current_session(successor).await?
    } else {
        super::activity_departed_fixtures::fresh_after_release(
            h,
            old_fence.character_id,
            old_fence.runtime_scope,
        )
        .await?
    };
    let fence = item_fence_of(current).ok_or("fresh item fence")?;
    let session = fence.game_session_id;
    assert_ne!(session, admitted.game_session_id);
    assert_eq!(fence.character_id, old_fence.character_id);
    assert_eq!(
        fence.character_lease_generation,
        previous.current_character_lease().generation() + 1
    );

    let gameplay = owner
        .current_quest_fence(session)
        .await
        .map_err(debug)?
        .ok_or("fresh gameplay fence")?;
    let position = owner
        .read_admission_position(gameplay)
        .await
        .map_err(debug)?;
    assert!(matches!(position, AdmissionPosition::Stored(_)));
    let actor = {
        let mut runtime = owner.runtime.lock().await;
        let reservation = runtime.reserve_fresh_session(session).map_err(debug)?;
        let actor = runtime.commit_fresh_session(reservation).map_err(debug)?;
        runtime
            .bind_attacker_lease(actor, session, current.current_character_lease())
            .map_err(debug)?;
        owner
            .initialize_admitted_position(&mut runtime, actor, session, &position)
            .await
            .map_err(debug)?;
        actor
    };
    assert!(owner.track_restored(session, actor, &position, gameplay));
    *admitted = AdmittedSession {
        game_session_id: session,
        runtime_actor: Some(actor),
        controller: Some(ControllerBinding {
            transport: current.current_transport().ok_or("fresh transport")?,
            account_id: id(40),
        }),
        item_fence: Some(fence),
        continuity: SessionContinuity {
            selected_capabilities: admitted.continuity.selected_capabilities,
            ..SessionContinuity::FRESH
        },
        ..*admitted
    };
    deps.initialize_player(owner, actor, session).await;
    owner.admit_loop_training(admitted).await;
    assert_eq!(admitted.first_entry, FirstEntryOutcome::Positioned);
    owner.admit_premium(id(40), session);
    owner.admit_quest_session(admitted).await;
    totals(h, owner, *admitted, gem).await
}

async fn dismantle(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    deps: &Dependencies,
    mut admitted: AdmittedSession,
    gem: [u8; 16],
    revision: u64,
) -> TestResult {
    let before = totals(h, owner, admitted, gem).await?;
    assert_eq!((before.inventory, before.slots), (1, 0));
    let request = atelier::MutateRequest {
        occurrence: id(170),
        expected_revision: revision,
        mutation: atelier::Mutation::Dismantle { gem },
    };
    let committed = atelier_reply(owner, admitted, Some(&request)).await?;
    assert!(!committed.refused);
    assert_eq!(committed.revision, revision + 1);
    let granted: i64 = sqlx::query_scalar(
        "SELECT sum((entry->>'count')::bigint)::bigint FROM game_atelier_item_records, \
         jsonb_array_elements(outputs) AS entry WHERE occurrence=encode($1,'hex')::uuid",
    )
    .bind(request.occurrence.as_slice())
    .fetch_one(&h.pool)
    .await?;
    let (min, max) = GemQuality::Regular.revealed_fragment_yield();
    assert!((i64::from(min)..=i64::from(max)).contains(&granted));

    let after = totals(h, owner, admitted, gem).await?;
    assert_eq!((after.inventory, after.slots), (0, 0));
    assert_eq!(after.fragments, before.fragments + granted);
    assert_eq!(after.dismantles, before.dismantles + 1);
    let relogged = relog_with_totals(h, owner, deps, &mut admitted, gem).await?;
    assert_eq!((relogged.inventory, relogged.slots), (0, 0));
    assert_eq!(relogged.fragments, after.fragments);
    assert_eq!(relogged.dismantles, after.dismantles);
    // A retransmission keeps its receipt. A new occurrence targeting the spent gem
    // must be refused even with the current revision and a fresh session's action window.
    assert_eq!(
        atelier_reply(owner, admitted, Some(&request)).await?,
        committed
    );
    assert_eq!(totals(h, owner, admitted, gem).await?, relogged);
    let retry = atelier::MutateRequest {
        occurrence: id(171),
        expected_revision: committed.revision,
        ..request
    };
    assert!(atelier_reply(owner, admitted, Some(&retry)).await?.refused);
    assert_eq!(totals(h, owner, admitted, gem).await?, relogged);
    Ok(())
}

async fn wheel_cycle(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    deps: &Dependencies,
    mut admitted: AdmittedSession,
    gem: [u8; 16],
    data: &WheelGemData,
) -> TestResult {
    let before = totals(h, owner, admitted, gem).await?;
    assert_eq!((before.inventory, before.slots), (1, 0));
    let mut points = [0; 36];
    for (slot, rule) in points.iter_mut().zip(
        data.wheel()["topology"]
            .as_array()
            .ok_or("Wheel topology")?,
    ) {
        if rule["domain"] == "green" {
            *slot = u16::try_from(rule["capacity"].as_u64().ok_or("Wheel slot capacity")?)?;
        }
    }
    let socket = wheel::WheelAllocationRequest {
        action: 1,
        occurrence: id(172),
        expected_revision: 0,
        points,
        vessels: Some([Some(gem), None, None, None]),
    };
    wheel_change(owner, admitted, &socket, 1, socket.vessels).await?;
    let socketed = relog_with_totals(h, owner, deps, &mut admitted, gem).await?;
    assert_eq!((socketed.inventory, socketed.slots), (0, 1));
    assert_eq!(socketed.wheel_changes, before.wheel_changes + 1);
    wheel_change(owner, admitted, &socket, 1, socket.vessels).await?;
    assert_eq!(totals(h, owner, admitted, gem).await?, socketed);

    let unsocket = wheel::WheelAllocationRequest {
        occurrence: id(173),
        expected_revision: 1,
        vessels: Some([None; 4]),
        ..socket.clone()
    };
    wheel_change(owner, admitted, &unsocket, 2, unsocket.vessels).await?;
    let unsocketed = relog_with_totals(h, owner, deps, &mut admitted, gem).await?;
    assert_eq!((unsocketed.inventory, unsocketed.slots), (1, 0));
    assert_eq!(unsocketed.wheel_changes, socketed.wheel_changes + 1);
    assert_eq!(unsocketed.fragments, before.fragments);
    for replay in [&unsocket, &socket] {
        wheel_change(owner, admitted, replay, 2, unsocket.vessels).await?;
        assert_eq!(totals(h, owner, admitted, gem).await?, unsocketed);
    }
    Ok(())
}

async fn wheel_change(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
    request: &wheel::WheelAllocationRequest,
    revision: u64,
    vessels: Option<wheel::WheelVessels>,
) -> TestResult {
    let payload = wheel::encode_wheel_request(request).map_err(debug)?;
    match owner
        .wheel_allocation_wire(admitted, wheel::COMMAND_TYPE_WHEEL_ALLOCATION, &payload)
        .await
    {
        WheelAllocationReply::Payload(reply) => {
            let reply = wheel::decode_wheel_reply(&reply).map_err(debug)?;
            assert_eq!(
                reply,
                wheel::WheelAllocationReply {
                    refused: false,
                    revision,
                    points: request.points,
                    vessels,
                }
            );
            Ok(())
        }
        reply => Err(format!("Wheel change: {reply:?}").into()),
    }
}
