//! Synthetic citizenship tile and two temples through the real bundle loader.
use oteryn_gameplay_combat::ability::creature_bite::CreatureBiteVitals;
use super::character_home_town_fixtures::{towns};

use super::fixture::{Harness, debug, fence, id, run};
use super::{Dependencies, TestResult, prepare_current_session, reset};

use crate::foundation::{CharacterLease, MovementLocalPosition};
use oteryn_protocol_oteryn::world_spatial::StepDirection;

#[path = "client_e2e/w23.rs"]
mod client_e2e;

#[test]
fn citizen_tile_persists_town_death_uses_temple_and_reconnect_keeps_it() -> TestResult {
    on_large_stack(None)
}

#[test]
fn p20_login_path_moves_an_ended_premium_area_citizen_to_the_thais_temple() -> TestResult {
    on_large_stack(Some(PremiumEntry::Stored))
}

/// STEP acknowledges the portal tile before its pending publication commits the teleport.
async fn settle_portal_step(
    owner: &crate::gameplay_transport::ComposedFreshAdmission<'_, '_, '_>,
    actor: crate::foundation::ExactActorRef,
    session: crate::foundation::GameSessionId,
) -> TestResult<MovementLocalPosition> {
    let deadline = tokio::time::Instant::now() + crate::durability::ROOT_RECOVERY_WINDOW;
    assert!(
        crate::gameplay_transport::within_operation(
            deadline,
            owner.settle_step_publications(actor, session),
        )
        .await?,
        "portal step publication must settle"
    );
    Ok(owner
        .runtime
        .lock()
        .await
        .read_actor_position(actor)
        .map_err(debug)?
        .position())
}

#[derive(Clone, Copy)]
enum PremiumEntry {
    Stored,
    Respawn,
    BlackSkullRespawn,
    Arrival,
    StoreTeleport,
}

#[test]
fn p20_ended_premium_consumes_pending_respawn_with_relocation() -> TestResult {
    on_large_stack(Some(PremiumEntry::Respawn))
}

#[test]
fn black_skull_premium_relocation_keeps_respawn_vitals() -> TestResult {
    let Ok(admin) = std::env::var("OTERYN_TEST_POSTGRES_ADMIN_URL") else {
        return Ok(());
    };
    drop(admin);
    on_large_stack(Some(PremiumEntry::BlackSkullRespawn))
}

#[test]
fn store_temple_teleport_enters_the_next_login_at_the_home_temple_once() -> TestResult {
    let Ok(admin) = std::env::var("OTERYN_TEST_POSTGRES_ADMIN_URL") else {
        return Ok(());
    };
    drop(admin);
    on_large_stack(Some(PremiumEntry::StoreTeleport))
}

#[test]
fn p20_ended_premium_consumes_pending_arrival_with_relocation() -> TestResult {
    on_large_stack(Some(PremiumEntry::Arrival))
}

fn on_large_stack(p20: Option<PremiumEntry>) -> TestResult {
    std::thread::Builder::new()
        .stack_size(256 << 20)
        .spawn(move || scenario(p20, false).map_err(|error| error.to_string()))?
        .join()
        .map_err(|_| "home town PostgreSQL thread panicked")??;
    Ok(())
}

fn scenario(p20: Option<PremiumEntry>, client: bool) -> TestResult {
    run(async |admin| {
        reset();
        let h = Harness::create_with_admission_seed(admin, "citizen_temple", false, false).await?;
        let request = prepare_current_session(&h).await?;
        let seal = h.recovery.seal_current().map_err(debug)?;
        let authority = h
            .root
            .open_character_authority(&seal)
            .await
            .map_err(debug)?;
        let scope = fence(1)?.runtime_scope;
        super::full_world_support::publish_pvp_field_policy(&h, scope).await?;
        let world_id = scope.world_id();
        let (controller, pin) = super::death_ml_loss_composed_fixtures::production_generation_with_source(
            world_id,
            "content-1",
            None,
        )?;
        let active = controller.active().ok_or("active generation")?;
        let bundle = world(world_id, client)?;
        let cells = bundle
            .movement_cells(pin.qualified_room().movement_cells())
            .map_err(debug)?;
        let room = pin
            .qualified_room()
            .bundle_view(
                cells.clone(),
                bundle.frame_binding_digest(world_id),
                bundle.map_revision_digest(),
                crate::content::NativeEntryStart {
                    x: 2,
                    y: 11,
                    floor: 7,
                },
            )
            .ok_or("bundle room")?;
        let channel_pin = crate::foundation::ChannelContentPin::from_activation(
            world_id,
            1,
            pin.identity().server_artifact_digest(),
            pin.identity().client_artifact_digest(),
            room.frame_binding().digest(),
            room.map_revision_digest(),
            (2, 11, 7),
        );
        if p20.is_some() {
            // Real first entry independently verifies this activation before P20 placement.
            sqlx::query("INSERT INTO game_control_scope_grants VALUES(session_user,encode($1,'hex')::uuid,encode($2,'hex')::uuid,4)")
                .bind(id(42).as_slice()).bind(id(43).as_slice()).execute(&h.pool).await?;
            sqlx::query("SELECT game_content_record_activation(encode($1,'hex')::uuid,encode($2,'hex')::uuid,1,NULL,$3,$4,$5)")
                .bind(id(42).as_slice()).bind(id(43).as_slice())
                .bind(channel_pin.server_artifact_digest().as_slice())
                .bind(channel_pin.client_artifact_digest().as_slice())
                .bind(channel_pin.frame_binding_digest().as_slice()).execute(&h.pool).await?;
        }
        let mut deps = Dependencies::with_content(
            channel_pin,
            room,
            active
                .native_gameplay()
                .ok_or("native")?
                .spell_book()
                .clone(),
        )?;
        deps.combat_room = Some(deps.room.clone());
        let (consumer, coordinator) = premium_reads(&h);
        let mut owner = deps.owner(&h, &authority);
        owner.active_generation = Some(active);
        owner.movement_cells = (&cells).into();
        let actor = deps.actor;
        let session = deps.admitted.game_session_id;
        let mut admitted = deps.admitted;
        owner.admit_progression_session(&mut admitted).await;
        assert!(owner.progression_binding(session).is_some());
        {
            let mut runtime = deps.runtime.lock().await;
            runtime
                .initialize_first_entry_position(actor)
                .map_err(debug)?;
        }
        assert_eq!(owner.home_town(session, Some((actor, 8))).await, None);
        {
            let mut runtime = deps.runtime.lock().await;
            runtime
                .bind_attacker_lease(
                    actor,
                    session,
                    CharacterLease::new(
                        crate::foundation::CharacterId::decode(&id(41)).map_err(debug)?,
                        2,
                    )
                    .map_err(debug)?,
                )
                .map_err(debug)?;
        }
        deps.initialize(&owner).await;
        assert_eq!(owner.home_town(session, None).await, Some(8));
        assert_eq!(
            revisions(&h).await?,
            (1, 1),
            "materializing the default is not a semantic change"
        );
        if client {
            let current = super::death_ml_loss_composed_fixtures::current_fence(&owner, session).await?;
            admitted.item_fence = Some(current.item_fence());
            admitted.first_entry = crate::gameplay_transport::connection::FirstEntryOutcome::Positioned;
            let result = client_e2e::exercise(&h, &owner, admitted).await;
            drop(owner);
            drop(authority);
            drop(seal);
            h.cleanup().await?;
            return result;
        }
        let (outcome, _) = owner
            .ordinary_paced_step(actor, session, StepDirection::East, None, None)
            .await;
        assert!(outcome.moved_to.is_some(), "citizen step: {outcome:?}");
        assert_eq!(settle_portal_step(&owner, actor, session).await?.x, 8);
        let stored: i32 = sqlx::query_scalar("SELECT town_id FROM game_character_home_towns WHERE character_id=encode($1,'hex')::uuid").bind(id(41).as_slice()).fetch_one(&h.pool).await?;
        assert_eq!(stored, 6);
        assert_eq!(
            revisions(&h).await?,
            (2, 2),
            "citizenship advances the root and progression revision together"
        );
        assert_eq!(owner.home_town(session, Some((actor, 6))).await, Some(6));
        assert_eq!(
            revisions(&h).await?,
            (2, 2),
            "the same citizenship is idempotent"
        );
        let receipts: i64 = sqlx::query_scalar(
            "SELECT count(*) FROM game_character_home_town_receipts WHERE character_id=encode($1,'hex')::uuid",
        ).bind(id(41).as_slice()).fetch_one(&h.pool).await?;
        assert_eq!(receipts, 1, "one receipt for the actual town change");
        // A legal citizenship receipt must also pass the full boot authority check.
        drop(
            h.root
                .open_character_authority(&seal)
                .await
                .map_err(debug)?,
        );
        if let Some(PremiumEntry::StoreTeleport) = p20 {
            store_teleport(&h, &owner, session, (&deps, &request)).await?;
            drop(owner);
            drop(authority);
            drop(seal);
            return h.cleanup().await;
        }
        if let Some(entry) = p20 {
            premium_ended(
                &h,
                &mut owner,
                (&consumer, &coordinator),
                actor,
                session,
                (&deps, &request, entry),
            )
            .await?;
            drop(owner);
            drop(authority);
            drop(seal);
            return h.cleanup().await;
        }
        assert!(sqlx::query(
            "UPDATE game_character_home_towns SET town_id=8 WHERE character_id=encode($1,'hex')::uuid",
        ).bind(id(41).as_slice()).execute(&h.pool).await.is_err(), "town writes require their receipt");
        assert!(sqlx::query(
            "UPDATE game_character_home_town_receipts SET town_after=8 WHERE character_id=encode($1,'hex')::uuid",
        ).bind(id(41).as_slice()).execute(&h.pool).await.is_err(), "receipts are immutable");
        let temple = MovementLocalPosition {
            x: 8,
            y: 11,
            floor: 7,
        };
        assert_eq!(owner.home_temple(session).await, Some(temple));
        let facts = &owner.bundle_map().ok_or("Adventurers' Guild map")?.facts;
        let cursor = facts
            .movement_effects_since(0)
            .last()
            .map_or(0, |event| event.0);
        let (outcome, _) = owner
            .ordinary_paced_step(actor, session, StepDirection::East, None, None)
            .await;
        assert!(outcome.moved_to.is_some(), "Adventurers' Guild portal step");
        assert_eq!(
            settle_portal_step(&owner, actor, session).await?.x,
            8,
            "AID 4253 returns to the citizen temple"
        );
        assert_eq!(
            deps.runtime
                .lock()
                .await
                .read_actor_position(actor)
                .map_err(debug)?
                .position(),
            temple
        );
        let effects: Vec<_> = facts
            .movement_effects_since(cursor)
            .into_iter()
            .map(|(_, at, effect)| (at.x, at.y, at.floor, effect))
            .collect();
        assert_eq!(effects, [(9, 11, -7, 11), (8, 11, -7, 11)]);
        assert_eq!(
            revisions(&h).await?,
            (2, 2),
            "the portal preserves citizenship"
        );
        eprintln!("W12_CHAROS_PORTAL_POSTGRES_EXECUTED: AID 4253 returns to the stored hometown");
        let channel = owner.channel_id;
        owner.channel_id = crate::foundation::ChannelId::decode(&id(44)).map_err(debug)?;
        assert_eq!(owner.home_town(session, Some((actor, 8))).await, None);
        owner.channel_id = channel;
        // A stale generation cannot overwrite citizenship.
        let mut stale = fence(2)?;
        stale.character_lease_generation = 1;
        assert!(
            h.root
                .character_home_town(&authority, &h.node, stale, 8, Some(8), None)
                .await
                .is_err()
        );
        let death = {
            let mut runtime = deps.runtime.lock().await;
            runtime
                .place_respawned_player(actor, session, MovementLocalPosition { x: 9, ..temple })
                .map_err(debug)?;
            let mut states = owner.states.spell_states.lock().await;
            states
                .apply_creature_damage(
                    &mut runtime,
                    actor,
                    session,
                    100_000,
                    crate::foundation::owner_timer::SemanticTimeMicros::from_micros(
                        owner.owner_now().get(),
                    ),
                )
                .ok_or("damage")?;
            states
                .player_death(&runtime, actor, session)
                .ok_or("death")?
        };
        owner
            .respawn_after_death(actor, session, death)
            .await
            .ok_or("temple respawn")?;
        assert_eq!(
            deps.runtime
                .lock()
                .await
                .read_actor_position(actor)
                .map_err(debug)?
                .position(),
            temple
        );
        // Reconcile a new authority before reconnect: the native citizenship and death
        // receipts must both explain the retained global Character revision.
        drop(owner);
        drop(authority);
        let authority = h
            .root
            .open_character_authority(&seal)
            .await
            .map_err(debug)?;
        let mut reconnected = deps.owner(&h, &authority);
        reconnected.active_generation = Some(active);
        reconnected.movement_cells = (&cells).into();
        assert_eq!(reconnected.home_temple(session).await, Some(temple));
        let mut current = fence(3)?;
        current.character_lease_generation = 2;
        let saved = h
            .root
            .read_character_last_position(&authority, &h.node, current)
            .await
            .map_err(debug)?
            .ok_or("respawn saved position")?;
        assert_eq!(saved.record.cell.x, 8);
        assert_eq!(saved.record.cell.y, 11);
        assert_eq!(saved.record.cell.floor, 7);
        eprintln!(
            "C20d-W23_POSTGRES_EXECUTED: citizenship, temple death respawn, reconnect reload; PostgreSQL 18.6; migration 0534"
        );
        drop(reconnected);
        drop(authority);
        drop(seal);
        h.cleanup().await
    })
}

const P20_NOW: i64 = 1_790_812_800_000_000;

struct P20Clock(std::sync::Mutex<Option<crate::premium::TrustedNow>>);
impl crate::gameplay_transport::spell_premium_coordinator::clock_registration::Registered
    for P20Clock
{
}
impl crate::gameplay_transport::spell_premium_coordinator::RegisteredPremiumClock for P20Clock {
    fn read_current_window(&self) -> Option<crate::premium::TrustedNow> {
        *self.0.lock().expect("clock")
    }
}

/// P20: delivered Premium reads with a trusted clock and the durable latch.
fn premium_reads(
    h: &Harness,
) -> (
    std::sync::Arc<crate::premium::PremiumConsumer>,
    crate::gameplay_transport::spell_premium_coordinator::SpellPremiumCoordinator,
) {
    use crate::gameplay_transport::spell_premium_coordinator::{
        PremiumActivation, SpellPremiumCoordinator,
    };
    let consumer = std::sync::Arc::new(crate::premium::PremiumConsumer::default());
    let coordinator = SpellPremiumCoordinator::new(
        consumer.clone(),
        Some(std::sync::Arc::new(P20Clock(std::sync::Mutex::new(
            crate::premium::TrustedNow::new(P20_NOW, 1_000_000),
        )))),
        Some(PremiumActivation {
            activation_id: "p20-test".to_owned(),
            switch_over_us: P20_NOW - 60_000_000,
        }),
        Some(h.root.clone()),
    );
    (consumer, coordinator)
}

/// A settled Store purchase moves the next login to the home temple and is then gone.
async fn store_teleport(
    h: &Harness,
    owner: &crate::gameplay_transport::ComposedFreshAdmission<'_, '_, '_>,
    session: crate::foundation::GameSessionId,
    (deps, request): (
        &Dependencies,
        &crate::foundation::fresh_admission_durability::FreshAdmissionCommitRequestV1,
    ),
) -> TestResult {
    let cell = |x| MovementLocalPosition { x, y: 11, floor: 7 };
    let save = async |x| -> TestResult {
        let saved = {
            let runtime = owner.runtime.lock().await;
            owner.placed_record(&runtime, cell(x))
        };
        let fence = owner
            .current_quest_fence(session)
            .await
            .map_err(debug)?
            .ok_or("fence")?;
        assert_eq!(
            owner
                .root
                .write_character_last_position(
                    owner.character,
                    owner.holder,
                    fence,
                    saved.write_sequence,
                    saved.record
                )
                .await?,
            crate::durability::character_last_position::LastPositionWrite::Written
        );
        Ok(())
    };
    let town = owner.home_town(session, None).await;
    let temple = owner.home_temple(session).await.ok_or("home temple")?;
    assert_ne!(temple, cell(14));
    // Only the settled row matters here; the purchase itself is proven with the Store services.
    let bought = async |purchase, operation| -> TestResult {
        let mut seed = h.pool.begin().await?;
        sqlx::raw_sql("SET LOCAL session_replication_role=replica")
            .execute(&mut *seed)
            .await?;
        sqlx::query(
            "INSERT INTO game_store_service_purchases(purchase_id,account_id,world_id,character_id,kind,amount,blessing_keys,operation_id)
         SELECT encode($1,'hex')::uuid,account_id,world_id,character_id,'TEMPLE_TELEPORT',1,'{}',encode($2,'hex')::uuid
         FROM game_character_roots WHERE character_id=encode($3,'hex')::uuid",
        )
        .bind(id(purchase).as_slice())
        .bind(id(operation).as_slice())
        .bind(id(41).as_slice())
        .execute(&mut *seed)
        .await?;
        Ok(seed.commit().await?)
    };
    let uses = async || -> TestResult<i64> {
        Ok(
            sqlx::query_scalar("SELECT count(*) FROM game_store_temple_teleport_uses")
                .fetch_one(&h.pool)
                .await?,
        )
    };
    bought(90, 91).await?;
    let pin = deps.runtime.lock().await.content_pin().clone();
    for (expected, used) in [(temple, 1), (cell(14), 1), (temple, 2)] {
        save(14).await?;
        let mut fresh =
            Dependencies::with_content(pin.clone(), deps.room.clone(), deps.spells.clone())?;
        fresh.combat_room = deps.combat_room.clone();
        let mut login = fresh.owner(h, owner.character);
        login.active_generation = owner.active_generation;
        login.movement_cells = owner.movement_cells.clone();
        let (outcome, _, _) = Box::pin(login.initialize_first_entry(
            request,
            session,
            crate::foundation::AuthenticatedTransportRefV1::decode(&[9; 16]).map_err(debug)?,
            fresh.actor,
        ))
        .await;
        assert_eq!(
            outcome,
            crate::gameplay_transport::connection::FirstEntryOutcome::Positioned
        );
        assert_eq!(
            fresh
                .runtime
                .lock()
                .await
                .read_actor_position(fresh.actor)
                .map_err(debug)?
                .position(),
            expected
        );
        assert_eq!(uses().await?, used);
        assert_eq!(owner.home_town(session, None).await, town);
        if expected == temple {
            continue;
        }
        // Another purchase settles while the actor stands there. A repeated entry of the
        // same live actor moves nothing, so the teleport stays for the next login.
        bought(92, 93).await?;
        let (outcome, _, _) = Box::pin(login.initialize_first_entry(
            request,
            session,
            crate::foundation::AuthenticatedTransportRefV1::decode(&[9; 16]).map_err(debug)?,
            fresh.actor,
        ))
        .await;
        assert_eq!(
            outcome,
            crate::gameplay_transport::connection::FirstEntryOutcome::Reconciled
        );
        assert_eq!(
            fresh
                .runtime
                .lock()
                .await
                .read_actor_position(fresh.actor)
                .map_err(debug)?
                .position(),
            expected
        );
        assert_eq!(uses().await?, used);
    }
    Ok(())
}

/// P20: Crystal 201189f8 `data-global/scripts/creaturescripts/others/login.lua:8-15`.
async fn premium_ended<'a>(
    h: &Harness,
    owner: &mut crate::gameplay_transport::ComposedFreshAdmission<'a, '_, '_>,
    (consumer, coordinator): (
        &crate::premium::PremiumConsumer,
        &'a crate::gameplay_transport::spell_premium_coordinator::SpellPremiumCoordinator,
    ),
    actor: crate::foundation::ExactActorRef,
    session: crate::foundation::GameSessionId,
    (deps, request, entry): (
        &Dependencies,
        &crate::foundation::fresh_admission_durability::FreshAdmissionCommitRequestV1,
        PremiumEntry,
    ),
) -> TestResult {
    use crate::durability::premium_fence::{EntitlementState, PremiumEvidence};
    let now = P20_NOW;
    let evidence = |state| PremiumEvidence {
        account_id: id(40),
        producer_revision: "1".repeat(40),
        producer_profile: crate::premium::PRODUCER_PROFILE.to_owned(),
        product_id: crate::premium::PRODUCT_ID.to_owned(),
        product_version: crate::premium::PRODUCT_VERSION,
        entitlement_id: Some("01926c1e-8a40-7c3b-9f2e-5a1d3c4b6e70".to_owned()),
        state,
        lifecycle_revision: 1,
        authority_revision: 7,
        effective_from_us: now - 60_000_000,
        effective_until_us: now + 3_600_000_000,
        authority_issued_at_us: now,
        authority_valid_until_us: now + 3_600_000_000,
        refresh_after_us: now + 1_800_000_000,
    };
    let town = async |h: &Harness| -> TestResult<i32> {
        Ok(sqlx::query_scalar("SELECT town_id FROM game_character_home_towns WHERE character_id=encode($1,'hex')::uuid").bind(id(41).as_slice()).fetch_one(&h.pool).await?)
    };
    assert_eq!(owner.home_town(session, Some((actor, 11))).await, Some(11));
    // A restart before the first admission position write must not restore this premium cell
    // after citizenship has already changed to Thais.
    let old_cell = MovementLocalPosition {
        x: 14,
        y: 11,
        floor: 7,
    };
    let saved = {
        let runtime = owner.runtime.lock().await;
        let mut saved = owner.placed_record(&runtime, old_cell);
        saved.record.vitals = crate::durability::character_last_position::LastVitals::new(40, 3);
        saved.record.rest = Some([1, 2, 3, 4]);
        saved
    };
    let fence = owner
        .current_quest_fence(session)
        .await
        .map_err(debug)?
        .ok_or("fence")?;
    assert_eq!(
        owner
            .root
            .write_character_last_position(
                owner.character,
                owner.holder,
                fence,
                saved.write_sequence,
                saved.record
            )
            .await?,
        crate::durability::character_last_position::LastPositionWrite::Written
    );
    // Without Premium reads the admission is unchanged.
    owner.premium_coordinator = None;
    assert_eq!(owner.premium_ended_temple(id(40), session).await, None);
    owner.premium_coordinator = Some(coordinator);
    // A town that the database cannot read now proves no exemption: the entry is tried again.
    let mut lock = h.pool.begin().await?;
    sqlx::query("LOCK TABLE game_character_home_towns IN ACCESS EXCLUSIVE MODE")
        .execute(&mut *lock)
        .await?;
    assert!(
        owner
            .premium_ended_entry_temple(id(40), session, false)
            .await
            .is_err()
    );
    lock.rollback().await?;
    // The read that ran out of time closed its connection.
    owner.root.await_ready().await?;
    // Current Premium keeps the premium-area town.
    consumer.prove_for_test(evidence(EntitlementState::Active));
    assert_eq!(owner.premium_ended_temple(id(40), session).await, None);
    assert_eq!(town(h).await?, 11);
    match entry {
        PremiumEntry::Stored | PremiumEntry::StoreTeleport => {}
        PremiumEntry::Respawn | PremiumEntry::BlackSkullRespawn => {
            if matches!(entry, PremiumEntry::BlackSkullRespawn) {
                sqlx::query("INSERT INTO game_character_pvp_state(character_id,world_id,skull,skull_until) \
                    VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,2,clock_timestamp()+interval '1 day')")
                    .bind(id(41).as_slice()).bind(owner.world_id.as_bytes().as_slice())
                    .execute(&h.pool).await?;
                eprintln!("black_skull_premium_relocation PostgreSQL fixture ready");
            }
            let death = {
                let mut runtime = owner.runtime.lock().await;
                let mut states = owner.states.spell_states.lock().await;
                states
                    .apply_creature_damage(
                        &mut runtime,
                        actor,
                        session,
                        100_000,
                        crate::foundation::owner_timer::SemanticTimeMicros::from_micros(
                            owner.owner_now().get(),
                        ),
                    )
                    .ok_or("damage")?;
                states
                    .player_death(&runtime, actor, session)
                    .ok_or("death")?
            };
            assert!(matches!(
                owner.settle_death(actor, session, death, false).await.0,
                crate::gameplay_transport::SessionDeath::Durable
            ));
        }
        PremiumEntry::Arrival => {
            // An interrupted paid trip has this same obligation; seed only its durable input.
            sqlx::query("INSERT INTO game_character_pending_arrivals(character_id,occurrence_id,world_id,tile_x,tile_y,tile_floor) VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,encode($3,'hex')::uuid,14,11,7)")
                .bind(id(41).as_slice()).bind(id(79).as_slice())
                .bind(owner.world_id.as_bytes().as_slice()).execute(&h.pool).await?;
        }
    }
    // An ended entitlement moves the citizen to Thais (town 8) and enters at its temple.
    consumer.prove_for_test(PremiumEvidence {
        authority_revision: 8,
        ..evidence(EntitlementState::Expired)
    });
    let thais = MovementLocalPosition {
        x: 2,
        y: 11,
        floor: 7,
    };
    assert_eq!(
        owner.premium_ended_temple(id(40), session).await,
        Some(thais)
    );
    assert_eq!(
        town(h).await?,
        11,
        "a placement decision does not commit citizenship"
    );
    let pin = deps.runtime.lock().await.content_pin().clone();
    let relocated = MovementLocalPosition { x: 3, ..thais };
    // Interrupt after the runtime placement but before its position write. All durable parts
    // must roll back together, and a brand-new owner must relocate again on the next login.
    sqlx::raw_sql("CREATE FUNCTION p20_fail_position() RETURNS trigger LANGUAGE plpgsql AS $$ BEGIN RAISE EXCEPTION 'P20 injected position failure'; END; $$; CREATE TRIGGER p20_fail_position BEFORE INSERT OR UPDATE ON game_character_last_positions FOR EACH ROW EXECUTE FUNCTION p20_fail_position()")
        .execute(&h.pool).await?;
    for attempt in 0..3 {
        let mut fresh =
            Dependencies::with_content(pin.clone(), deps.room.clone(), deps.spells.clone())?;
        fresh.combat_room = deps.combat_room.clone();
        // The nominal temple is occupied. Persist the owner's actual radius fallback cell.
        {
            let mut runtime = fresh.runtime.lock().await;
            let occupant_session =
                crate::foundation::GameSessionId::decode(&id(82)).map_err(debug)?;
            let reservation = runtime
                .reserve_fresh_session(occupant_session)
                .map_err(debug)?;
            let occupant = runtime.commit_fresh_session(reservation).map_err(debug)?;
            runtime
                .initialize_first_entry_position(occupant)
                .map_err(debug)?;
        }
        let mut login = fresh.owner(h, owner.character);
        login.active_generation = owner.active_generation;
        login.movement_cells = owner.movement_cells.clone();
        login.premium_coordinator = Some(coordinator);
        let (outcome, _, decided) = Box::pin(login.initialize_first_entry(
            request,
            session,
            crate::foundation::AuthenticatedTransportRefV1::decode(&[9; 16]).map_err(debug)?,
            fresh.actor,
        ))
        .await;
        if attempt < 2 {
            assert_eq!(
                outcome,
                crate::gameplay_transport::connection::FirstEntryOutcome::RefusedUnavailable
            );
            // The refusal must reach the injected write, not an unrelated admission preflight.
            assert_eq!(
                fresh
                    .runtime
                    .lock()
                    .await
                    .read_actor_position(fresh.actor)
                    .map_err(debug)?
                    .position(),
                relocated
            );
            assert_eq!(town(h).await?, 11);
            let pending: i64 = sqlx::query_scalar("SELECT (SELECT count(*) FROM game_character_pending_respawns) + (SELECT count(*) FROM game_character_pending_arrivals)")
                .fetch_one(&h.pool).await?;
            assert_eq!(pending, i64::from(!matches!(entry, PremiumEntry::Stored)));
            let restored = h
                .root
                .read_character_last_position(owner.character, owner.holder, fence)
                .await?
                .ok_or("old position after interruption")?;
            assert_eq!(restored.record.cell, saved.record.cell);
            if attempt == 0 {
                sqlx::raw_sql("DROP TRIGGER p20_fail_position ON game_character_last_positions; CREATE TRIGGER p20_fail_position BEFORE INSERT ON game_character_home_town_receipts FOR EACH ROW EXECUTE FUNCTION p20_fail_position()")
                    .execute(&h.pool).await?;
            } else {
                sqlx::raw_sql("DROP TRIGGER p20_fail_position ON game_character_home_town_receipts; DROP FUNCTION p20_fail_position()")
                    .execute(&h.pool).await?;
            }
        } else {
            assert_eq!(
                outcome,
                crate::gameplay_transport::connection::FirstEntryOutcome::Positioned
            );
            assert_eq!(
                fresh
                    .runtime
                    .lock()
                    .await
                    .read_actor_position(fresh.actor)
                    .map_err(debug)?
                    .position(),
                relocated
            );
            if matches!(entry, PremiumEntry::BlackSkullRespawn) {
                let runtime = fresh.runtime.lock().await;
                let states = login.states.spell_states.lock().await;
                let vitals = states
                    .get(&runtime, fresh.actor, session)
                    .ok_or("temple spell state")?
                    .vitals();
                assert_eq!((vitals.health, vitals.mana), (40, 0));
            }
            let budget =
                crate::gameplay_transport::AdmissionRetryBudget::for_root(&session, &h.root);
            assert!(
                login
                    .consume_admitted_newhaven_arrival(
                        &budget,
                        session,
                        fresh.actor,
                        decided.as_ref()
                    )
                    .await
            );
        }
    }
    assert_eq!(town(h).await?, 8);
    assert_eq!(owner.home_temple(session).await, Some(thais));
    // No periodic writer has run: a restarted admission already reads the actual relocation.
    let restored = owner
        .root
        .read_character_last_position(owner.character, owner.holder, fence)
        .await?
        .ok_or("durable relocated position")?;
    assert_eq!(
        restored.record.cell,
        crate::durability::character_last_position::LastPositionCell {
            x: relocated.x,
            y: relocated.y,
            floor: relocated.floor,
        }
    );
    let (vitals, rest) = match entry {
        PremiumEntry::Respawn => (None, None),
        PremiumEntry::BlackSkullRespawn => (
            crate::durability::character_last_position::LastVitals::new(40, 0),
            None,
        ),
        PremiumEntry::Stored | PremiumEntry::Arrival | PremiumEntry::StoreTeleport => (saved.record.vitals, saved.record.rest),
    };
    assert_eq!(restored.record.vitals, vitals);
    assert_eq!(restored.record.rest, rest);
    let pending: i64 = sqlx::query_scalar("SELECT (SELECT count(*) FROM game_character_pending_respawns) + (SELECT count(*) FROM game_character_pending_arrivals)")
        .fetch_one(&h.pool).await?;
    assert_eq!(pending, 0, "the relocation consumed its obligation");
    // A free-area town stays where it is on the next login.
    assert_eq!(owner.premium_ended_temple(id(40), session).await, None);
    let receipts: Vec<(i32, i32)> = sqlx::query_as(
        "SELECT town_before, town_after FROM game_character_home_town_receipts WHERE character_id=encode($1,'hex')::uuid ORDER BY committed_character_revision",
    ).bind(id(41).as_slice()).fetch_all(&h.pool).await?;
    assert_eq!(receipts, vec![(8, 6), (6, 11), (11, 8)]);
    eprintln!("P20_POSTGRES_EXECUTED: ended Premium, premium-area town 11 -> Thais temple");
    owner.premium_coordinator = None;
    Ok(())
}

async fn revisions(h: &Harness) -> TestResult<(u64, u64)> {
    let (root, progression): (String, String) = sqlx::query_as(
        "SELECT r.character_revision::text,p.character_revision::text \
         FROM game_character_roots r JOIN game_character_progression_state p USING(character_id) \
         WHERE r.character_id=encode($1,'hex')::uuid",
    )
    .bind(id(41).as_slice())
    .fetch_one(&h.pool)
    .await?;
    Ok((root.parse()?, progression.parse()?))
}
fn world(world: crate::foundation::WorldId, client: bool) -> TestResult<crate::map::boot::BundleWorld> {
    use oteryn_world_bundle::sector::{Attrs, Item, Tile};
    use oteryn_world_bundle::writer::{
        self, BuildClass, Extent, Family, Identity, Manifest, PaletteEntry, Sector, Terrain,
        TerrainKind,
    };
    let mut subareas = towns();
    if client {
        let mut svargrond = subareas.areas.last().ok_or("premium town fixture")?.clone();
        svargrond.id = 5;
        svargrond.key = "oteryn:content.area.fixture5".into();
        svargrond.name = "Svargrond".into();
        svargrond.town_id = Some(16);
        svargrond.temple = Some(oteryn_world_bundle::subarea::Temple { x: 15, y: 11, floor: -7 });
        subareas.areas.push(svargrond);
    }
    let manifest = Manifest {
        subareas,
        format: writer::FORMAT.into(),
        min_reader_version: writer::VERSION,
        projection_class: "server".into(),
        compiler_version: "pvp-live-test".into(),
        build_class: BuildClass::Production,
        identity: Identity {
            project_format_version: "OTERYN_WORLD_PROJECT/v2".into(),
            world_schema_version: "world-schema-1".into(),
            content_revision: "rev-1".into(),
            ..Default::default()
        },
        world: Extent {
            min_x: 0,
            min_y: 0,
            max_x: 32,
            max_y: 32,
            floors: vec![-7],
        },
        palette: vec![PaletteEntry {
            family: Family::Terrain,
            key: "oteryn:item.tibia.i100".into(),
            id: 0,
            terrain: Some(Terrain {
                kind: TerrainKind::Ground,
                walkable: Some(true),
                ground_speed: Some(150),
                blocks_projectile: None,
            }),
        }],
        draft_areas: vec![],
        skipped_provisional_keys: vec![],
        dropped_teleports: vec![],
        spawns: Default::default(),
        npcs: Default::default(),
    };
    // The P20 restart case saves a real walkable cell in the premium town, Edron (14, 11).
    let tiles = [(2, 0), (3, 0), (8, 0), (9, 0), (14, 0)]
        .into_iter().chain(client.then_some((15, 0)))
        .map(|(x, flags)| Tile {
            x,
            y: 11,
            flags,
            house: 0,
            zones: vec![],
            items: vec![Item {
                palette: 0,
                depth: 0,
                attrs: Attrs {
                    action: (x == 9 && !client).then_some(4253),
                    unique: match x {
                        3 => Some(9056),
                        9 if client => Some(9066),
                        _ => None,
                    },
                    ..Attrs::default()
                },
            }],
        })
        .collect();
    let bytes = writer::write(
        &manifest,
        &[Sector {
            floor: -7,
            sx: 0,
            sy: 0,
            tiles,
        }],
        &Default::default(),
    )
    .map_err(debug)?;
    let pins = crate::map::BundlePins {
        digest: oteryn_world_bundle::bundle::read(&bytes)
            .map_err(debug)?
            .digest,
        project_format_version: "OTERYN_WORLD_PROJECT/v2".into(),
        world_schema_version: "world-schema-1".into(),
        content_revision: "rev-1".into(),
        production: false,
    };
    let base = crate::map::load(&bytes, &pins).map_err(debug)?;
    crate::map::boot::boot(
        &bytes,
        &crate::map::boot::BootPins {
            bundle: pins,
            map_revision: crate::map::overlay::map_revision(&base),
            start: crate::map::overlay::TilePos {
                x: 2,
                y: 11,
                floor: -7,
            },
        },
        world,
        crate::foundation::ChannelId::decode(&id(43)).map_err(debug)?,
        |_| None,
    )
    .map_err(debug)
}
